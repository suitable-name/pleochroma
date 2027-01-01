//! End to end: the escape radiance a path accumulates through `accumulate_miss_radiance`
//! under the analytic sun, with the light technique's balance weight `w` applied.

use super::super::bounce::accumulate_miss_radiance;
use crate::optics::{
    polarization::StokesVector,
    raytracer::{
        NUM_CHANNELS, Ray,
        environment::EnvironmentSource,
        refraction::{DirectionMatch, ExitSplitCtx},
    },
};
use glam::Vec3;

const LAMBDAS: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];

/// The radiance a bare escape along `dir` accumulates under `environment` with balance weight
/// `mis_weight` (unit Stokes intensity in every channel, no tray scale).
fn escape(environment: EnvironmentSource<'_>, dir: Vec3, mis_weight: f32) -> [f32; NUM_CHANNELS] {
    let planes = crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
    let mut split = [0.0f32; NUM_CHANNELS];
    let exit = ExitSplitCtx {
        plane_soa: &planes,
        tools: crate::geometry::tool::PreparedTools::none(),
        environment,
        studio: environment.studio_lights(),
        observer: Vec3::ZERO,
        split_radiance: &mut split,
        enabled: false,
        compat: [u8::MAX; NUM_CHANNELS],
        field_solve_failures: crate::optics::raytracer::FieldSolveFailures::NONE,
        split_mis_weight: 1.0,
        rounded_edges: false,
        direction_match: DirectionMatch::default(),
        spectral_bases: LAMBDAS.map(crate::renderer::env_map::SpectralBasis::at),
    };
    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let mut radiance = [0.0f32; NUM_CHANNELS];
    let ray = Ray {
        origin: Vec3::ZERO,
        dir,
    };
    accumulate_miss_radiance(
        &exit,
        ray,
        &LAMBDAS,
        &stokes,
        mis_weight,
        1.0,
        &mut radiance,
    );
    radiance
}

fn sun(preset: crate::optics::LightingPreset) -> (EnvironmentSource<'static>, Vec3) {
    let (yaw, pitch) = (0.4f32, 1.2f32);
    let key_dir = crate::optics::studio_rig::StudioRig::new(yaw, pitch).key_dir;
    (preset.studio(1.3, yaw, pitch), key_dir)
}

/// A path that sees the sky but not the sun disc gets the sky at full weight whatever the
/// light technique's weight `w` is; a path that sees the disc gets `sky + w * sun`, and with the
/// light-sampled share `(1 - w) * sun` the two techniques sum to the analytic radiance
/// `sky + sun` (the radiance of the same environment at weight 1). The sky level is the
/// independent evaluation of `DaylightDome`, the same sky without the disc. Bound: each of the
/// four terms carries at most a few f32 roundings (`2^-23` relative each) of the largest value
/// `sky + sun`, so `1e-5` of it is generous and still far below the error of dropping `(1 - w) * sky`.
#[test]
fn escape_radiance_keeps_the_sky_at_full_weight_and_conserves_energy_with_the_sun() {
    let (sun_env, key_dir) = sun(crate::optics::LightingPreset::DaylightSun);
    let (dome_env, _) = sun(crate::optics::LightingPreset::DaylightDome);

    // Sky only: 30 degrees off the key, far outside the 0.27 degree disc.
    let (sin_a, cos_a) = 30.0f32.to_radians().sin_cos();
    let sky_dir = (key_dir * cos_a + key_dir.any_orthonormal_vector() * sin_a).normalize();
    let full = escape(sun_env, sky_dir, 1.0);
    for w in [0.0f32, 0.37, 0.999] {
        let got = escape(sun_env, sky_dir, w);
        for k in 0..NUM_CHANNELS {
            assert_eq!(
                got[k].to_bits(),
                full[k].to_bits(),
                "sky, w {w}, channel {k}"
            );
        }
    }

    // Through the disc.
    let total = escape(sun_env, key_dir, 1.0);
    let sky = escape(dome_env, key_dir, 1.0);
    for w in [0.0f32, 0.37, 0.999] {
        let got = escape(sun_env, key_dir, w);
        for k in 0..NUM_CHANNELS {
            let sun_k = total[k] - sky[k];
            assert!(sun_k > 0.0, "the disc adds radiance, channel {k}");
            let bound = 1e-5 * total[k];
            // The BSDF-sampled share: the sky in full, the sun at weight w.
            assert!(
                (got[k] - w.mul_add(sun_k, sky[k])).abs() <= bound,
                "w {w}, channel {k}: {} vs {}",
                got[k],
                w.mul_add(sun_k, sky[k])
            );
            // Plus the light-sampled share: the analytic radiance.
            assert!(
                ((1.0 - w).mul_add(sun_k, got[k]) - total[k]).abs() <= bound,
                "w {w}, channel {k}: energy not conserved"
            );
        }
    }
}

