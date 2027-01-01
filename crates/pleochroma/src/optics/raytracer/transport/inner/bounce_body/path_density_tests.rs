//! The spectral-MIS densities are relative: a common factor on `path_pdf` changes no sample.

use super::*;
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        raytracer::{intersect::build_plane_soa, refraction::DirectionMatch},
    },
    renderer::env_map::EnvironmentMap,
};

/// Seeds traced.
const SEEDS: u32 = 64;
/// Seeds that must enter the stone, escape and carry light.
const MIN_CHECKED: u32 = 16;
/// 2^-70: the factor put on every density after the entry, far below the `1e-12` guard of the
/// weight sites, and exact in `f32`.
const COMMON_FACTOR: f32 = 8.470_329_5e-22;

/// One path through the scene; every density is multiplied by `factor` once, after the first
/// event. `None` when the camera ray is reflected at the entry or the path does not escape.
fn traced(scene: TraceScene<'_>, seed: u32, factor: f32) -> Option<Vec3> {
    let switches = TraceSwitches {
        internal_mode_coupling: true,
        exit_splitting: true,
        nee: true,
        direction_match: DirectionMatch::default(),
        estimator: Estimator::Branching,
    };
    // 39 degrees onto the table: the blue hero separates from its neighbours at the entry.
    let ray = Ray {
        origin: Vec3::new(1.7, 2.5, 0.0),
        dir: Vec3::new(-0.8, -1.0, 0.05).normalize(),
    };
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut path = PathState::new(scene, ray, seed, 0.05, switches, &mut split_radiance);
    for bounce in 0..path.bounce_limit() {
        let flow = path.run_bounce(bounce, &mut None, &mut None);
        if bounce == 0 {
            if !path.inside_gem {
                return None;
            }
            assert_ne!(
                path.exit_split_ctx.compat[HERO_IDX],
                u8::MAX,
                "test premise: the entry separates the hero from part of the comb"
            );
            for density in &mut path.path_pdf {
                *density *= factor;
            }
        }
        if matches!(flow, Flow::Stop) {
            break;
        }
    }
    let escaped = path.path_escaped;
    escaped.then(|| path.finish())
}

/// A hazy Diamond under a uniform map: the sample of a path whose densities carry a common
/// factor of 2^-70 equals the sample of the same path without it.
#[test]
fn a_common_factor_on_the_densities_does_not_change_the_sample() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let material = GemMaterial::diamond().with_scattering(1.5, 0.3);
    let env_map = EnvironmentMap::uniform(1, 1, [2.5; 3]);
    let scene = TraceScene {
        planes: &planes,
        tools: crate::geometry::tool::PreparedTools::none(),
        plane_soa: &plane_soa,
        facet_finishes: &[],
        ideal_surface: true,
        material: &material,
        fluorescence: Fluorescence::none(),
        max_bounces: 256,
        environment: EnvironmentSource::hdr(&env_map),
        surface_glare: 1.0,
        surface: crate::optics::raytracer::surface::SurfaceScene::IDEAL,
        zone_kernels: None,
        tables: None,
        studio_lights: None,
    };
    let mut checked = 0u32;
    for seed in 0..SEEDS {
        let (Some(plain), Some(scaled)) =
            (traced(scene, seed, 1.0), traced(scene, seed, COMMON_FACTOR))
        else {
            continue;
        };
        if plain.max_element() <= 0.0 {
            continue;
        }
        checked += 1;
        let error = (scaled - plain).abs().max_element();
        assert!(
            error <= 1e-5 * plain.max_element(),
            "seed {seed}: plain {plain:?}, with the common factor {scaled:?}"
        );
    }
    assert!(checked >= MIN_CHECKED, "only {checked} seeds were checked");
}
