//! Tests for the analytic next-event estimation of the studio rigs: the `DaylightSun` light
//! sample, its balance-heuristic weights and the frosted-exterior deposit.

use super::{
    super::{
        NUM_CHANNELS,
        environment::{
            EnvironmentSource, LightingPreset, effective_light_mis, environment_nee_pdf,
            sample_environment_channel, sample_environment_for_nee,
        },
        sampling::hash_u32,
    },
    balance_heuristic,
};
use crate::{geometry::cuts::StandardGemCuts, optics::polarization::StokesVector};
use glam::Vec3;

/// [`sample_environment_for_nee`]/[`environment_nee_pdf`] must both decline for
/// the `Studio` rig -- NEE is HDR-map-only apart from the `DaylightSun` model's analytic
/// disc (see [`NeeContext`](super::NeeContext)'s doc comment and the sun tests below): the
/// studio rig has no importance distribution to draw a light sample from.
#[test]
fn nee_sampling_is_a_no_op_for_the_studio_rig() {
    let studio = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    assert!(sample_environment_for_nee(studio, None, 0.3, 0.7).is_none());
    assert_eq!(environment_nee_pdf(studio, None, Vec3::Y), 0.0);
}

/// Sun environment used by the analytic-NEE tests: `DaylightSun` at a high key (cosine at
/// the horizontal plane about 0.93), exposure 1.3.
fn sun_environment() -> (EnvironmentSource<'static>, Vec3) {
    let (yaw, pitch) = (0.4f32, 1.2f32);
    let key_dir = crate::optics::studio_rig::StudioRig::new(yaw, pitch).key_dir;
    (LightingPreset::DaylightSun.studio(1.3, yaw, pitch), key_dir)
}

/// Only `DaylightSun` offers a light-sampling technique among the analytic rigs, and its
/// draws are uniform over the 0.27 degree disc with the matching constant pdf: every
/// sampled direction is a unit vector inside the disc, its pdf is `1 / solid angle`, the
/// independently evaluated `environment_nee_pdf` agrees there and is `0` outside, and the
/// radial distribution is uniform in solid angle (half the draws inside the half-area
/// radius).
#[test]
fn sun_nee_draws_are_uniform_over_the_disc_with_the_matching_pdf() {
    let (environment, key_dir) = sun_environment();
    // cos(0.27 deg) as the rig stores it, and the disc's solid angle `2 pi (1 - cos)`.
    let disc_cos = 0.999_988_9f32;
    let omega = std::f32::consts::TAU * (1.0 - disc_cos);
    let grid = 64u32;
    let mut inner_half = 0u32;
    for i in 0..grid {
        for j in 0..grid {
            let u0 = (i as f32 + 0.5) / grid as f32;
            let u1 = (j as f32 + 0.5) / grid as f32;
            let sample = sample_environment_for_nee(environment, None, u0, u1)
                .expect("the sun always offers a draw");
            assert!((sample.dir.length() - 1.0).abs() < 1e-5, "unit direction");
            assert!(
                sample.dir.dot(key_dir) >= disc_cos - 2e-7,
                "draw ({u0}, {u1}) left the disc: cos {}",
                sample.dir.dot(key_dir)
            );
            assert!(
                sample.pdf.mul_add(omega, -1.0).abs() < 1e-3,
                "pdf {} vs 1 / solid angle {}",
                sample.pdf,
                1.0 / omega
            );
            assert_eq!(
                environment_nee_pdf(environment, None, sample.dir).to_bits(),
                sample.pdf.to_bits(),
                "the independent pdf must equal the draw's pdf"
            );
            // Half the area: radius theta_max / sqrt(2), i.e. 1 - cos <= (1 - disc_cos) / 2.
            if sample.dir.dot(key_dir) >= (1.0 - disc_cos).mul_add(-0.5, 1.0) {
                inner_half += 1;
            }
        }
    }
    let fraction = inner_half as f32 / (grid * grid) as f32;
    assert!(
        (fraction - 0.5).abs() < 0.04,
        "uniform in solid angle: {fraction} of the draws inside the half-area radius"
    );
    // Outside the disc the independent pdf is zero (0.4 degrees off the key).
    let (sin_a, cos_a) = 0.4f32.to_radians().sin_cos();
    let outside = (key_dir * cos_a + key_dir.any_orthonormal_vector() * sin_a).normalize();
    assert_eq!(environment_nee_pdf(environment, None, outside), 0.0);
    // The other analytic rigs have no technique at all.
    for preset in [
        LightingPreset::LightTent,
        LightingPreset::DaylightDome,
        LightingPreset::IsoHemisphere,
        LightingPreset::RingLights,
    ] {
        let rig = preset.studio(1.0, 0.4, 1.2);
        assert!(
            sample_environment_for_nee(rig, None, 0.3, 0.7).is_none(),
            "{preset:?}"
        );
        assert_eq!(environment_nee_pdf(rig, None, key_dir), 0.0, "{preset:?}");
    }
}

