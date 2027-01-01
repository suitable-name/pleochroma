//! The system-RAM tier holds no slab beyond its pass (`gpu` feature, adapter needed; the tests
//! skip with a note without one, `PLEOCHROMA_REQUIRE_GPU=1` turns the skip into a failure).
//!
//! The slabs are set up by hand: slab 0 shades while slab 1 is staged behind it, exactly what the
//! pass does, and then the pass is cancelled before slab 1 gets its turn. Both tests are
//! deterministic: no thread, no delay, the cancel flag is set by the test between two calls.

use std::sync::atomic::AtomicBool;

use glam::Vec3;

use super::{
    CacheTier, GpuAccumulate, GpuBackend, GpuPass, GpuPathCache, GpuSceneRef, HostSlab,
    tests::acquire_or_skip,
};
use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, LightingPreset, build_plane_soa, surface::SurfaceScene,
        },
    },
    renderer::{
        adaptive::LiveTiles,
        buffers::GpuSurfaceScene,
        frame_scene::{FrameScene, StoneExtras},
        gpu::{
            GpuFrameScene,
            frame::{
                CachedSlabJob, CachedSlabProgress, ChunkCursor, ChunkTurnOutcome, LiveSums,
                SlabGeometry, TurnRequest, classify_material,
            },
        },
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame},
    },
    simd::PlanesSoA32,
};

const FRAME: (u32, u32) = (32, 24);
const TILE: u32 = 8;
const MAX_BOUNCES: u32 = 6;

/// The standard round brilliant under a studio.
struct Stone {
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    material: GemMaterial,
    soa: PlanesSoA32,
    environment: EnvironmentSource<'static>,
}

impl Stone {
    fn new() -> Self {
        let planes = StandardGemCuts::standard_round_brilliant();
        let soa = build_plane_soa(&planes);
        Self {
            camera: Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera"),
            planes,
            material: GemMaterial::new_custom("slab release glass", 1.6, 0.0, 0.0, [0.0; 3]),
            soa,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        }
    }

    fn scene(&self) -> FrameScene<'_> {
        FrameScene {
            camera: &self.camera,
            width: FRAME.0,
            height: FRAME.1,
            planes: &self.planes,
            facet_finishes: &[],
            material: &self.material,
            max_bounces: MAX_BOUNCES,
            environment: self.environment,
        }
    }

    fn gpu_scene(&self) -> GpuSceneRef<'_> {
        GpuSceneRef {
            camera: &self.camera,
            width: FRAME.0,
            height: FRAME.1,
            planes: &self.planes,
            facet_finishes: &[],
            material: &self.material,
            max_bounces: MAX_BOUNCES,
            environment: self.environment,
            estimator: None,
            interior_extent: None,
        }
    }
}

fn cache_frame<'s, 'a>(scene: &'s FrameScene<'a>, soa: &'s PlanesSoA32) -> PathCacheFrame<'s, 'a> {
    let options = CacheOptions {
        settings: BuildSettings {
            tile: TILE,
            k_max: 8,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    PathCacheFrame::new(scene, soa, StoneExtras::plain(), options)
        .expect("the stone may use the cache")
}

/// The first two slabs of the plan that have cached live pixels (a slab is one tile).
fn two_slabs<'f>(cache: &GpuPathCache<'f, '_, '_>, live: &LiveTiles) -> Vec<HostSlab<'f>> {
    let mut found = Vec::new();
    let mut index = 0;
    while found.len() < 2 {
        let Some(host) = cache.prepare_slab(index, live) else {
            break;
        };
        index += 1;
        if !host.pixels.is_empty() {
            found.push(host);
        }
    }
    found
}

/// One whole turn of `slab` (every chunk of it) with `next` to stage, on the backend's renderer.
fn one_turn(
    backend: &GpuBackend,
    stone: &Stone,
    cache: &GpuPathCache<'_, '_, '_>,
    (slab, next): (&HostSlab<'_>, Option<&HostSlab<'_>>),
    cancel: &AtomicBool,
) -> ChunkTurnOutcome {
    let gpu_scene = GpuFrameScene {
        camera: &stone.camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &stone.planes,
        facet_finishes: &[],
        material: &stone.material,
        max_bounces: MAX_BOUNCES,
        environment: stone.environment,
    };
    let surface = GpuSurfaceScene::from_scene(&SurfaceScene::IDEAL);
    let request = TurnRequest {
        scene: &gpu_scene,
        tools: &[],
        pipeline_class: classify_material(&stone.material),
        sample_offset: 0,
        spp: 1,
        cancel: Some(cancel),
        max_chunks: usize::MAX,
        surface: Some(&surface),
        estimator: None,
        interior_extent: None,
    };
    let job = CachedSlabJob {
        cache_id: cache.id(),
        resident: cache.tier().keeps_slabs_resident(),
        slab,
        next,
        geometry: SlabGeometry {
            tile: TILE,
            tiles_x: FRAME.0.div_ceil(TILE),
            width: FRAME.0,
        },
        fire: slab.has_residual,
        stage_delay: cache.stage_delay(),
        cpu_completion: cache.cpu_completion(),
    };
    let mut sum = vec![Vec3::ZERO; slab.pixels.len()];
    let mut half_b = vec![Vec3::ZERO; slab.pixels.len()];
    let mut progress = CachedSlabProgress::default();
    let mut cursor = ChunkCursor::default();
    let mutex = backend.renderer.as_ref().expect("a GPU backend");
    let mut renderer = backend.lock_renderer(mutex).expect("the renderer lock");
    renderer
        .accumulate_cached_slab_turn(
            &request,
            &job,
            &mut progress,
            &mut LiveSums {
                sum: &mut sum,
                half_b: &mut half_b,
            },
            &mut cursor,
        )
        .expect("the turn runs")
}

