//! The map frame holds the whole shadow of every discrete light down to the
//! lowest pitch a front end offers, and a built map is dark at the tip of a low sun's shadow.
use super::{
    TrayShadowQuality,
    build::{BuildSettings, TrayShadowInput, build_with_settings},
    geometry::{FADE_START, MIN_SHADOW_PITCH, StoneFrame, evaluated_light_dir, shadow_point},
    lights::shadow_light_dirs,
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::environment::{LightingPreset, tray_plane::solid_vertices},
    },
};
use glam::Vec3;
use std::sync::atomic::AtomicBool;

/// A box stone of half-width `half_width` and half-height `half_height`, centred on the origin.
fn box_planes(half_width: f32, half_height: f32) -> Vec<GpuFacetPlane> {
    [
        (Vec3::X, half_width),
        (Vec3::NEG_X, half_width),
        (Vec3::Y, half_height),
        (Vec3::NEG_Y, half_height),
        (Vec3::Z, half_width),
        (Vec3::NEG_Z, half_width),
    ]
    .into_iter()
    .map(|(n, extent)| GpuFacetPlane::new(n, -extent))
    .collect()
}

/// The frame of `planes` for the lights of `preset` at `(yaw, pitch)`, the stone's vertices and
/// the directions toward the lights.
fn frame_of(
    planes: &[GpuFacetPlane],
    preset: LightingPreset,
    yaw: f32,
    pitch: f32,
) -> (StoneFrame, Vec<Vec3>, Vec<Vec3>) {
    let geom = StoneGeometry::planes_only(planes);
    let dirs = shadow_light_dirs(preset, yaw, pitch);
    assert!(!dirs.is_empty(), "{preset:?} has discrete lights");
    (
        StoneFrame::for_lights(geom, &dirs).expect("valid stone"),
        solid_vertices(geom).expect("closed stone"),
        dirs,
    )
}

/// For every light pitch the front ends offer (0.15 to 1.55 rad), every
/// yaw and both discrete-light presets, the shadow every vertex casts under every light lies
/// in the unfaded part of the map (`FADE_START` of the half-extent), the stone's surroundings
/// (three radii, inside the fade) stay on the map, the resolution grows at most twice, and at
/// the lowest sun the map centre moves away from the light. Stones: the round brilliant and a
/// tall box (half-width 1, half-height 2), whose shadow is the longest of the two.
#[test]
fn the_map_holds_the_whole_shadow_at_every_light_pitch_the_ui_offers() {
    let stones = [
        StandardGemCuts::standard_round_brilliant(),
        box_planes(1.0, 2.0),
    ];
    for planes in &stones {
        let minimum = StoneFrame::new(StoneGeometry::planes_only(planes)).expect("valid stone");
        for preset in [LightingPreset::DaylightSun, LightingPreset::RingLights] {
            for pitch in [MIN_SHADOW_PITCH, 0.2, 0.4, 0.8, 1.55] {
                for yaw in [0.0, 1.0, 2.5, 4.0] {
                    let (frame, vertices, dirs) = frame_of(planes, preset, yaw, pitch);
                    let label = format!("{preset:?} yaw {yaw} pitch {pitch}");
                    for dir in dirs.iter().filter_map(|&d| evaluated_light_dir(d)) {
                        for &v in &vertices {
                            let p = shadow_point(v, dir, frame.plane_y);
                            let reach = (p[0] - frame.center[0])
                                .abs()
                                .max((p[1] - frame.center[1]).abs());
                            assert!(
                                reach <= FADE_START * frame.half_extent,
                                "{label}: shadow point {p:?} is {reach} from the map centre, \
                                 half-extent {}",
                                frame.half_extent
                            );
                        }
                    }
                    let surroundings = FADE_START * minimum.half_extent;
                    let on_map = |stone: f32, map: f32| {
                        stone - surroundings >= map - frame.half_extent
                            && stone + surroundings <= map + frame.half_extent
                    };
                    assert!(
                        on_map(minimum.center[0], frame.center[0])
                            && on_map(minimum.center[1], frame.center[1]),
                        "{label}: the stone's surroundings leave the map"
                    );
                    assert!(
                        (1.0..=2.0).contains(&frame.resolution_scale),
                        "{label}: resolution scale {}",
                        frame.resolution_scale
                    );
                }
            }
        }
        let (frame, _, dirs) = frame_of(planes, LightingPreset::DaylightSun, 0.0, MIN_SHADOW_PITCH);
        let toward_light = Vec3::new(dirs[0].x, 0.0, dirs[0].z).normalize();
        let moved = Vec3::new(
            frame.center[0] - minimum.center[0],
            0.0,
            frame.center[1] - minimum.center[1],
        );
        assert!(
            moved.dot(toward_light) < 0.0,
            "the map centre moves away from a low sun: {moved:?}"
        );
    }
}

