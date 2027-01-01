//! Tests for [`henyey_greenstein_phase`], [`sample_henyey_greenstein_direction`],
//! [`maybe_scatter_or_extinguish`], and the `scattering_sigma_s` gate in
//! `trace_spectral_ray_inner`'s bounce loop.

use super::{
    super::{
        NUM_CHANNELS,
        absorption::channel_absorption_alphas,
        camera::Camera,
        environment::LightingPreset,
        refraction::RayMaterialContext,
        sampling::{DISTANCE_SAMPLE_STREAM, hash_u32},
        transport::{TraceRay, trace_spectral_ray},
    },
    FrostedBounce, HazeScatterParams, balance_heuristic, henyey_greenstein_phase,
    maybe_scatter_or_extinguish, sample_henyey_greenstein_direction,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{materials::GemMaterial, polarization::StokesVector},
};
use glam::Vec3;

/// [`henyey_greenstein_phase`] must integrate to `1.0` over the full sphere for any
/// `g`, via dense quadrature over `cos_theta` (no azimuthal dependence, so the
/// solid-angle integral reduces to `2*pi * integral_{-1}^{1} phase(mu) dmu`).
#[test]
fn hg_phase_integrates_to_one_over_the_sphere() {
    for g in [-0.8f32, -0.3, 0.0, 0.3, 0.7, 0.95] {
        let steps = 200_000u32;
        let dmu = 2.0 / f64::from(steps);
        let mut integral = 0.0f64;
        for i in 0..steps {
            let mu = f64::mul_add(f64::from(i) + 0.5, dmu, -1.0);
            // mu is within -1..=1; the phase function takes an f32 cosine.
            let mu_f32 = crate::cast::f64_to_f32(mu);
            integral = f64::mul_add(f64::from(henyey_greenstein_phase(mu_f32, g)), dmu, integral);
        }
        integral *= 2.0 * std::f64::consts::PI;
        assert!(
            (integral - 1.0).abs() < 1e-3,
            "HG phase function should integrate to 1.0 over the sphere for g={g}, got {integral}"
        );
    }
}

/// The medium reads `g` and `sigma_s` through the clamps: a NaN, an infinite or an out-of-range
/// value never reaches the sampler, whose direction at `|g| == 1` is `0/0`.
#[test]
fn hostile_haze_values_are_clamped_where_the_medium_reads_them() {
    use super::hg::{clamped_asymmetry, clamped_sigma_s};
    assert_eq!(clamped_asymmetry(f32::NAN), 0.0);
    assert_eq!(clamped_asymmetry(1.0), 0.999);
    assert_eq!(clamped_asymmetry(-3.0), -0.999);
    assert_eq!(clamped_asymmetry(f32::INFINITY), 0.999);
    assert_eq!(clamped_asymmetry(0.6), 0.6);
    assert_eq!(clamped_sigma_s(f32::NAN), 0.0);
    assert_eq!(clamped_sigma_s(-1.0), 0.0);
    assert_eq!(clamped_sigma_s(0.4), 0.4);
    assert!(clamped_sigma_s(f32::INFINITY).is_finite());
    // The draws that give `0/0` at `|g| == 1` give a unit direction at the clamped value.
    for (u1, g) in [(0.0f32, 1.0f32), (1.0, -1.0)] {
        let dir = sample_henyey_greenstein_direction(u1, 0.3, clamped_asymmetry(g), Vec3::Z);
        assert!((dir.length() - 1.0).abs() < 1e-3, "g={g} u1={u1}: {dir:?}");
    }
    let phase = henyey_greenstein_phase(1.0, clamped_asymmetry(1.0));
    assert!(phase.is_finite() && phase > 0.0);
}

/// `henyey_greenstein_phase(1.0, g)` (exact forward direction) must strictly
/// increase with `g` for `g > 0` -- pins the sign convention ("positive g
/// forward-scatters") against the phase function itself, independent of the sampler.
#[test]
fn hg_phase_is_more_forward_peaked_for_larger_positive_g() {
    let p0 = henyey_greenstein_phase(1.0, 0.0);
    let p5 = henyey_greenstein_phase(1.0, 0.5);
    let p9 = henyey_greenstein_phase(1.0, 0.9);
    assert!(
        p0 < p5 && p5 < p9,
        "forward-direction phase value should strictly increase with g: p(g=0)={p0}, \
         p(g=0.5)={p5}, p(g=0.9)={p9}"
    );
}