/// The studio lights and the radiance of the sun environment and of the same sky without the sun
/// (`DaylightDome`) along `dir`, at 550 nm: the sun disc's own radiance is their difference.
fn sun_and_dome_radiance(environment: EnvironmentSource<'_>, dir: Vec3) -> (f64, f64) {
    let EnvironmentSource::Studio {
        exposure,
        light_yaw,
        light_pitch,
        ..
    } = environment
    else {
        unreachable!("the sun environment is a studio rig");
    };
    let dome_env = LightingPreset::DaylightDome.studio(exposure, light_yaw, light_pitch);
    let lights = environment.studio_lights();
    let dome_lights = dome_env.studio_lights();
    let total = sample_environment_channel(environment, dir, 550.0, lights.as_ref(), Vec3::ZERO);
    let dome = sample_environment_channel(dome_env, dir, 550.0, dome_lights.as_ref(), Vec3::ZERO);
    (f64::from(total), f64::from(dome))
}

/// Only the sun disc competes with the sun's light sampling, so a BSDF-sampled escape
/// weights just the sun's share of the radiance and the sky keeps weight 1. Along the key
/// direction the effective weight is `(sky + w * sun) / (sky + sun)` for the balance weight
/// `w` of the light technique, measured against an independent evaluation of the same sky
/// (`DaylightDome`). The two techniques then conserve the radiance with the sky included:
/// `w_eff * (sky + sun) + (1 - w) * sun = sky + sun`, since light sampling adds
/// `(1 - w) * sun`. A direction outside the disc keeps the weight 1 exactly. (Weighting
/// the whole escape, sky included, would drop `(1 - w) * sky` of every path that
/// meets the disc.)
#[test]
fn the_sun_mis_weight_applies_to_the_solar_share_and_conserves_the_radiance() {
    let (environment, key_dir) = sun_environment();
    let lights = environment.studio_lights();
    let (total, dome) = sun_and_dome_radiance(environment, key_dir);
    let sun = total - dome;
    assert!(
        sun > 1_000.0 * dome,
        "the disc outshines the sky: {sun} vs {dome}"
    );
    for w in [0.0f32, 0.37, 0.999] {
        let effective = f64::from(effective_light_mis(
            environment,
            lights.as_ref(),
            Vec3::ZERO,
            key_dir,
            w,
        ));
        let expected = f64::from(w).mul_add(sun, dome) / total;
        assert!(
            (effective / expected - 1.0).abs() < 1e-3,
            "w = {w}: effective {effective} vs {expected}"
        );
        // The path-sampled technique plus the light-sampled one reproduce the whole radiance.
        let conserved = effective.mul_add(total, f64::from(1.0 - w) * sun);
        assert!(
            (conserved / total - 1.0).abs() < 1e-5,
            "w = {w}: {conserved} vs {total}"
        );
    }
    // The sky outside the disc is never light-sampled.
    let (sin_a, cos_a) = 0.4f32.to_radians().sin_cos();
    let outside = (key_dir * cos_a + key_dir.any_orthonormal_vector() * sin_a).normalize();
    for w in [0.0f32, 0.5] {
        let effective = effective_light_mis(environment, lights.as_ref(), Vec3::ZERO, outside, w);
        assert_eq!(
            effective.to_bits(),
            1.0f32.to_bits(),
            "w = {w} outside the disc"
        );
    }
    // A weight of exactly `1.0` stays `1.0` (and needs no studio lights).
    let unit = effective_light_mis(environment, None, Vec3::ZERO, key_dir, 1.0);
    assert_eq!(unit.to_bits(), 1.0f32.to_bits());
}

/// A sun the horizon fade switched off (key at or below the horizon, `sun_radiance_factor ==
/// 0`) has no light-sampling technique: no draw, a zero pdf along the key, and so the full weight
/// for the sky a path-sampled escape sees there. A pdf of `1 / Omega`
/// inside the disc regardless of the fade would cut that sky to the balance weight (near
/// zero for a broad lobe). A key just above the fade start has a partial sun and a weight
/// between the two.
#[test]
fn a_switched_off_sun_has_no_light_technique_and_keeps_the_sky_at_full_weight() {
    let below_pitch = -0.1f32;
    let environment = LightingPreset::DaylightSun.studio(1.0, 0.4, below_pitch);
    let key_dir = crate::optics::studio_rig::StudioRig::new(0.4, below_pitch).key_dir;
    assert!(key_dir.y < 0.0);
    let lights = environment.studio_lights();
    assert!(sample_environment_for_nee(environment, None, 0.3, 0.7).is_none());
    assert_eq!(environment_nee_pdf(environment, None, key_dir), 0.0);
    // A narrow ground lobe of density 1e-4 against `1 / Omega`: the weight stays 1.
    let w = balance_heuristic(1.0e-4, environment_nee_pdf(environment, None, key_dir));
    assert_eq!(w, 1.0);
    let effective = effective_light_mis(environment, lights.as_ref(), Vec3::ZERO, key_dir, w);
    assert_eq!(effective.to_bits(), 1.0f32.to_bits());
    // A partial sun (fade between 0 and 1) is light-sampled again.
    let partial_pitch = 0.02f32.asin();
    let partial = LightingPreset::DaylightSun.studio(1.0, 0.4, partial_pitch);
    let partial_key = crate::optics::studio_rig::StudioRig::new(0.4, partial_pitch).key_dir;
    assert!(sample_environment_for_nee(partial, None, 0.3, 0.7).is_some());
    assert!(environment_nee_pdf(partial, None, partial_key) > 0.0);
}

