//! Cache currency of the CPU entries and of the re-shade:
//! a cache is used only for the scene it was built for, whatever the entry, and a re-shade
//! checks the caller's real stone extras on every call.

use std::sync::atomic::AtomicBool;

use glam::Vec3;

use super::{
    CacheOptions, PathCacheFrame, PathCacheOff, ReshadeError, reshade,
    tests_support::{MAX_BOUNCES, Rig, SIZE, glass},
};
use crate::{
    geometry::tool::ToolPrimitive,
    optics::{
        absorption::AbsorptionBand,
        dispersion::DispersionModel,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        raytracer::{
            BACKDROP_GREY, Camera, EnvironmentSource, LightingPreset, build_plane_soa,
            environment::{TRAY_SHADOW_BANDS, TrayMirror, TrayShadowKey, TrayShadowMap},
        },
    },
    renderer::{
        adaptive::{AdaptiveSettings, LiveTiles},
        cpu_frame::{
            render_adaptive_surface, render_adaptive_surface_cached, trace_live_tiles_surface,
            trace_live_tiles_surface_cached, trace_pixels_interleaved_surface,
            trace_pixels_interleaved_surface_cached,
        },
        env_map::{EnvRotation, EnvironmentMap},
        frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
    },
    simd::PlanesSoA32,
};

/// The interleaved, adaptive (sum and half buffer) and live-tile results of one frame, as bits.
type Entries = Vec<Vec<[u32; 3]>>;

const SAMPLES: SampleRange = SampleRange {
    offset: 0,
    count: 2,
};

fn bits(values: &[Vec3]) -> Vec<[u32; 3]> {
    values
        .iter()
        .map(|v| v.to_array().map(f32::to_bits))
        .collect()
}

fn settings() -> AdaptiveSettings {
    AdaptiveSettings {
        min_spp: 4,
        max_spp: 4,
        pass_spp: 2,
        ..AdaptiveSettings::provisional(4)
    }
}

fn light_tent(exposure: f32) -> EnvironmentSource<'static> {
    LightingPreset::LightTent
        .studio(exposure, 0.4, 0.35)
        .with_backdrop(BACKDROP_GREY)
}

fn scene_under<'a>(rig: &'a Rig, environment: EnvironmentSource<'a>) -> FrameScene<'a> {
    FrameScene {
        environment,
        ..rig.scene(SIZE, MAX_BOUNCES)
    }
}

fn cache_of<'s, 'a>(scene: &'s FrameScene<'a>, rig: &'s Rig) -> PathCacheFrame<'s, 'a> {
    PathCacheFrame::new(
        scene,
        &rig.soa,
        StoneExtras::plain(),
        CacheOptions::default(),
    )
    .expect("a plain glass stone may use the cache")
}

/// The three uncached CPU entries: the reference of a scene the cache must not touch.
fn uncached(scene: &FrameScene<'_>, soa: &PlanesSoA32) -> Entries {
    let extras = StoneExtras::plain();
    let interleaved = trace_pixels_interleaved_surface(scene, extras, soa, 0, 1, 0, SAMPLES.count)
        .expect("a valid frame");
    let adaptive = render_adaptive_surface(scene, extras, soa, &settings(), 0, 1.0)
        .expect("an adaptive render");
    let n = (SIZE * SIZE) as usize;
    let (mut sum, mut half) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
    let live = LiveTiles::all(SIZE, SIZE, 8);
    trace_live_tiles_surface(scene, extras, soa, &live, SAMPLES, &mut sum, &mut half)
        .expect("a valid frame");
    vec![
        bits(&interleaved),
        bits(&adaptive.sum),
        bits(&adaptive.half_b),
        bits(&sum),
        bits(&half),
    ]
}