/// The mean `cos_theta` of [`sample_henyey_greenstein_direction`] must converge to `g`.
///
/// `g` is the closed-form mean of the HG distribution. A sign error, swapped `u1`/`u2`, or wrong
/// CDF inversion would converge elsewhere.
#[test]
fn hg_sampling_mean_cos_theta_converges_to_g() {
    let forward = Vec3::new(0.2, 0.6, 0.77).normalize();
    for g in [-0.7f32, -0.2, 0.0, 0.4, 0.85] {
        let trials = 400_000u32;
        let mut sum = 0.0f64;
        for i in 0..trials {
            let u1 = crate::optics::raytracer::unit_from_u32(hash_u32(i ^ 0x1111_1111));
            let u2 = crate::optics::raytracer::unit_from_u32(hash_u32(i ^ 0x2222_2222));
            let dir = sample_henyey_greenstein_direction(u1, u2, g, forward);
            sum += f64::from(dir.dot(forward));
        }
        // The mean cosine is within -1..=1; the test compares it in f32 like the sampler.
        let mean = crate::cast::f64_to_f32(sum / f64::from(trials));
        assert!(
            (mean - g).abs() < 0.01,
            "mean cos_theta for g={g} should converge to g itself, got {mean} over {trials} trials"
        );
    }
}

/// Sampled directions must stay unit-length and finite across the full `g` range,
/// including at the isotropic branch threshold.
#[test]
fn hg_sampling_always_produces_finite_unit_directions() {
    let forward = Vec3::new(-0.3, 0.1, 0.94).normalize();
    for g in [-0.999f32, -0.5, -1e-3, 0.0, 1e-3, 0.5, 0.999] {
        for i in 0..2000u32 {
            let u1 = crate::optics::raytracer::unit_from_u32(hash_u32(i ^ 0x3333_3333));
            let u2 = crate::optics::raytracer::unit_from_u32(hash_u32(i ^ 0x4444_4444));
            let dir = sample_henyey_greenstein_direction(u1, u2, g, forward);
            assert!(
                dir.is_finite(),
                "non-finite direction for g={g}, i={i}: {dir:?}"
            );
            assert!(
                (dir.length() - 1.0).abs() < 1e-4,
                "non-unit direction for g={g}, i={i}: {dir:?} (len={})",
                dir.length()
            );
        }
    }
}

fn round_brilliant_colorless_scattering_material(sigma_s: f32, g: f32) -> GemMaterial {
    // colorless, non-dispersive, cubic -- isolates the scattering estimator from
    // the chromatic absorption/dispersion machinery.
    GemMaterial::new_custom("scattering furnace probe", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0])
        .with_scattering(sigma_s, g)
}

/// A material with `scattering_sigma_s == 0.0` traces bit for bit as an explicit `(0.0, g)` does.
///
/// The `scattering_sigma_s > 0.0` gate keeps the scattering path off, since the estimator does not
/// reduce algebraically to the no-scatter path at `sigma_s = 0` (see
/// [`maybe_scatter_or_extinguish`]).
#[test]
fn default_off_scattering_is_bit_identical_regardless_of_g() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material_default = GemMaterial::ruby();
    assert!(
        material_default.scattering_sigma_s <= 0.0,
        "test premise: Ruby's own built-in scattering_sigma_s must be 0.0"
    );
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let env = || LightingPreset::Daylight.studio(1.0, 0.4, 0.35);

    for g in [-0.6f32, 0.0, 0.4, 0.95] {
        let material_explicit_zero = material_default.clone().with_scattering(0.0, g);
        for iy in 0..6usize {
            for ix in 0..6usize {
                let ray = camera.generate_ray(ix as f32, iy as f32, 6.0, 6.0, 0.5, 0.5);
                for s in 0..4u32 {
                    let pixel_id = u32::try_from(iy * 6 + ix).expect("the pixel index fits u32");
                    let seed = hash_u32(pixel_id ^ hash_u32(s ^ 0x1357_9BDF));
                    let hero_rand = crate::optics::raytracer::unit_from_u32(hash_u32(seed));
                    let trace_ray = TraceRay {
                        initial_ray: ray,
                        max_bounces: 10,
                        environment: env(),
                        rng_seed: seed,
                        hero_rand,
                    };
                    let a = trace_spectral_ray(trace_ray, &planes, &material_default, None);
                    let b = trace_spectral_ray(trace_ray, &planes, &material_explicit_zero, None);
                    assert_eq!(
                        a.to_array(),
                        b.to_array(),
                        "sigma_s=0.0 (default) vs sigma_s=0.0 (explicit, g={g}) must be \
                         BIT identical at pixel ({ix},{iy}) sample {s}"
                    );
                }
            }
        }
    }
}

