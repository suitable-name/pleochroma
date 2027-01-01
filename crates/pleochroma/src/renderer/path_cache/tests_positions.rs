//! Tests of the adaptive position rule: the edge test, the agreement test and the probe pins.

use glam::Vec3;

use super::{
    CacheOptions, PathCacheFrame, Shader,
    build::TraceKit,
    positions::{
        BuildSettings, K_MAX, K0, PROBE_LOBES, PROBE_SCALE, PositionData, build_pixel,
        levels_agree, positions_disagree,
    },
    tests_support::{Rig, glass, uniaxial_glass},
};
use crate::{
    optics::raytracer::{
        pixel_rotations, refraction::InjectedFieldSolveFailure, transport::PreparedMaterial,
    },
    renderer::{frame_scene::StoneExtras, whitted::CUTOFF},
};

/// A 32 x 32 frame of a cube seen from above: its silhouette crosses pixels.
const SIZE: u32 = 32;

/// The positions of the pixels `pixels` of the frame, built with `settings`.
fn build_pixels(
    settings: &BuildSettings,
    pixels: &[(u32, u32)],
) -> Vec<((u32, u32), Vec<PositionData>)> {
    let rig = Rig::cube_from_above(glass());
    let scene = rig.scene(SIZE, 8);
    let prepared = PreparedMaterial::new(&rig.material);
    let kit = TraceKit::new(
        &rig.planes,
        &rig.soa,
        &prepared,
        (scene.max_bounces, CUTOFF),
        settings.dispersion_gate,
    )
    .expect("the rig's material is one the cache traces");
    pixels
        .iter()
        .map(|&xy| (xy, build_pixel(&kit, &scene, xy, settings)))
        .collect()
}

/// Fails if the cache build drops a failed field solve and keeps the pixel's
/// incomplete records (the pixel is then not left to the tracer, which reports it).
#[test]
fn a_pixel_with_a_failed_solve_is_left_to_the_tracer() {
    let rig = Rig::brilliant(uniaxial_glass());
    let scene = rig.scene(SIZE, 8);
    let prepared = PreparedMaterial::new(&rig.material);
    let settings = BuildSettings::default();
    let kit = TraceKit::new(
        &rig.planes,
        &rig.soa,
        &prepared,
        (scene.max_bounces, CUTOFF),
        settings.dispersion_gate,
    )
    .expect("the rig's material is one the cache traces");
    let centre = (SIZE / 2, SIZE / 2);
    assert!(!build_pixel(&kit, &scene, centre, &settings).is_empty());

    let _injected = InjectedFieldSolveFailure::channel(3);
    assert!(build_pixel(&kit, &scene, centre, &settings).is_empty());
}

/// Completes position 0 of every pixel of `cache` (sample 3).
fn complete_every_pixel(cache: &PathCacheFrame<'_, '_>, shader: &Shader<'_, '_>) {
    for y in 0..SIZE {
        for x in 0..SIZE {
            let rot = pixel_rotations(y * SIZE + x);
            let _ = cache.complete_residual(shader, (x, y), (3, 0), &rot);
        }
    }
}

/// Fails if the host residual completion of a cached GPU pass drops a failed
/// field solve (the frame's report then stays clean), or if the report is not handed out once.
#[test]
fn a_failed_solve_in_a_residual_completion_is_reported_by_the_frame() {
    let rig = Rig::brilliant(uniaxial_glass());
    let scene = rig.scene(SIZE, 8);
    let prepared = PreparedMaterial::new(&rig.material);
    let cache = PathCacheFrame::new(
        &scene,
        &rig.soa,
        StoneExtras::plain(),
        CacheOptions::default(),
    )
    .expect("the cache serves the rig");
    let shader = cache
        .current_shader(&scene, &rig.soa, StoneExtras::plain(), &prepared)
        .expect("the cache serves its own scene");
    // The clean run builds the tiles and is the control.
    complete_every_pixel(&cache, &shader);
    assert!(cache.take_solve_report().is_clean());

    let _injected = InjectedFieldSolveFailure::channel(3);
    complete_every_pixel(&cache, &shader);
    let report = cache.take_solve_report();
    assert!(!report.is_clean());
    for (pixel, lost) in report.pixels() {
        assert!(pixel < SIZE * SIZE);
        assert_eq!(lost.samples, 1, "pixel {pixel}: one completion");
        assert_eq!(
            lost.channels.total(),
            lost.channels.channel(3),
            "pixel {pixel}: only the failed channel"
        );
    }
    assert!(cache.take_solve_report().is_clean(), "handed out once");
}