/// The same three entries with `cache`.
fn cached(scene: &FrameScene<'_>, soa: &PlanesSoA32, cache: &PathCacheFrame<'_, '_>) -> Entries {
    let extras = StoneExtras::plain();
    let partition = PixelPartition {
        first_pixel: 0,
        stride: 1,
    };
    let interleaved = trace_pixels_interleaved_surface_cached(
        scene,
        extras,
        soa,
        partition,
        SAMPLES,
        Some(cache),
    )
    .expect("a valid frame");
    let adaptive =
        render_adaptive_surface_cached(scene, extras, soa, &settings(), 0, 1.0, Some(cache))
            .expect("an adaptive render");
    let n = (SIZE * SIZE) as usize;
    let (mut sum, mut half) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
    let live = LiveTiles::all(SIZE, SIZE, 8);
    trace_live_tiles_surface_cached(
        scene,
        extras,
        soa,
        &live,
        SAMPLES,
        (&mut sum, &mut half),
        Some(cache),
    )
    .expect("a valid frame");
    vec![
        bits(&interleaved),
        bits(&adaptive.sum),
        bits(&adaptive.half_b),
        bits(&sum),
        bits(&half),
    ]
}

/// A cache built for scene A is not used by any cached CPU entry for an equal-size scene B
/// whose camera, material or planes (with a matching arena) differ: each entry equals the
/// cache-free trace, bit for bit, and builds no tile.
#[test]
fn a_cache_is_not_used_for_another_camera_material_or_geometry_by_any_cached_entry() {
    let rig = Rig::brilliant(glass());
    let a = rig.scene(SIZE, MAX_BOUNCES);
    let cache = cache_of(&a, &rig);
    let _ = cached(&a, &rig.soa, &cache);
    let built = cache.built_tiles();
    assert!(built > 0, "the warm-up built the tiles");

    let camera = Camera::new(0.9, 0.28, 5.0, 18.0).expect("valid camera");
    let mut planes = rig.planes.clone();
    planes[0].d -= 0.1;
    let moved_soa = build_plane_soa(&planes);
    let mut material = rig.material.clone();
    material.dispersion = DispersionModel::Cauchy {
        a: 2.2,
        b: 0.003,
        c: 0.0,
    };
    let cases = [
        (
            "camera",
            FrameScene {
                camera: &camera,
                ..a
            },
            &rig.soa,
        ),
        (
            "material",
            FrameScene {
                material: &material,
                ..a
            },
            &rig.soa,
        ),
        (
            "geometry",
            FrameScene {
                planes: &planes,
                ..a
            },
            &moved_soa,
        ),
    ];
    for (name, scene, soa) in cases {
        assert_eq!(
            cached(&scene, soa, &cache),
            uncached(&scene, soa),
            "{name}: not the cache-free trace"
        );
        assert_eq!(
            cache.built_tiles(),
            built,
            "{name}: a tile was built for a foreign scene"
        );
    }
}

/// A lighting-only change (exposure, HDR rotation) reuses the cache in every cached entry:
/// the result equals a cold cache built under the new lighting, differs from the old lighting's,
/// and builds no tile.
#[test]
fn a_relit_scene_reuses_the_cache_and_equals_a_cold_cache_in_every_cached_entry() {
    let (width, height) = (12_usize, 6_usize);
    let pixels = (0..height)
        .flat_map(|y| {
            (0..width).map(move |x| {
                let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
                [
                    1.7f32.mul_add(u, 0.15),
                    0.9f32.mul_add(v, 0.2),
                    u.mul_add(v, 0.05) * 2.5,
                ]
            })
        })
        .collect();
    let map = EnvironmentMap::from_rgb(width, height, pixels).expect("a consistent map");
    let rig = Rig::brilliant(glass());
    let pairs = [
        ("exposure", light_tent(1.0), light_tent(2.0)),
        (
            "hdr rotation",
            EnvironmentSource::hdr_at(&map, 1.0),
            EnvironmentSource::hdr_at(&map, 1.0).with_hdr_rotation(EnvRotation::from_yaw(0.9)),
        ),
    ];
    for (name, before, after) in pairs {
        let a = scene_under(&rig, before);
        let b = scene_under(&rig, after);
        let cache = cache_of(&a, &rig);
        let old = cached(&a, &rig.soa, &cache);
        let built = cache.built_tiles();
        let relit = cached(&b, &rig.soa, &cache);
        assert_eq!(
            cache.built_tiles(),
            built,
            "{name}: relighting builds nothing"
        );
        assert_ne!(relit, old, "{name}: the new lighting must show");
        let cold = cache_of(&b, &rig);
        assert_eq!(
            relit,
            cached(&b, &rig.soa, &cold),
            "{name}: not a cold cache's result"
        );
    }
}