// The lossless and the dispersive lossless scattering white furnaces live in
// `tests/raytracer_tests/white_furnace_stone_anchors.rs`, where they average over
// the stone pixels.

/// The scattering estimator must actually redistribute energy directionally, not
/// just pass an energy-conservation check by coincidence: a strongly forward-biased
/// scattering medium should measurably change a transmissive scene's face-up
/// appearance relative to `sigma_s = 0`.
#[test]
fn scattering_measurably_changes_face_up_appearance() {
    const SAMPLES_PER_PIXEL: u32 = 96;
    const GRID: usize = 14;

    let planes = StandardGemCuts::standard_round_brilliant();
    let clear = GemMaterial::diamond();
    assert!(clear.scattering_sigma_s <= 0.0);
    let hazy = clear.clone().with_scattering(1.5, 0.3);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let env = || LightingPreset::RingLights.studio(1.0, 0.85, 0.95);

    let mut sum_clear = Vec3::ZERO;
    let mut sum_hazy = Vec3::ZERO;
    let mut count = 0u32;
    for iy in 0..GRID {
        for ix in 0..GRID {
            let ray = camera.generate_ray(ix as f32, iy as f32, GRID as f32, GRID as f32, 0.5, 0.5);
            for s in 0..SAMPLES_PER_PIXEL {
                let pixel_id = u32::try_from(iy * GRID + ix).expect("the pixel index fits u32");
                let seed = hash_u32(pixel_id ^ hash_u32(s ^ 0x0BAD_F00D));
                let hero_rand = crate::optics::raytracer::unit_from_u32(hash_u32(seed));
                let trace_ray = TraceRay {
                    initial_ray: ray,
                    max_bounces: 12,
                    environment: env(),
                    rng_seed: seed,
                    hero_rand,
                };
                sum_clear += trace_spectral_ray(trace_ray, &planes, &clear, None);
                sum_hazy += trace_spectral_ray(trace_ray, &planes, &hazy, None);
                count += 1;
            }
        }
    }
    let mean_clear = sum_clear / count as f32;
    let mean_hazy = sum_hazy / count as f32;
    let delta_y = (mean_hazy.y - mean_clear.y).abs();
    let relative_change = delta_y / mean_clear.y.max(1e-6);
    println!(
        "[scattering face-up] clear Y={:.5} hazy Y={:.5} delta_y={:.5} ({:.2}%) over {count} samples",
        mean_clear.y,
        mean_hazy.y,
        delta_y,
        100.0 * relative_change
    );
    assert!(
        relative_change > 0.01,
        "a forward-scattering inclusion medium should measurably change face-up \
         brightness (>1%), not render identically to a clear stone -- got {:.4}% \
         (clear Y={:.5}, hazy Y={:.5})",
        100.0 * relative_change,
        mean_clear.y,
        mean_hazy.y
    );
}