/// A pixel of the frame whose first-level positions disagree on the facet sequence.
fn an_edge_pixel() -> (u32, u32) {
    let first_level = BuildSettings {
        k_max: K0,
        ..BuildSettings::default()
    };
    let all: Vec<(u32, u32)> = (0..SIZE)
        .flat_map(|y| (0..SIZE).map(move |x| (x, y)))
        .collect();
    build_pixels(&first_level, &all)
        .into_iter()
        .find(|(_, positions)| positions_disagree(positions))
        .map(|(xy, _)| xy)
        .expect("the cube's silhouette crosses at least one pixel")
}

#[test]
fn an_edge_is_found_across_a_facet_edge_and_not_at_the_centre() {
    let first_level = BuildSettings {
        k_max: K0,
        ..BuildSettings::default()
    };
    let edge = an_edge_pixel();
    let built = build_pixels(&first_level, &[edge, (SIZE / 2, SIZE / 2)]);
    assert!(positions_disagree(&built[0].1), "pixel {edge:?}");
    assert_eq!(built[0].1.len(), K0 as usize);
    // The centre of the cube's top face: every position sees the same facet sequence.
    assert!(!built[1].1.is_empty());
    assert!(!positions_disagree(&built[1].1));
    // Nothing to disagree about without positions.
    assert!(!positions_disagree(&[]));
}

#[test]
fn an_infinite_target_stops_after_one_doubling_and_a_zero_target_reaches_k_max() {
    let edge = an_edge_pixel();
    let count_with = |target_noise: f32, k_max: u32| {
        let settings = BuildSettings {
            k_max,
            target_noise,
            ..BuildSettings::default()
        };
        build_pixels(&settings, &[edge])[0].1.len()
    };
    // The first doubling happens before the agreement test, so an edge pixel that agrees at once
    // ends with two levels, `2 * K0` positions.
    assert_eq!(count_with(f32::INFINITY, 16), 2 * K0 as usize);
    // No level agrees to within zero noise: the pixel refines up to the cap.
    assert_eq!(count_with(0.0, 16), 16);
    assert_eq!(count_with(0.0, 8), 8);
}

#[test]
fn levels_agree_follows_the_noise_target() {
    let mean = Vec3::new(0.3, 0.4, 0.5);
    let loose = BuildSettings {
        target_noise: f32::INFINITY,
        ..BuildSettings::default()
    };
    let zero = BuildSettings {
        target_noise: 0.0,
        ..BuildSettings::default()
    };
    assert!(levels_agree(
        mean,
        mean,
        &loose,
        crate::color::HighlightRule::KeepColor
    ));
    // Equal levels have zero noise, which is not below half of a zero target.
    assert!(!levels_agree(
        mean,
        mean,
        &zero,
        crate::color::HighlightRule::KeepColor
    ));
    // Levels that differ strongly do not agree at a tight target.
    let tight = BuildSettings {
        target_noise: 1.0e-3,
        ..BuildSettings::default()
    };
    assert!(!levels_agree(
        Vec3::splat(0.2),
        Vec3::splat(2.0),
        &tight,
        crate::color::HighlightRule::KeepColor
    ));
}

#[test]
fn sanitizing_caps_k_max_at_the_global_cap_unless_k0_is_larger() {
    let huge = BuildSettings {
        k_max: u32::MAX,
        ..BuildSettings::default()
    };
    assert_eq!(huge.sanitized().k_max, K_MAX);
    let wide_k0 = BuildSettings {
        k0: 100,
        k_max: u32::MAX,
        ..BuildSettings::default()
    };
    assert_eq!(wide_k0.sanitized().k_max, 100);
    let small = BuildSettings {
        k_max: 1,
        ..BuildSettings::default()
    };
    assert_eq!(small.sanitized().k_max, K0);
}

#[test]
fn the_probe_environment_constants_are_pinned() {
    const {
        assert!(PROBE_LOBES == 12);
        assert!(PROBE_SCALE == 1.0);
    }
}