fn shadow_map() -> TrayShadowMap {
    TrayShadowMap::from_parts(
        -1.0,
        [0.0; 2],
        3.0,
        1,
        vec![1.0; TRAY_SHADOW_BANDS],
        vec![[1.0; 3]],
        TrayShadowKey(1),
    )
}

/// A warm cache neither re-shades nor serves a scene with a stone shadow, a tray mirror, a
/// tool or fluorescence: `reshade` returns `Ineligible(rule)` with no tile built, the cached CPU
/// entry equals the cache-free trace, while exposure still reuses the cache.
#[test]
fn a_warm_cache_refuses_a_shadow_a_mirror_tools_and_fluorescence_on_every_call() {
    let rig = Rig::brilliant(glass());
    let a = rig.scene(SIZE, MAX_BOUNCES);
    let cache = cache_of(&a, &rig);
    let never = AtomicBool::new(false);
    let plain = StoneExtras::plain();
    reshade(&cache, &a, plain, 1, &never).expect("the warm-up re-shade");
    let built = (cache.built_tiles(), cache.built_bytes());
    assert!(built.0 > 0);

    let map = shadow_map();
    let mirror = TrayMirror::new(-1.0, 0.04).expect("a valid mirror");
    let shadowed = FrameScene {
        environment: a.environment.with_tray_shadow(Some(&map)),
        ..a
    };
    let reflecting = FrameScene {
        environment: a.environment.with_tray_mirror(Some(mirror)),
        ..a
    };
    for (scene, rule) in [
        (shadowed, PathCacheOff::StoneShadow),
        (reflecting, PathCacheOff::TrayReflection),
    ] {
        assert_eq!(
            reshade(&cache, &scene, plain, 1, &never),
            Err(ReshadeError::Ineligible(rule))
        );
        assert_eq!(
            bits(
                &trace_pixels_interleaved_surface_cached(
                    &scene,
                    plain,
                    &rig.soa,
                    PixelPartition {
                        first_pixel: 0,
                        stride: 1
                    },
                    SAMPLES,
                    Some(&cache),
                )
                .expect("a valid frame")
            ),
            bits(
                &trace_pixels_interleaved_surface(&scene, plain, &rig.soa, 0, 1, 0, SAMPLES.count)
                    .expect("a valid frame")
            ),
            "{rule:?}: the cached entry must be the cache-free trace"
        );
    }

    let tools = [ToolPrimitive::ball(Vec3::new(0.0, 0.3, 0.0), 0.25)];
    assert_eq!(
        reshade(
            &cache,
            &a,
            StoneExtras {
                tools: &tools,
                ..plain
            },
            1,
            &never
        ),
        Err(ReshadeError::Ineligible(PathCacheOff::ConcaveTiers))
    );
    let glowing = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(400.0, 20.0, 1.0)],
        emission: vec![EmissionBand::new(560.0, 20.0, 1.0)],
        quantum_yield: 0.5,
    }]);
    assert_eq!(
        reshade(
            &cache,
            &a,
            StoneExtras {
                fluorescence: &glowing,
                ..plain
            },
            1,
            &never
        ),
        Err(ReshadeError::Ineligible(PathCacheOff::Fluorescence))
    );
    assert_eq!(
        (cache.built_tiles(), cache.built_bytes()),
        built,
        "a refusal builds nothing"
    );

    let brighter = scene_under(&rig, light_tent(2.0));
    assert!(reshade(&cache, &brighter, plain, 1, &never).is_ok());
    assert_eq!(
        (cache.built_tiles(), cache.built_bytes()),
        built,
        "exposure still reuses"
    );
}