/// The hero channel must reproduce the single-scattering-albedo and unity-survival identities of
/// [`maybe_scatter_or_extinguish`] exactly, checked directly rather than inferred from the
/// furnace test.
#[test]
fn hero_channel_weight_matches_albedo_and_unity_survival_identities() {
    let material = round_brilliant_colorless_scattering_material(0.8, 0.0);
    let alphas = [0.0f32; NUM_CHANNELS]; // sigma_a == 0 for this material, every channel
    let sigma_t_hero = material.scattering_sigma_s; // sigma_a == 0 for this material
    let albedo = material.scattering_sigma_s / sigma_t_hero; // == 1.0 (lossless)

    let mut scatter_trials = 0u32;
    let mut survive_trials = 0u32;
    for seed in 0..4000u32 {
        let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let hit_t = 1.0f32; // fixed boundary distance
        let outcome = maybe_scatter_or_extinguish(
            HazeScatterParams {
                alphas: &alphas,
                sigma_s_model: material.scattering_sigma_s,
                g: material.scattering_g,
                hero_idx: 0,
                ray_dir: Vec3::Z,
                hit_t,
                path_scale: 1.0,
                rng_seed: seed,
                bounce: 0,
            },
            &mut stokes,
            &mut path_pdf,
        );
        if outcome.is_some() {
            scatter_trials += 1;
            assert!(
                (stokes[0].intensity() - albedo).abs() < 1e-4,
                "hero channel's scatter-branch weight should equal the single-scattering \
                 albedo sigma_s/sigma_t = {albedo} exactly (lossless), got {}",
                stokes[0].intensity()
            );
        } else {
            survive_trials += 1;
            assert!(
                (stokes[0].intensity() - 1.0).abs() < 1e-5,
                "hero channel's no-scatter-branch weight should be exactly 1.0 \
                 (unity-survival identity), got {}",
                stokes[0].intensity()
            );
        }
    }
    assert!(
        scatter_trials > 100 && survive_trials > 100,
        "test premise: both branches should fire many times at sigma_t*hit_t = {} \
         (scatter={scatter_trials}, survive={survive_trials})",
        sigma_t_hero * 1.0
    );
}