/// Slabs of any cache currently on the GPU.
fn slabs_on_gpu(backend: &GpuBackend) -> usize {
    let mutex = backend.renderer.as_ref().expect("a GPU backend");
    let renderer = mutex.lock().expect("the renderer lock");
    renderer.cached_slab_count()
}

/// A turn of slab 0 stages slab 1 and drops itself; the pass is then cancelled before slab
/// 1 gets its turn, and the cancelled turn drops slab 1 too (it would otherwise stay
/// resident until a pass of another cache).
#[test]
fn a_cancelled_turn_on_the_system_ram_tier_leaves_no_slab_on_the_gpu() {
    let name = "a_cancelled_turn_on_the_system_ram_tier_leaves_no_slab_on_the_gpu";
    let Some(backend) = acquire_or_skip(name) else {
        return;
    };
    let stone = Stone::new();
    let scene = stone.scene();
    let frame = cache_frame(&scene, &stone.soa);
    let cache = GpuPathCache::new(&frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let slabs = two_slabs(&cache, &live);
    assert_eq!(slabs.len(), 2, "the brilliant has two cached tiles");

    let running = AtomicBool::new(false);
    let outcome = one_turn(
        &backend,
        &stone,
        &cache,
        (&slabs[0], Some(&slabs[1])),
        &running,
    );
    assert_eq!(outcome, ChunkTurnOutcome::Done);
    assert_eq!(
        slabs_on_gpu(&backend),
        1,
        "slab 1 is staged, slab 0 dropped"
    );

    let cancelled = AtomicBool::new(true);
    let outcome = one_turn(&backend, &stone, &cache, (&slabs[1], None), &cancelled);
    assert_eq!(outcome, ChunkTurnOutcome::Cancelled);
    assert_eq!(
        slabs_on_gpu(&backend),
        0,
        "the cancelled turn keeps no slab"
    );
}

/// A pass that ends before it reaches a staged slab (here cancelled before its first slab)
/// leaves the system-RAM tier empty: the backend drops the cache's slabs at the end of the pass.
#[test]
fn a_cancelled_pass_on_the_system_ram_tier_leaves_no_staged_slab_on_the_gpu() {
    let name = "a_cancelled_pass_on_the_system_ram_tier_leaves_no_staged_slab_on_the_gpu";
    let Some(backend) = acquire_or_skip(name) else {
        return;
    };
    let stone = Stone::new();
    let scene = stone.scene();
    let frame = cache_frame(&scene, &stone.soa);
    let cache = GpuPathCache::new(&frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let slabs = two_slabs(&cache, &live);
    assert_eq!(slabs.len(), 2, "the brilliant has two cached tiles");
    let running = AtomicBool::new(false);
    one_turn(
        &backend,
        &stone,
        &cache,
        (&slabs[0], Some(&slabs[1])),
        &running,
    );
    assert_eq!(slabs_on_gpu(&backend), 1, "slab 1 waits staged");

    let len = (FRAME.0 * FRAME.1) as usize;
    let mut accum = vec![Vec3::ZERO; len];
    let mut half_b = vec![Vec3::ZERO; len];
    let cancelled = AtomicBool::new(true);
    let outcome = backend.try_accumulate_cached_live_cancellable(
        GpuPass {
            scene: &stone.gpu_scene(),
            tools: &[],
            surface: &SurfaceScene::IDEAL,
            sample_offset: 0,
            spp: 1,
        },
        &live,
        &cache,
        &mut accum,
        &mut half_b,
        &cancelled,
    );
    assert_eq!(outcome, GpuAccumulate::Cancelled);
    assert_eq!(slabs_on_gpu(&backend), 0, "the pass left no slab behind");
}
