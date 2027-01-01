//! Every blocking chunk wait of the frame renderer gives a chunk that outruns the first
//! bound a second, longer wait, and the frame is the same as without the fault.
//!
//! The fault is `SlowChunk::fail_first`: the first wait is reported as timed out without running,
//! so each caller is tested without a slow GPU. Each test renders the same work on a normal
//! renderer and on one with the fault, and compares the sums bit for bit. A test needs an
//! adapter: it skips with a note without one, or fails under `PLEOCHROMA_REQUIRE_GPU=1`.

use std::sync::atomic::{AtomicBool, Ordering};

use glam::Vec3;

use super::{
    CachedSlabJob, CachedSlabProgress, ChunkCursor, ChunkTurnOutcome, GpuFrameRenderer,
    GpuFrameScene, GpuPipelineKind, LiveSums, SlabGeometry, TurnRequest, classify_material,
    live_hardware_tests::{FRAME, live_tiles, run_pass},
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa, surface::SurfaceScene},
    },
    renderer::{
        adaptive::LiveTiles,
        buffers::GpuSurfaceScene,
        frame_scene::{FrameScene, StoneExtras},
        gpu::{merge_tests::renderer_or_skip, test_support::able_or_skip},
        gpu_backend::{CacheTier, GpuPathCache},
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame},
    },
};

/// The run owner of the resident frames of these tests.
const OWNER: u64 = 7;

fn same_bits(a: &[Vec3], b: &[Vec3]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.to_array().map(f32::to_bits) == y.to_array().map(f32::to_bits))
}

/// Runs `run` with a turn request over the live frame of the live-pass tests.
fn with_request<R>(spp: u32, run: impl FnOnce(&TurnRequest<'_>) -> R) -> R {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let request = TurnRequest {
        interior_extent: None,
        scene: &scene,
        tools: &[],
        pipeline_class: classify_material(&material),
        sample_offset: 0,
        spp,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: None,
    };
    run(&request)
}

/// Runs the live tiles into the resident frame of [`OWNER`] to completion.
fn run_resident(renderer: &mut GpuFrameRenderer) {
    renderer
        .begin_resident(OWNER, FRAME.0, FRAME.1)
        .expect("the resident frame fits");
    let pass = renderer
        .begin_live_pass(&live_tiles())
        .expect("the live pass begins");
    with_request(2, |request| {
        let mut cursor = ChunkCursor::default();
        loop {
            match renderer
                .accumulate_live_resident_turn(OWNER, request, &pass, &mut cursor)
                .expect("the resident turn runs")
            {
                ChunkTurnOutcome::Done => break,
                ChunkTurnOutcome::MoreWork => {}
                ChunkTurnOutcome::Cancelled => panic!("nothing cancels this pass"),
            }
        }
    });
}

fn arm(renderer: &GpuFrameRenderer) {
    renderer.slow_chunk.fail_first.store(1, Ordering::Relaxed);
}

fn retries(renderer: &GpuFrameRenderer) -> u32 {
    renderer.slow_chunk.retries.load(Ordering::Relaxed)
}

/// The megakernel chunk drain.
#[test]
fn a_slow_megakernel_chunk_is_retried_and_the_frame_is_the_same() {
    let name = "a_slow_megakernel_chunk_is_retried_and_the_frame_is_the_same";
    let Some(mut normal) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut slow) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut want = vec![Vec3::ZERO; 256];
    normal
        .accumulate(&scene, 0, 2, &mut want)
        .expect("the frame renders");
    arm(&slow);
    let mut got = vec![Vec3::ZERO; 256];
    slow.accumulate(&scene, 0, 2, &mut got)
        .expect("the slow chunk is waited for again, not lost");
    assert!(same_bits(&got, &want), "the retried frame differs");
    assert_eq!(retries(&slow), 1);
    assert_eq!(slow.chunks_dispatched(), 1, "the frame must be one chunk");
    assert!(
        slow.ns_per_tuple_ema.is_none() && slow.measured_chunk_tuples.is_none(),
        "the estimate that sized the slow chunk must be forgotten"
    );
    assert!(!slow.slow_chunk.outran(), "the booking takes the mark");
}

/// The chunk read-back of a live pass with host sums.
#[test]
fn a_slow_live_chunk_is_retried_and_the_frame_is_the_same() {
    let name = "a_slow_live_chunk_is_retried_and_the_frame_is_the_same";
    let Some(mut normal) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut slow) = renderer_or_skip(name) else {
        return;
    };
    let want = run_pass(&mut normal, usize::MAX, (0, 2)).expect("the live pass renders");
    arm(&slow);
    let got = run_pass(&mut slow, usize::MAX, (0, 2)).expect("the slow chunk is not lost");
    assert!(same_bits(&got.0, &want.0) && same_bits(&got.1, &want.1));
    assert_eq!(retries(&slow), 1);
    assert!(
        slow.ns_per_tuple_ema.is_none(),
        "the estimate that sized the slow chunk must be forgotten"
    );
    assert!(!slow.slow_chunk.outran(), "the booking takes the mark");
}

/// The submission wait of a chunk of a resident run.
#[test]
fn a_slow_resident_chunk_is_retried_and_the_frame_is_the_same() {
    let name = "a_slow_resident_chunk_is_retried_and_the_frame_is_the_same";
    let Some(mut normal) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut slow) = renderer_or_skip(name) else {
        return;
    };
    run_resident(&mut normal);
    let want = normal.read_resident(OWNER).expect("the frame reads back");
    arm(&slow);
    run_resident(&mut slow);
    let got = slow.read_resident(OWNER).expect("the frame reads back");
    assert!(same_bits(&got.0, &want.0) && same_bits(&got.1, &want.1));
    assert_eq!(retries(&slow), 1);
    assert!(slow.ns_per_tuple_ema.is_none());
    assert!(!slow.slow_chunk.outran(), "the booking takes the mark");
}