/// A companion (non-hero) channel's weight, in both branches, against an
/// independently-derived closed form -- not merely re-checking the implementation
/// against itself. Uses two channels with deliberately different chromatic
/// absorption (Tourmaline's o-ray vs. e-ray at 550nm/430nm) so the hero-vs-companion
/// divergence actually exercises the chromatic term, unlike a colorless material
/// where `sigma_t_k == sigma_t_hero` for every k would hide a bug that swaps the
/// shared hero-pdf denominator for a per-channel one.
///
/// Closed forms (independently re-derived, not copied from the implementation):
/// - no-scatter branch: `weight_k = exp(-(sigma_t_k - sigma_t_hero) * hit_t)`
/// - scatter branch: `weight_k = (sigma_s / sigma_t_hero) * exp(-(sigma_t_k -
///   sigma_t_hero) * t_free)`, recovered by re-deriving `t_free` from the SAME
///   `dist_rand` the function drew (`t_free = -ln(1 - dist_rand) / sigma_t_hero`)
///   using a fixed `rng_seed`/`bounce` so the test can predict the exact draw.
#[test]
fn companion_channel_weight_matches_independently_derived_closed_form() {
    let material = GemMaterial::by_name("Tourmaline")
        .expect("\"Tourmaline\" must be a built-in material")
        .with_scattering(0.8, 0.0);
    let lambda_hero = 550.0f32;
    let lambda_companion = 430.0f32; // strongly dichroic against 550 nm
    let mat_ctx = RayMaterialContext {
        material: &material,
        lambdas: [
            lambda_hero,
            lambda_companion,
            lambda_hero,
            lambda_hero,
            lambda_hero,
            lambda_hero,
            lambda_hero,
            lambda_hero,
        ],
        hero_idx: 0,
        c_axis: material.c_axis,
        is_anisotropic: true,
        enable_internal_mode_coupling: true,
    };
    let cache = super::super::refraction::build_ray_wavelength_cache(&mat_ctx);
    let ray_dir = Vec3::new(0.3, 0.9, 0.3).normalize();
    let sigma_s = material.scattering_sigma_s;

    // Uses the real `channel_absorption_alphas` for alpha_hero/alpha_companion --
    // legitimate here since this test checks the downstream weight formula, not
    // pleochroic absorption itself.
    let stokes_probe = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let alphas = channel_absorption_alphas(&mat_ctx, &cache, Vec3::ZERO, ray_dir, &stokes_probe);
    assert!(
        (alphas[0] - alphas[1]).abs() > 1e-4,
        "test premise: hero (550nm) and companion (430nm) must have genuinely \
         different alpha (got {} vs {})",
        alphas[0],
        alphas[1]
    );
    let sigma_t_hero = alphas[0] + sigma_s;
    let sigma_t_companion = alphas[1] + sigma_s;

    let mut no_scatter_checked = false;
    let mut scatter_checked = false;
    for seed in 0..3000u32 {
        let hit_t = 0.9f32;
        let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let outcome = maybe_scatter_or_extinguish(
            HazeScatterParams {
                alphas: &alphas,
                sigma_s_model: sigma_s,
                g: material.scattering_g,
                hero_idx: 0,
                ray_dir,
                hit_t,
                path_scale: 1.0,
                rng_seed: seed,
                bounce: 0,
            },
            &mut stokes,
            &mut path_pdf,
        );
        let dist_rand = crate::optics::raytracer::unit_from_u32(hash_u32(
            seed ^ hash_u32(DISTANCE_SAMPLE_STREAM),
        ));
        let one_minus_u = (1.0 - dist_rand).max(1e-7);
        let t_free = -(one_minus_u.ln()) / sigma_t_hero;

        if outcome.is_some() {
            if t_free >= hit_t {
                continue; // outcome disagreed with our recomputed t_free; skip (guard only)
            }
            scatter_checked = true;
            let expected =
                (sigma_s / sigma_t_hero) * (-(sigma_t_companion - sigma_t_hero) * t_free).exp();
            let actual = stokes[1].intensity();
            assert!(
                (actual - expected).abs() < 1e-3 * expected.abs().max(1.0),
                "scatter-branch companion weight mismatch at seed={seed}: expected \
                 {expected} (closed form), got {actual}"
            );
        } else {
            no_scatter_checked = true;
            let expected = (-(sigma_t_companion - sigma_t_hero) * hit_t).exp();
            let actual = stokes[1].intensity();
            assert!(
                (actual - expected).abs() < 1e-3 * expected.abs().max(1.0),
                "no-scatter-branch companion weight mismatch at seed={seed}: expected \
                 {expected} (closed form), got {actual}"
            );
        }
    }
    assert!(
        no_scatter_checked && scatter_checked,
        "test premise: both branches should be exercised and checked \
         (no_scatter_checked={no_scatter_checked}, scatter_checked={scatter_checked})"
    );
}

/// Negative control: if a companion channel's `path_pdf` update used the hero's own
/// technique density instead of its own, `spectral_mis_weight` would silently
/// collapse toward `N` instead of reflecting genuine per-channel agreement. Pins
/// the correct behaviour: two channels with different absorption must end up with
/// different `path_pdf` values after a scatter event.
#[test]
fn scatter_event_path_pdf_is_genuinely_per_channel_when_absorption_is_chromatic() {
    // Real built-in Tourmaline (strongly dichroic o-ray vs. e-ray absorption),
    // opted into scattering.
    let material = GemMaterial::by_name("Tourmaline")
        .expect("\"Tourmaline\" must be a built-in material")
        .with_scattering(0.8, 0.0);
    let mat_ctx = RayMaterialContext {
        material: &material,
        lambdas: [550.0, 430.0, 550.0, 550.0, 550.0, 550.0, 550.0, 550.0],
        hero_idx: 0,
        c_axis: material.c_axis,
        is_anisotropic: true,
        enable_internal_mode_coupling: true,
    };
    let cache = super::super::refraction::build_ray_wavelength_cache(&mat_ctx);
    let ray_dir = Vec3::new(0.3, 0.9, 0.3).normalize();
    let probe_stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let alphas = channel_absorption_alphas(&mat_ctx, &cache, Vec3::ZERO, ray_dir, &probe_stokes);
    let mut found_scatter = false;
    for seed in 0..2000u32 {
        let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let outcome = maybe_scatter_or_extinguish(
            HazeScatterParams {
                alphas: &alphas,
                sigma_s_model: material.scattering_sigma_s,
                g: material.scattering_g,
                hero_idx: 0,
                ray_dir,
                hit_t: 1.0,
                path_scale: 1.0,
                rng_seed: seed,
                bounce: 0,
            },
            &mut stokes,
            &mut path_pdf,
        );
        if outcome.is_some() {
            found_scatter = true;
            assert!(
                (path_pdf[0] - path_pdf[1]).abs() > 1e-6,
                "channel 0 (550nm) and channel 1 (430nm, strongly dichroic) must get \
                 DIFFERENT path_pdf values from a scatter event when the material's \
                 absorption is genuinely chromatic -- got path_pdf[0]={}, path_pdf[1]={}",
                path_pdf[0],
                path_pdf[1]
            );
        }
    }
    assert!(
        found_scatter,
        "test premise: at least one trial should hit the scatter branch"
    );
}