/// The shadow ray of the direct light uses the rule of the ray itself. From
/// the underside of a stone with tools, a bent normal can face a light that lies behind the
/// sharp facet; that light is seen. Fails when the probe starts inside the hull and hits the
/// stone.
#[test]
fn a_light_behind_the_sharp_facet_of_a_rounded_edge_is_not_shadowed() {
    let (environment, key_dir) = sun_environment();
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = super::super::intersect::build_plane_soa(&planes);
    let dimple = [crate::geometry::tool::ToolPrimitive::ball(
        glam::Vec3::new(0.0, -0.2, 0.0),
        0.05,
    )];
    let tools = crate::geometry::tool::PreparedTools::new(&dimple);
    let lambdas: [f32; NUM_CHANNELS] = std::array::from_fn(|k| 40.0_f32.mul_add(k as f32, 420.0));
    let nee = super::NeeContext {
        environment,
        plane_soa: &plane_soa,
        tools: &tools,
        enabled: true,
        edge_band: None,
        sun_key_dir: Some(key_dir),
        spectral_bases: lambdas.map(crate::renderer::env_map::SpectralBasis::at),
    };
    // The surface point opposite the light, so that the way to it crosses the stone.
    let towards = super::super::Ray {
        origin: -3.0 * key_dir,
        dir: key_dir,
    };
    let hit = super::super::intersect_polyhedron(towards, &planes).expect("meets the stone");
    let point = towards.origin + hit.t * towards.dir;
    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let mut deposit = [0.0f32; NUM_CHANNELS];
    super::frosted::nee_contribution_frosted_exterior(
        &super::frosted::FrostedNeePoint {
            nee,
            origin: point,
            lambdas: &lambdas,
            ext_normal: key_dir,
            rng_seed: 7,
            bounce: 3,
        },
        &stokes,
        &mut deposit,
    );
    assert!(deposit.iter().all(|&d| d > 0.0), "{deposit:?}");
}

/// The frosted-exterior NEE deposit of an analytic-sun draw equals the analytic direct-light
/// value `(cos / pi) * Omega * L_sun(lambda)` per channel -- the light sample's radiance
/// is the sun's `factor * (spd * exposure)`, the same expression the BSDF-sampled lookup
/// evaluates inside the disc -- and a surface facing away gets none.
#[test]
fn frosted_exterior_nee_deposits_the_analytic_sun_value() {
    let (environment, key_dir) = sun_environment();
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = super::super::intersect::build_plane_soa(&planes);
    let lambdas: [f32; NUM_CHANNELS] = std::array::from_fn(|k| 40.0_f32.mul_add(k as f32, 420.0));
    let nee = super::NeeContext {
        environment,
        plane_soa: &plane_soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        enabled: true,
        edge_band: None,
        sun_key_dir: Some(key_dir),
        spectral_bases: lambdas.map(crate::renderer::env_map::SpectralBasis::at),
    };
    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let omega = f64::from(std::f32::consts::TAU * (1.0 - 0.999_988_9f32));
    for seed in 0..32u32 {
        let mut deposit = [0.0f32; NUM_CHANNELS];
        super::frosted::nee_contribution_frosted_exterior(
            &super::frosted::FrostedNeePoint {
                nee,
                origin: Vec3::ZERO,
                lambdas: &lambdas,
                ext_normal: key_dir,
                rng_seed: hash_u32(seed),
                bounce: 3,
            },
            &stokes,
            &mut deposit,
        );
        for k in 0..NUM_CHANNELS {
            let spd = f64::from(LightingPreset::DaylightSun.spectral_power(lambdas[k]));
            // cos is 1 - O(1e-5) over the disc; the horizon blend at this key is 1.
            let expected = std::f64::consts::FRAC_1_PI * omega * 40_000.0 * spd * 1.3;
            assert!(
                (f64::from(deposit[k]) / expected - 1.0).abs() < 2e-3,
                "seed {seed} channel {k}: deposit {} vs analytic {expected}",
                deposit[k]
            );
        }
    }
    // A surface facing away from the sun gets no light sample.
    let mut dark = [0.0f32; NUM_CHANNELS];
    super::frosted::nee_contribution_frosted_exterior(
        &super::frosted::FrostedNeePoint {
            nee,
            origin: Vec3::ZERO,
            lambdas: &lambdas,
            ext_normal: -key_dir,
            rng_seed: 7,
            bounce: 3,
        },
        &stokes,
        &mut dark,
    );
    assert_eq!(dark, [0.0; NUM_CHANNELS]);
}