/// The read-back of a whole resident frame.
#[test]
fn a_slow_resident_read_back_is_retried_and_the_images_are_the_same() {
    let name = "a_slow_resident_read_back_is_retried_and_the_images_are_the_same";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    run_resident(&mut renderer);
    let whole = renderer.read_resident(OWNER).expect("the frame reads back");
    assert_eq!(retries(&renderer), 0);
    arm(&renderer);
    let again = renderer
        .read_resident(OWNER)
        .expect("the slow read is not lost");
    assert_eq!(retries(&renderer), 1);
    assert!(same_bits(&again.0, &whole.0) && same_bits(&again.1, &whole.1));
}

/// The waits of a round of the legacy wavefront.
#[test]
fn a_slow_legacy_wavefront_round_is_retried_and_the_frame_is_the_same() {
    let name = "a_slow_legacy_wavefront_round_is_retried_and_the_frame_is_the_same";
    let Some(mut normal) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut slow) = renderer_or_skip(name) else {
        return;
    };
    normal.set_pipeline_kind(GpuPipelineKind::Wavefront);
    slow.set_pipeline_kind(GpuPipelineKind::Wavefront);
    if !able_or_skip(
        name,
        normal.pipeline_kind() == GpuPipelineKind::Wavefront
            && slow.pipeline_kind() == GpuPipelineKind::Wavefront,
        "stays on the megakernel",
    ) {
        return;
    }
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut want = vec![Vec3::ZERO; 256];
    normal
        .accumulate(&scene, 0, 2, &mut want)
        .expect("the wavefront frame renders");
    arm(&slow);
    let mut got = vec![Vec3::ZERO; 256];
    slow.accumulate(&scene, 0, 2, &mut got)
        .expect("the slow round is waited for again, not lost");
    assert!(same_bits(&got, &want), "the retried frame differs");
    assert_eq!(retries(&slow), 1);
}

/// The cube-free stone of the cached pass test: the standard round brilliant under a studio.
const CACHED_FRAME: (u32, u32) = (32, 24);
const CACHED_TILE: u32 = 8;

/// One whole turn of the first cached slab of the brilliant on `renderer`, summed.
fn cached_turn(renderer: &mut GpuFrameRenderer) -> (Vec<Vec3>, Vec<Vec3>) {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::new_custom("slow chunk glass", 1.6, 0.0, 0.0, [0.0; 3]);
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let scene = FrameScene {
        camera: &camera,
        width: CACHED_FRAME.0,
        height: CACHED_FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment,
    };
    let options = CacheOptions {
        settings: BuildSettings {
            tile: CACHED_TILE,
            k_max: 8,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(&scene, &soa, StoneExtras::plain(), options)
        .expect("the stone may use the cache");
    let cache = GpuPathCache::new(&frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let live = LiveTiles::all(CACHED_FRAME.0, CACHED_FRAME.1, CACHED_TILE);
    let slab = (0..)
        .map_while(|index| cache.prepare_slab(index, &live))
        .find(|host| !host.pixels.is_empty())
        .expect("the brilliant has a cached tile");
    let gpu_scene = GpuFrameScene {
        camera: &camera,
        width: CACHED_FRAME.0,
        height: CACHED_FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment,
    };
    let surface = GpuSurfaceScene::from_scene(&SurfaceScene::IDEAL);
    let running = AtomicBool::new(false);
    let request = TurnRequest {
        scene: &gpu_scene,
        tools: &[],
        pipeline_class: classify_material(&material),
        sample_offset: 0,
        spp: 1,
        cancel: Some(&running),
        max_chunks: usize::MAX,
        surface: Some(&surface),
        estimator: None,
        interior_extent: None,
    };
    let job = CachedSlabJob {
        cache_id: cache.id(),
        resident: cache.tier().keeps_slabs_resident(),
        slab: &slab,
        next: None,
        geometry: SlabGeometry {
            tile: CACHED_TILE,
            tiles_x: CACHED_FRAME.0.div_ceil(CACHED_TILE),
            width: CACHED_FRAME.0,
        },
        fire: slab.has_residual,
        stage_delay: cache.stage_delay(),
        cpu_completion: cache.cpu_completion(),
    };
    let mut sum = vec![Vec3::ZERO; slab.pixels.len()];
    let mut half_b = vec![Vec3::ZERO; slab.pixels.len()];
    let outcome = renderer
        .accumulate_cached_slab_turn(
            &request,
            &job,
            &mut CachedSlabProgress::default(),
            &mut LiveSums {
                sum: &mut sum,
                half_b: &mut half_b,
            },
            &mut ChunkCursor::default(),
        )
        .expect("the turn runs");
    assert_eq!(outcome, ChunkTurnOutcome::Done);
    (sum, half_b)
}

/// The reads of the path cache's cached pass.
#[test]
fn a_slow_cached_pass_chunk_is_retried_and_the_frame_is_the_same() {
    let name = "a_slow_cached_pass_chunk_is_retried_and_the_frame_is_the_same";
    let Some(mut normal) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut slow) = renderer_or_skip(name) else {
        return;
    };
    let want = cached_turn(&mut normal);
    arm(&slow);
    let got = cached_turn(&mut slow);
    assert!(same_bits(&got.0, &want.0) && same_bits(&got.1, &want.1));
    assert_eq!(retries(&slow), 1);
    assert!(!slow.slow_chunk.outran(), "the booking takes the mark");
}