/// Veach's balance heuristic is a partition of unity -- for any two
/// positive technique densities, `balance_heuristic(a, b) + balance_heuristic(b, a)
/// == 1.0` exactly (the two divide the same `a + b` denominator). This is the
/// property that makes `nee_contribution_hg_scatter`'s direct sample and
/// `trace_spectral_ray_inner`'s complementary escape-branch weight sum to the true
/// expected value rather than double-counting or losing energy.
#[test]
fn balance_heuristic_weights_sum_to_one() {
    let pairs = [
        (1.0f32, 1.0f32),
        (0.2, 5.0),
        (1e-3, 1e3),
        (12.5, 0.001),
        (7.0, 7.0),
    ];
    for (a, b) in pairs {
        let wa = balance_heuristic(a, b);
        let wb = balance_heuristic(b, a);
        assert!(
            (wa + wb - 1.0).abs() < 1e-5,
            "balance_heuristic({a}, {b}) + balance_heuristic({b}, {a}) should be 1.0, \
             got {wa} + {wb} = {}",
            wa + wb
        );
    }
}

/// Degenerate input (both densities non-positive) must return `0.0`, not `NaN` from
/// a `0.0 / 0.0` division -- the case a fully-occluded shadow ray or an all-black
/// environment row can legitimately produce.
#[test]
fn balance_heuristic_handles_degenerate_zero_densities() {
    assert_eq!(balance_heuristic(0.0, 0.0), 0.0);
    assert!(!balance_heuristic(0.0, 0.0).is_nan());
}

/// The weight is dropped to `0.0` when the two densities sum to `1e-12` or less, however they
/// split, and is exact beyond that: a density pair under the floor does not give the 0.5 its
/// ratio would, and a zero competitor above the floor gives the full weight.
#[test]
fn balance_heuristic_drops_the_weight_under_the_denominator_floor() {
    assert_eq!(balance_heuristic(1e-13, 1e-13), 0.0);
    assert_eq!(balance_heuristic(0.0, 1e-6), 0.0);
    assert_eq!(balance_heuristic(1e-6, 0.0), 1.0);
    assert_eq!(balance_heuristic(1e-6, 1e-6), 0.5);
}

