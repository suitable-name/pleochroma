//! Empirical mean and variance comparison of exit-event splitting.
//!
//! The comparison runs through `trace_spectral_ray_inner`'s own `enable_exit_splitting`
//! A/B switch (the same pattern `mode_coupling_tests` uses for
//! `enable_internal_mode_coupling`). Both arms trace the SAME `(seed, hero_rand)` draws,
//! so the paired per-sample differences carry only what the exit split changes; the
//! shared path noise (which hero was drawn, which branch each bounce took) cancels out
//! of them. The unbiasedness check is a paired z-test on those per-sample differences.

use super::super::{
    super::{
        camera::Ray, environment::EnvironmentSource, intersect::build_plane_soa, sampling::hash_u32,
    },
    TraceRay, TraceRequest,
    inner::{TraceSwitches, trace_spectral_ray_inner},
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{LightingPreset, materials::GemMaterial},
};
use glam::Vec3;

/// The per-sample XYZ of the splitting-on and splitting-off arms, index for index under
/// the same `(seed, hero_rand)`.
struct PairedArms {
    on: Vec<Vec3>,
    off: Vec<Vec3>,
}

impl PairedArms {
    /// One XYZ component of both arms, widened to `f64` for the moment sums.
    fn component(&self, axis: usize) -> (Vec<f64>, Vec<f64>) {
        let pick = |arm: &Vec<Vec3>| arm.iter().map(|xyz| f64::from(xyz[axis])).collect();
        (pick(&self.on), pick(&self.off))
    }
}

/// Traces `samples` paired draws of both arms (`max_bounces` 12, no NEE).
fn paired_arms(
    material: &GemMaterial,
    ray: Ray,
    planes: &[GpuFacetPlane],
    plane_soa: &crate::simd::PlanesSoA32,
    env: EnvironmentSource<'_>,
    samples: u32,
) -> PairedArms {
    let mut arms = PairedArms {
        on: Vec::with_capacity(samples as usize),
        off: Vec::with_capacity(samples as usize),
    };
    for i in 0..samples {
        let seed = 10_000 + i;
        let hero_rand = crate::optics::raytracer::unit_from_u32(hash_u32(seed));
        let request = TraceRequest::new(
            TraceRay {
                initial_ray: ray,
                max_bounces: 12,
                environment: env,
                rng_seed: seed,
                hero_rand,
            },
            StoneGeometry::planes_only(planes),
            plane_soa,
            crate::geometry::tool::PreparedTools::none(),
            &[],
        );
        let trace = |split: bool| {
            trace_spectral_ray_inner(
                request,
                material,
                TraceSwitches::branching(true, split, false),
                (None, None),
            )
        };
        arms.on.push(trace(true));
        arms.off.push(trace(false));
    }
    arms
}

/// Mean and population variance of `v`, plus the standard error of that variance
/// estimate, `sqrt((m4 - var^2) / n)` from the fourth central moment. For a heavy-tailed
/// radiance (single Rutile samples reach a hundred times the mean under the ring lights)
/// that error is the only honest scale for "did the variance change".
fn moments(v: &[f64]) -> (f64, f64, f64) {
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let m2 = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    let m4 = v.iter().map(|x| (x - mean).powi(4)).sum::<f64>() / n;
    (mean, m2, (m2.mul_add(-m2, m4) / n).max(0.0).sqrt())
}

/// The mean of the paired differences `a - b` and its standard error `sqrt(var(d) / n)`.
pub(super) fn paired_mean_diff(a: &[f64], b: &[f64]) -> (f64, f64) {
    let d: Vec<f64> = a.iter().zip(b).map(|(x, y)| x - y).collect();
    let (mean, var, _) = moments(&d);
    (mean, (var / d.len() as f64).sqrt())
}

/// `var(a) - var(b)` and the standard error of that difference, from the paired
/// differences of the squared deviations about each arm's own mean.
fn paired_var_diff(a: &[f64], b: &[f64]) -> (f64, f64) {
    let (mean_a, _, _) = moments(a);
    let (mean_b, _, _) = moments(b);
    let d: Vec<f64> = a
        .iter()
        .zip(b)
        .map(|(x, y)| {
            let (da, db) = (x - mean_a, y - mean_b);
            da.mul_add(da, -db * db)
        })
        .collect();
    let (diff, var, _) = moments(&d);
    (diff, (var / d.len() as f64).sqrt())
}

