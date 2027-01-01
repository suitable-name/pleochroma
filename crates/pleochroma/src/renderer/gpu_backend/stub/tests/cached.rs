//! The stand-in's answer to a cached pass.

use std::sync::atomic::AtomicBool;

use glam::Vec3;

use super::{
    DECLINE_NO_GPU_BUILD, GpuAccumulate, GpuBackend, GpuPass, GpuSceneRef, LiveTiles, SurfaceScene,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa},
    },
    renderer::{
        frame_scene::{FrameScene, StoneExtras},
        gpu_backend::{CacheTier, GpuPathCache},
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame},
    },
};

/// The stand-in declines a cached pass that asks for the sums only and leaves them untouched.
#[test]
fn the_stub_declines_a_cached_pass_without_odd_sums_and_touches_nothing() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::diamond();
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let scene = GpuSceneRef {
        interior_extent: None,
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment,
        estimator: None,
    };
    let frame_scene = FrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment,
    };
    let options = CacheOptions {
        settings: BuildSettings {
            tile: 8,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(&frame_scene, &soa, StoneExtras::plain(), options)
        .expect("the stone may use the cache");
    let cache = GpuPathCache::new(&frame, CacheTier::SystemRam);
    let live = LiveTiles::all(16, 16, 8);
    let sentinel = Vec3::new(1.5, -2.5, 3.5);
    let mut accum = vec![sentinel; 256];
    let never_cancel = AtomicBool::new(false);
    let outcome = GpuBackend::acquire().try_accumulate_cached_cancellable(
        GpuPass {
            scene: &scene,
            tools: &[],
            surface: &SurfaceScene::IDEAL,
            sample_offset: 0,
            spp: 4,
        },
        &live,
        &cache,
        &mut accum,
        &never_cancel,
    );
    assert_eq!(outcome, GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD));
    assert!(accum.iter().all(|p| *p == sentinel));
}