/// `apply_frosted_bounce` multiplies every channel's `path_pdf` by the probability of the branch it
/// took (`r_unpol` for a reflect, `1 - r_unpol` for a transmit), leaves the intensity unscaled,
/// and takes each branch at about its probability.
#[test]
fn frosted_bounce_multiplies_path_pdf_by_the_branch_probability() {
    use super::super::refraction::{BounceRefractionGeometry, R_UNPOL_PDF_MAX, R_UNPOL_PDF_MIN};
    let material = GemMaterial::new_custom("frosted probe", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0]);
    let ctx = RayMaterialContext {
        material: &material,
        lambdas: [550.0; NUM_CHANNELS],
        hero_idx: 0,
        c_axis: Vec3::Y,
        is_anisotropic: false,
        enable_internal_mode_coupling: true,
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = super::super::intersect::build_plane_soa(&planes);
    let nee = super::NeeContext {
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        plane_soa: &plane_soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        enabled: false,
        edge_band: None,
        sun_key_dir: None,
        spectral_bases: [crate::renderer::env_map::SpectralBasis::at(550.0); NUM_CHANNELS],
    };
    let lambdas = [550.0f32; NUM_CHANNELS];

    // Air to glass at a grazing 78 degrees, where both branches are likely.
    let (n1, n2, cos_i) = (1.0f32, 1.5f32, 0.2f32);
    let sin2_t = ((n1 / n2) * (n1 / n2)) * (-cos_i).mul_add(cos_i, 1.0);
    let cos_t = (1.0 - sin2_t).sqrt();
    let r_s = n1.mul_add(cos_i, -n2 * cos_t) / n1.mul_add(cos_i, n2 * cos_t);
    let r_p = n2.mul_add(cos_i, -n1 * cos_t) / n2.mul_add(cos_i, n1 * cos_t);
    let r_unpol = (0.5 * r_p.mul_add(r_p, r_s * r_s)).clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX);
    assert!(
        (0.2..0.5).contains(&r_unpol),
        "the geometry must give both branches room: {r_unpol}"
    );
    let geo = BounceRefractionGeometry {
        cos_i,
        n1,
        n2,
        sin2_t,
        ..BounceRefractionGeometry::default()
    };
    let trials = 2000u32;
    let mut reflected = 0u32;
    for seed in 0..trials {
        let mut stokes = [StokesVector::unpolarized(0.8); NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let mut radiance = [0.0f32; NUM_CHANNELS];
        let (_, inside_after, _, carry) = super::apply_frosted_bounce(
            &FrostedBounce {
                ctx: &ctx,
                geo: &geo,
                normal: Vec3::Z,
                hit_point: Vec3::ZERO,
                inside_gem: false,
                is_extraordinary: false,
                rng_seed: hash_u32(seed),
                bounce: 2,
                nee,
                lambdas: &lambdas,
            },
            &mut stokes,
            &mut path_pdf,
            &mut radiance,
        );
        // Starting outside the gem, a reflect stays outside and a transmit enters.
        let reflect = !inside_after;
        let expected = if reflect { r_unpol } else { 1.0 - r_unpol };
        for k in 0..NUM_CHANNELS {
            assert!(
                (path_pdf[k] - expected).abs() <= 1e-6,
                "seed {seed}, channel {k}: path pdf {} vs branch probability {expected}",
                path_pdf[k]
            );
            assert_eq!(stokes[k].intensity().to_bits(), 0.8f32.to_bits());
        }
        assert!(carry.is_none(), "no NEE, no MIS carry");
        reflected += u32::from(reflect);
    }
    let p = f64::from(r_unpol);
    let se = (p * (1.0 - p) / f64::from(trials)).sqrt();
    assert!(
        (f64::from(reflected) / f64::from(trials) - p).abs() <= 5.0 * se,
        "{reflected} of {trials} reflected, expected {p}"
    );
}

/// Past the critical angle (glass to air) `apply_frosted_bounce` forces a reflect with
/// probability one, so it leaves `path_pdf` untouched (no pdf division).
#[test]
fn frosted_bounce_leaves_path_pdf_untouched_on_total_internal_reflection() {
    use super::super::refraction::BounceRefractionGeometry;
    let material = GemMaterial::new_custom("frosted probe", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0]);
    let ctx = RayMaterialContext {
        material: &material,
        lambdas: [550.0; NUM_CHANNELS],
        hero_idx: 0,
        c_axis: Vec3::Y,
        is_anisotropic: false,
        enable_internal_mode_coupling: true,
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = super::super::intersect::build_plane_soa(&planes);
    let nee = super::NeeContext {
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        plane_soa: &plane_soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        enabled: false,
        edge_band: None,
        sun_key_dir: None,
        spectral_bases: [crate::renderer::env_map::SpectralBasis::at(550.0); NUM_CHANNELS],
    };
    let lambdas = [550.0f32; NUM_CHANNELS];
    let tir = BounceRefractionGeometry {
        cos_i: 0.3,
        n1: 1.5,
        n2: 1.0,
        sin2_t: 2.0,
        ..BounceRefractionGeometry::default()
    };
    let mut stokes = [StokesVector::unpolarized(0.8); NUM_CHANNELS];
    let mut path_pdf = [1.0f32; NUM_CHANNELS];
    let mut radiance = [0.0f32; NUM_CHANNELS];
    let (_, inside_after, _, _) = super::apply_frosted_bounce(
        &FrostedBounce {
            ctx: &ctx,
            geo: &tir,
            normal: Vec3::Z,
            hit_point: Vec3::ZERO,
            inside_gem: true,
            is_extraordinary: false,
            rng_seed: hash_u32(1),
            bounce: 2,
            nee,
            lambdas: &lambdas,
        },
        &mut stokes,
        &mut path_pdf,
        &mut radiance,
    );
    assert!(inside_after, "a TIR reflect stays inside the gem");
    assert_eq!(path_pdf, [1.0; NUM_CHANNELS]);
}