/// Partial visibility: a key just above the horizon (`key.y` = 0.025, the middle of the
/// sun's `0..0.05` fade) leaves the disc at about half its radiance. The sun's share of an escape
/// along the key is then the faded sun only; the sky stays at full weight and the weight `w` of
/// the light technique applies to the visible solar share alone, so the two techniques still
/// sum to the analytic radiance `sky + faded sun` (bound as in the full-visibility test).
#[test]
fn a_partly_faded_sun_weights_only_its_visible_share_and_conserves_the_energy() {
    use crate::optics::raytracer::environment::{environment_nee_pdf, sun::sun_radiance_factor};

    let yaw = 0.4f32;
    let pitch = 0.025f32.asin();
    let key_dir = crate::optics::studio_rig::StudioRig::new(yaw, pitch).key_dir;
    let fade = sun_radiance_factor(key_dir) / sun_radiance_factor(Vec3::Y);
    assert!(
        (0.3..0.7).contains(&fade),
        "the sun is partly faded: {fade}"
    );
    let sun_env = crate::optics::LightingPreset::DaylightSun.studio(1.3, yaw, pitch);
    let dome_env = crate::optics::LightingPreset::DaylightDome.studio(1.3, yaw, pitch);
    assert!(
        environment_nee_pdf(sun_env, None, key_dir) > 0.0,
        "a partly visible sun is still light-sampled"
    );
    let total = escape(sun_env, key_dir, 1.0);
    let sky = escape(dome_env, key_dir, 1.0);
    for w in [0.0f32, 0.37, 0.999] {
        let got = escape(sun_env, key_dir, w);
        for k in 0..NUM_CHANNELS {
            let sun_k = total[k] - sky[k];
            assert!(
                sun_k > 0.0,
                "the faded disc still adds radiance, channel {k}"
            );
            let bound = 1e-5 * total[k];
            assert!(
                (got[k] - w.mul_add(sun_k, sky[k])).abs() <= bound,
                "w {w}, channel {k}: the weight must apply to the sun's share only"
            );
            assert!(
                ((1.0 - w).mul_add(sun_k, got[k]) - total[k]).abs() <= bound,
                "w {w}, channel {k}: energy not conserved"
            );
        }
    }
}

/// A key below the horizon (sun fade 0) aimed down at a narrow
/// ground lobe. The sun has no radiance there, so a BSDF-sampled escape along the key direction
/// sees exactly the dome without the sun and must keep full weight whatever the light
/// technique's weight is (scaling sky and tray by `w < 1` would lose energy); the sun's light
/// sampling offers no draw and no density, so no energy is owed to it.
#[test]
fn a_below_horizon_sun_leaves_the_background_radiance_at_full_weight() {
    let (yaw, pitch) = (0.4f32, -0.6f32);
    let key_dir = crate::optics::studio_rig::StudioRig::new(yaw, pitch).key_dir;
    assert!(key_dir.y < -0.3, "the key is below the horizon: {key_dir}");
    assert_eq!(
        crate::optics::raytracer::environment::sun::sun_radiance_factor(key_dir),
        0.0
    );
    let sun_env = crate::optics::LightingPreset::DaylightSun.studio(1.3, yaw, pitch);
    let dome_env = crate::optics::LightingPreset::DaylightDome.studio(1.3, yaw, pitch);
    assert!(
        crate::optics::raytracer::environment::sample_environment_for_nee(sun_env, None, 0.5, 0.5)
            .is_none()
            || crate::optics::raytracer::environment::environment_nee_pdf(sun_env, None, key_dir)
                == 0.0,
        "a faded sun has no light-sampling density"
    );
    // The narrow ground lobe: directions within a few degrees of the key.
    for offset in [0.0f32, 0.5, 2.0] {
        let (sin_a, cos_a) = offset.to_radians().sin_cos();
        let dir = (key_dir * cos_a + key_dir.any_orthonormal_vector() * sin_a).normalize();
        let dome = escape(dome_env, dir, 1.0);
        for w in [0.0f32, 0.3, 0.9] {
            let got = escape(sun_env, dir, w);
            for k in 0..NUM_CHANNELS {
                assert_eq!(
                    got[k].to_bits(),
                    dome[k].to_bits(),
                    "offset {offset} deg, w {w}, channel {k}"
                );
            }
        }
    }
}