/// Guards the bounce-budget truncation asymmetry (see `ExitSplitCtx::split_radiance`): a split
/// channel resolves inline with one bounded intersect test, while the hero path needs a whole
/// extra loop iteration to discover its own miss. The staging of `split_radiance` and its
/// conditional commit prevent the resulting divergence (up to 2.6x for Synthetic Moissanite at
/// `max_bounces = 4` without them). The test pins the on/off ratio near 1 across a range of caps.
#[test]
fn exit_splitting_respects_bounce_budget_truncation() {
    const SAMPLES: u32 = 6_000;
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
    };
    let env = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::by_name("Synthetic Moissanite")
        .expect("Synthetic Moissanite must be a built-in material");
    for max_bounces in [2u32, 4, 6, 8, 12] {
        let mut sum_on = Vec3::ZERO;
        let mut sum_off = Vec3::ZERO;
        for i in 0..SAMPLES {
            // Paired seeds: the SAME (seed, hero_rand) drives both the splitting-on and
            // splitting-off trace of a given sample, so per-sample stochastic path
            // noise (which channel/direction a bounce happened to draw) cancels out of
            // the on/off ratio instead of adding to it -- only a genuine bias from the
            // bounce-budget interaction with the switch state should show up here.
            let seed = 10_000 + i;
            let hero_rand = crate::optics::raytracer::unit_from_u32(hash_u32(seed));
            let request = TraceRequest::new(
                TraceRay {
                    initial_ray: ray,
                    max_bounces,
                    environment: env,
                    rng_seed: seed,
                    hero_rand,
                },
                StoneGeometry::planes_only(&planes),
                &plane_soa,
                crate::geometry::tool::PreparedTools::none(),
                &[],
            );
            sum_on += trace_spectral_ray_inner(
                request,
                &material,
                TraceSwitches::branching(true, true, false),
                (None, None),
            );
            sum_off += trace_spectral_ray_inner(
                request,
                &material,
                TraceSwitches::branching(true, false, false),
                (None, None),
            );
        }
        let mean_on = sum_on / SAMPLES as f32;
        let mean_off = sum_off / SAMPLES as f32;
        let ratio = Vec3::new(
            mean_on.x / mean_off.x,
            mean_on.y / mean_off.y,
            mean_on.z / mean_off.z,
        );
        println!(
            "max_bounces={max_bounces}: mean_on={mean_on:?} mean_off={mean_off:?} ratio={ratio:?}"
        );
        for (label, r) in [("X", ratio.x), ("Y", ratio.y), ("Z", ratio.z)] {
            assert!(
                (0.97..1.03).contains(&r),
                "max_bounces={max_bounces}: splitting-on/off diverged sharply on {label} \
                 (ratio={r:.4}) -- likely a bounce-budget truncation regression \
                 (mean_on={mean_on:?}, mean_off={mean_off:?})"
            );
        }
    }
}

/// The split estimator must keep the expectation and must not make the Y (luminance)
/// channel noisier: Y is the channel every visible render weights by (CIE luminous
/// efficiency).
///
/// Means: the paired differences may move each XYZ mean by one percent plus 3.5 standard
/// errors. Both arms ride every companion channel on the hero's geometry while its refracted
/// direction stays within `DIRECTION_MATCH_COS_TOL` of the hero's. Splitting leans on that
/// approximation harder, so the arms differ by a small systematic amount that scales with the
/// tolerance. The one-percent allowance covers it; a real accounting error would not.
///
/// Variance: the bound is statistical, not a fixed ratio. With splitting on, every companion
/// channel still alive at the exit adds its own environment lookup, a second correlated estimate
/// in the same sample, so the Y variance drops for the dispersive stones. Rutile's paths are
/// heavy-tailed under the ring lights, so its unpaired variance ratio is too noisy to read; the
/// paired difference is the test. Only a change that multiplies the variance can fail the
/// three-standard-error bound.
#[test]
#[ignore = "over 60 s in the workspace run; run on request: scripts/run_tests_on_request.sh"]
fn exit_splitting_keeps_the_mean_within_a_percent_and_does_not_add_variance() {
    check_exit_splitting(65_536, &["Zircon", "Rutile", "Synthetic Moissanite"]);
}

/// The default-run form of the check above: one dispersive stone at 8 192 paired samples, so the
/// variance bound runs in every test run. The bounds scale with the standard errors, so the
/// smaller sample widens them instead of changing a constant.
#[test]
fn exit_splitting_does_not_add_variance_small() {
    check_exit_splitting(8_192, &["Zircon"]);
}

/// The mean and variance checks of the two tests above, for `samples` paired draws of each named
/// material.
fn check_exit_splitting(samples: u32, materials: &[&str]) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
    };
    let env = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);

    for &name in materials {
        let material = GemMaterial::by_name(name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"));
        let arms = paired_arms(&material, ray, &planes, &plane_soa, env, samples);
        for (axis, tag) in ["X", "Y", "Z"].iter().enumerate() {
            let (on, off) = arms.component(axis);
            let (diff, se) = paired_mean_diff(&on, &off);
            let (mean_off, _, _) = moments(&off);
            println!(
                "exit splitting -- {name} {tag}: mean off {mean_off:.5}, on - off {diff:+.3e} \
                 (paired se {se:.1e})"
            );
            assert!(
                diff.abs() <= 3.5f64.mul_add(se, 0.01 * mean_off.abs()),
                "{name}: exit-event splitting moved the {tag} mean by {diff:+.3e} against \
                 {mean_off:.5} (paired standard error {se:.1e}): more than one percent plus \
                 noise"
            );
        }
        let (on_y, off_y) = arms.component(1);
        let (_, var_on, se_on) = moments(&on_y);
        let (_, var_off, se_off) = moments(&off_y);
        let (diff, se_diff) = paired_var_diff(&on_y, &off_y);
        println!(
            "exit splitting -- {name}: Y variance on {var_on:.4e} (se {se_on:.1e}), off \
             {var_off:.4e} (se {se_off:.1e}); on - off {diff:.3e} (se {se_diff:.1e})"
        );
        assert!(
            diff <= 3.0 * se_diff,
            "{name}: exit-event splitting raised the Y variance by {diff:.3e}, more than \
             three standard errors ({se_diff:.1e}) of the paired estimate \
             (var_on={var_on:.4e}, var_off={var_off:.4e})"
        );
    }
}