// The NEE-on/off unbiasedness check lives in `transport::tests::nee_tests`: it needs the private
// `trace_spectral_ray_inner`, which the public `trace_spectral_ray` wrapper cannot replace with
// an explicit NEE-on/off override.

/// The inclusion coefficient is per model unit and independent of the stone's size: with a
/// colorless medium, the scatter decision and the model-space free path of every seed are the
/// same whatever `path_scale` (unset 1.0, 7 mm / 7 = 1.0, 10.87 mm / 7, a per-mm 3.5), and so
/// the transmittance of the survivors in model units.
#[test]
fn scattering_statistics_do_not_depend_on_the_stone_size() {
    let sigma_s = 0.3f32;
    let hit_t = 1.5f32;
    let run = |path_scale: f32| {
        let alphas = [0.0f32; NUM_CHANNELS];
        let mut scattered = 0u32;
        // The free path of every seed, `None` for a survivor: compared seed by seed.
        let mut free_paths: Vec<Option<f32>> = Vec::new();
        let mut survivor_weight = 0.0f64;
        for seed in 0..3000u32 {
            let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
            let mut path_pdf = [1.0f32; NUM_CHANNELS];
            if let Some((t_free, _)) = maybe_scatter_or_extinguish(
                HazeScatterParams {
                    alphas: &alphas,
                    sigma_s_model: sigma_s,
                    g: 0.0,
                    hero_idx: 0,
                    ray_dir: Vec3::Z,
                    hit_t,
                    path_scale,
                    rng_seed: seed,
                    bounce: 0,
                },
                &mut stokes,
                &mut path_pdf,
            ) {
                scattered += 1;
                free_paths.push(Some(t_free));
            } else {
                survivor_weight += f64::from(path_pdf[0]);
                free_paths.push(None);
            }
        }
        (scattered, free_paths, survivor_weight)
    };
    let (base_count, base_paths, base_weight) = run(1.0);
    assert!(
        base_count > 0 && base_count < 3000,
        "a mixed outcome: {base_count}"
    );
    // Survivors carry exp(-sigma_s * hit_t) in model units, whatever the scale.
    let expected = f64::from(-(sigma_s * hit_t)).exp();
    let base_per_survivor = base_weight / f64::from(3000 - base_count);
    assert!(
        (base_per_survivor - expected).abs() < 1e-3,
        "scale 1: {base_per_survivor} vs {expected}"
    );
    for path_scale in [10.87_f32 / 7.0, 3.5, 0.4] {
        let (count, paths, weight) = run(path_scale);
        assert!(
            count.abs_diff(base_count) <= 2,
            "scale {path_scale}: {count} scatters vs {base_count}"
        );
        // A seed whose outcome flips at the boundary is skipped; every other seed has the same
        // free path.
        for (a, b) in paths.iter().zip(&base_paths) {
            if let (Some(a), Some(b)) = (a, b) {
                assert!((a - b).abs() <= 1e-3 * b.abs().max(1.0), "{a} vs {b}");
            }
        }
        let per_survivor = weight / f64::from(3000 - count);
        assert!(
            (per_survivor - expected).abs() < 1e-3,
            "scale {path_scale}: {per_survivor} vs {expected}"
        );
    }
}