/// The mean factor over the 3 x 3 texels around the world point `at` (x, z).
fn patch_mean(map: &super::TrayShadowMap, at: [f32; 2]) -> f32 {
    let center = map.center();
    let u = (at[0] - center[0]) / map.half_extent();
    let v = (at[1] - center[1]) / map.half_extent();
    assert!(
        u.abs() <= FADE_START && v.abs() <= FADE_START,
        "the probe ({u}, {v}) lies in the unfaded part of the map"
    );
    let step = 2.0 / map.resolution() as f32;
    let mut sum = 0.0;
    for j in -1..=1 {
        for i in -1..=1 {
            sum += map.factor_at(
                [(i as f32).mul_add(step, u), (j as f32).mul_add(step, v)],
                550.0,
            );
        }
    }
    sum / 9.0
}

/// A map built for a sun at the lowest pitch (0.15 rad, yaw 0) over a tall
/// box of diamond is dark 5 % of the shadow length inside its tip, where a map that stops at
/// eight radii has no shadow (it reads exactly one off the map). The stone's sun side, three
/// units from its centre, is not shadowed (the face reflection brightens it), and the tray three
/// units beside the stone, across the light, is the open tray.
#[test]
fn a_built_map_is_dark_at_the_tip_of_a_low_sun_shadow() {
    let planes = box_planes(1.0, 1.0);
    let material = GemMaterial::diamond();
    let (preset, yaw, pitch) = (LightingPreset::DaylightSun, 0.0, MIN_SHADOW_PITCH);
    let input = TrayShadowInput {
        geom: StoneGeometry::planes_only(&planes),
        material: &material,
        preset,
        yaw,
        pitch,
        max_bounces: 8,
    };
    let map = build_with_settings(
        &input,
        TrayShadowQuality::Preview,
        &AtomicBool::new(false),
        &mut |_| {},
        BuildSettings {
            resolution: 32,
            directions: 32,
            photons: 4_097,
            photon_chunk_size: 256,
            stream: 0,
            threads: 1,
        },
    )
    .expect("map");
    let (frame, vertices, dirs) = frame_of(&planes, preset, yaw, pitch);
    assert_eq!(map.half_extent().to_bits(), frame.half_extent.to_bits());
    let light = evaluated_light_dir(dirs[0]).expect("finite sun");
    let ground = Vec3::new(-light.x, 0.0, -light.z).normalize();
    let shadows: Vec<[f32; 2]> = vertices
        .iter()
        .map(|&v| shadow_point(v, light, frame.plane_y))
        .collect();
    let along = |p: &[f32; 2]| p[1].mul_add(ground.z, p[0] * ground.x);
    let farthest = shadows.iter().map(along).fold(f32::NEG_INFINITY, f32::max);
    let tips: Vec<&[f32; 2]> = shadows
        .iter()
        .filter(|p| along(p) >= farthest - 1.0e-3)
        .collect();
    let tip = [
        tips.iter().map(|p| p[0]).sum::<f32>() / tips.len() as f32,
        tips.iter().map(|p| p[1]).sum::<f32>() / tips.len() as f32,
    ];
    let stone = StoneFrame::new(StoneGeometry::planes_only(&planes))
        .expect("valid stone")
        .center;
    let back = |p: [f32; 2], toward: [f32; 2], share: f32| {
        [
            share.mul_add(toward[0] - p[0], p[0]),
            share.mul_add(toward[1] - p[1], p[1]),
        ]
    };
    let shadowed = patch_mean(&map, back(tip, stone, 0.05));
    assert!(
        shadowed < 0.8,
        "the shadow near its tip is dark: factor {shadowed}"
    );
    // The sun side lies in the light the sun-facing face reflects back down onto the tray: at a
    // pitch of 0.15 rad the face is hit 0.15 rad off its normal, where diamond reflects
    // R = ((2.42 - 1) / (2.42 + 1))^2 = 0.172, and the reflected beam keeps the sun's pitch, so
    // the tray there receives 1 + R of the open tray. It is never shadowed.
    let sun_side = [
        3.0f32.mul_add(-ground.x, stone[0]),
        3.0f32.mul_add(-ground.z, stone[1]),
    ];
    let lit = patch_mean(&map, sun_side);
    assert!(
        lit > 0.95,
        "the sun side of the stone is lit (no shadow): factor {lit}"
    );
    // Beside the stone, across the light, neither the shadow nor the face reflection lands: the
    // tray is the open tray.
    let beside = [
        3.0f32.mul_add(-ground.z, stone[0]),
        3.0f32.mul_add(ground.x, stone[1]),
    ];
    let open = patch_mean(&map, beside);
    assert!(
        (open - 1.0).abs() < 0.05,
        "the tray beside the stone is the open tray: factor {open}"
    );
}
