//! Tests for the cached live entry (`gpu` feature, adapter needed; the test skips with a note
//! without one, `PLEOCHROMA_REQUIRE_GPU=1` turns the skip into a failure).

use std::sync::atomic::{AtomicBool, Ordering};

use glam::Vec3;

use super::{CacheTier, GpuAccumulate, GpuPass, GpuPathCache, GpuSceneRef, tests::acquire_or_skip};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa, surface::SurfaceScene},
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::{FrameScene, SceneError, StoneExtras},
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame},
    },
};

const FRAME: (u32, u32) = (32, 24);
const TILE: u32 = 8;
const MAX_BOUNCES: u32 = 6;

/// What every buffer holds before a refused call, so a write shows.
const SENTINEL: Vec3 = Vec3::new(1.5, -2.5, 3.5);

/// The GPU's view of `scene`.
const fn gpu_scene_of<'a>(scene: &FrameScene<'a>) -> GpuSceneRef<'a> {
    GpuSceneRef {
        interior_extent: None,
        camera: scene.camera,
        width: scene.width,
        height: scene.height,
        planes: scene.planes,
        facet_finishes: scene.facet_finishes,
        material: scene.material,
        max_bounces: scene.max_bounces,
        environment: scene.environment,
        estimator: None,
    }
}

/// The options of the cache both tests shade from.
fn cache_options() -> CacheOptions {
    CacheOptions {
        settings: BuildSettings {
            tile: TILE,
            k_max: 8,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    }
}

/// Both cached entries add the same sums, and the one without half-buffer B checks the length
/// of its accumulator before the renderer lock.
#[test]
fn the_cached_entry_without_odd_sums_adds_the_same_sums() {
    let Some(backend) = acquire_or_skip("the_cached_entry_without_odd_sums_adds_the_same_sums")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::new_custom("cached length glass", 1.6, 0.0, 0.0, [0.0; 3]);
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let scene = FrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: MAX_BOUNCES,
        environment,
    };
    let gpu_scene = gpu_scene_of(&scene);
    let frame = PathCacheFrame::new(&scene, &soa, StoneExtras::plain(), cache_options())
        .expect("the stone may use the cache");
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let len = (FRAME.0 * FRAME.1) as usize;
    let never_cancel = AtomicBool::new(false);
    let attempts = || backend.lock_attempts.load(Ordering::Relaxed);
    let pass = || GpuPass {
        scene: &gpu_scene,
        tools: &[],
        surface: &SurfaceScene::IDEAL,
        sample_offset: 0,
        spp: 1,
    };

    let mut with_odd = vec![Vec3::ZERO; len];
    let mut half_b = vec![Vec3::ZERO; len];
    assert_eq!(
        backend.try_accumulate_cached_live_cancellable(
            pass(),
            &live,
            &cache,
            &mut with_odd,
            &mut half_b,
            &never_cancel,
        ),
        GpuAccumulate::Done
    );
    let mut sums_only = vec![Vec3::ZERO; len];
    assert_eq!(
        backend.try_accumulate_cached_cancellable(
            pass(),
            &live,
            &cache,
            &mut sums_only,
            &never_cancel,
        ),
        GpuAccumulate::Done
    );
    assert_eq!(sums_only, with_odd);

    for (what, accum_len) in [("short", len - 1), ("long", len + 1)] {
        let mut accum = vec![SENTINEL; accum_len];
        let before = attempts();
        assert_eq!(
            backend.try_accumulate_cached_cancellable(
                pass(),
                &live,
                &cache,
                &mut accum,
                &never_cancel,
            ),
            GpuAccumulate::Refused(SceneError::Buffer),
            "{what} is the typed buffer refusal"
        );
        assert_eq!(attempts(), before, "{what}: the renderer was asked for");
        assert!(
            accum.iter().all(|sum| *sum == SENTINEL),
            "{what}: a refused buffer was written"
        );
    }
    backend.release_path_cache(&cache);
}

/// The cached entry checks the buffer lengths before the renderer
/// lock. A short and a long accumulator and half-buffer B are each refused with the typed
/// `SceneError::Buffer` reason, without one lock attempt, with both buffers untouched and the
/// backend healthy; the pass with right lengths takes the lock and returns `Done`. A guard moved
/// behind the lock raises the attempt count.
#[test]
fn the_cached_entry_checks_the_length_before_the_lock() {
    let Some(backend) = acquire_or_skip("the_cached_entry_checks_the_length_before_the_lock")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::new_custom("cached length glass", 1.6, 0.0, 0.0, [0.0; 3]);
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let scene = FrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: MAX_BOUNCES,
        environment,
    };
    let gpu_scene = gpu_scene_of(&scene);
    let frame = PathCacheFrame::new(&scene, &soa, StoneExtras::plain(), cache_options())
        .expect("the stone may use the cache");
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let len = (FRAME.0 * FRAME.1) as usize;
    let never_cancel = AtomicBool::new(false);
    let mutex = backend
        .renderer
        .as_ref()
        .expect("acquire_or_skip returns a backend with a renderer");
    let attempts = || backend.lock_attempts.load(Ordering::Relaxed);

    let pass = |accum: &mut [Vec3], half_b: &mut [Vec3]| {
        backend.try_accumulate_cached_live_cancellable(
            GpuPass {
                scene: &gpu_scene,
                tools: &[],
                surface: &SurfaceScene::IDEAL,
                sample_offset: 0,
                spp: 1,
            },
            &live,
            &cache,
            accum,
            half_b,
            &never_cancel,
        )
    };
    for (what, accum_len, half_len) in [
        ("short accumulator", len - 1, len),
        ("long accumulator", len + 1, len),
        ("short half-buffer B", len, len - 1),
        ("long half-buffer B", len, len + 1),
    ] {
        let mut accum = vec![SENTINEL; accum_len];
        let mut half_b = vec![SENTINEL; half_len];
        let before = attempts();
        assert_eq!(
            pass(&mut accum, &mut half_b),
            GpuAccumulate::Refused(SceneError::Buffer),
            "{what} is the typed buffer refusal"
        );
        assert_eq!(attempts(), before, "{what}: the renderer was asked for");
        assert!(
            accum.iter().chain(&half_b).all(|sum| *sum == SENTINEL),
            "{what}: a refused buffer was written"
        );
        assert!(!mutex.is_poisoned(), "{what}: the renderer was poisoned");
        assert!(!backend.is_lost(), "{what}: the backend was marked lost");
    }
    let mut accum = vec![Vec3::ZERO; len];
    let mut half_b = vec![Vec3::ZERO; len];
    let before = attempts();
    assert_eq!(
        pass(&mut accum, &mut half_b),
        GpuAccumulate::Done,
        "the next correct call renders"
    );
    assert!(attempts() > before, "the control takes the renderer");
    backend.release_path_cache(&cache);
}
