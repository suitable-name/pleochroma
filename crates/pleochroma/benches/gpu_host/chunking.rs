//! The chunk-sizing cases of `gpu_host`: one frame per iteration on each engine,
//! warm and cold, with small chunks, and the adaptive live pass.

use std::sync::atomic::AtomicBool;

use divan::{Bencher, black_box};
use pleochroma::{
    geometry::StandardGemCuts,
    optics::raytracer::{
        Camera, Estimator, FrameSolveReport, LightingPreset, surface::SurfaceScene,
    },
    renderer::{
        adaptive::LiveTiles,
        gpu_backend::{GpuBackend, GpuSceneRef},
    },
};

use super::{
    Engine, FrameCase, HIGH_BOUNCES, SMALL_CHUNK_BUDGET_BYTES, diamond,
    measurement::{Workload, bench_gpu, completed_gpu_pass, measure_setup},
    run_frames,
};

/// One frame per iteration on the plain megakernel, chunk timing warm.
///
/// Chunk sizing. After the first frame the renderer sizes each chunk from the
/// measured time per tuple, which counts from the later of the chunk's submission and the
/// previous chunk's read-back to its own read-back, so the previous chunk's run is not part of
/// the estimate. The chunk sizes follow that estimate and with them this frame time; the image
/// does not change.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn megakernel_frame(bencher: Bencher) {
    run_frames(
        bencher,
        "megakernel_frame",
        &FrameCase::new(diamond(), Engine::Megakernel).chunked(),
    );
}

/// One frame per iteration on the staged megakernel, chunk timing warm.
///
/// As `megakernel_frame`, through the staged engine (stage ends 5 and 12).
#[divan::bench(sample_size = 1, sample_count = 10)]
fn staged_frame(bencher: Bencher) {
    run_frames(
        bencher,
        "staged_frame",
        &FrameCase::new(diamond(), Engine::Staged).chunked(),
    );
}

/// One frame per iteration on the sorted wavefront, chunk timing warm.
///
/// As `megakernel_frame`, through the sorted engine with a 256 MiB pool.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn sorted_frame(bencher: Bencher) {
    run_frames(
        bencher,
        "sorted_frame",
        &FrameCase::new(diamond(), Engine::Sorted).chunked(),
    );
}

/// The megakernel frame with the chunk timing forgotten before every frame.
///
/// The ramp. Every frame starts at 32,768 tuples and doubles about every two
/// chunks, the ramp of a frame that has no remembered estimate. `megakernel_frame` is the
/// control: its renderer keeps the estimate of the scene.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn megakernel_frame_cold_ramp(bencher: Bencher) {
    run_frames(
        bencher,
        "megakernel_frame_cold_ramp",
        &FrameCase {
            cold_ramp: true,
            ..FrameCase::new(diamond(), Engine::Megakernel).chunked()
        },
    );
}

/// The staged frame with the chunk timing forgotten before every frame.
///
/// The ramp. See `megakernel_frame_cold_ramp`.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn staged_frame_cold_ramp(bencher: Bencher) {
    run_frames(
        bencher,
        "staged_frame_cold_ramp",
        &FrameCase {
            cold_ramp: true,
            ..FrameCase::new(diamond(), Engine::Staged).chunked()
        },
    );
}

/// The sorted frame with the chunk timing forgotten before every frame.
///
/// The ramp. See `megakernel_frame_cold_ramp`.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn sorted_frame_cold_ramp(bencher: Bencher) {
    run_frames(
        bencher,
        "sorted_frame_cold_ramp",
        &FrameCase {
            cold_ramp: true,
            ..FrameCase::new(diamond(), Engine::Sorted).chunked()
        },
    );
}

/// The staged frame under a 2 MiB output budget: about eight chunks per frame, timing warm.
///
/// Every chunk pays the per-chunk host work (parameter write, bind groups,
/// readback copy, map), so this case shows the per-chunk cost.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn staged_frame_small_chunks(bencher: Bencher) {
    run_frames(
        bencher,
        "staged_frame_small_chunks",
        &FrameCase {
            chunk_budget: Some(SMALL_CHUNK_BUDGET_BYTES),
            ..FrameCase::new(diamond(), Engine::Staged).chunked()
        },
    );
}

/// The sorted frame under a 2 MiB output budget: about eight chunks per frame, timing warm.
///
/// See `staged_frame_small_chunks`.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn sorted_frame_small_chunks(bencher: Bencher) {
    run_frames(
        bencher,
        "sorted_frame_small_chunks",
        &FrameCase {
            chunk_budget: Some(SMALL_CHUNK_BUDGET_BYTES),
            ..FrameCase::new(diamond(), Engine::Sorted).chunked()
        },
    );
}

/// An adaptive pass over every tile of a 640x480 frame at 4 samples, through `GpuBackend`.
///
/// The live pass. The live host pass reads each chunk back through one staging
/// buffer that grows to the largest chunk and is reused, and does not overlap one chunk with the
/// next. The backend runs the live kernels, whatever engine the process switches name.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn live_pass_frame(bencher: Bencher) {
    let case = "live_pass_frame";
    let (backend, decline) = measure_setup(
        case,
        "device and renderer setup",
        GpuBackend::acquire_with_diagnostics,
    );
    if let Some(reason) = decline {
        println!("{case}: skipped, no usable GPU backend ({reason})");
        return;
    }
    let (width, height, spp) = (640u32, 480u32, 4u32);
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = diamond();
    let scene = GpuSceneRef {
        interior_extent: None,
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: HIGH_BOUNCES,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        estimator: Some(Estimator::APP_DEFAULT),
    };
    let live = LiveTiles::all(width, height, 16);
    let cancel = AtomicBool::new(false);
    let workload = Workload {
        engine: "live-tile megakernel",
        width,
        height,
        spp,
        calls: 1,
    };
    println!("{case}: {:?}", backend.adapter_label());
    bench_gpu(bencher, case, workload, true, |sample_offset, frame| {
        let (outcome, tuples) = backend.try_accumulate_geom_surface_live_observed(
            pleochroma::renderer::gpu_backend::GpuPass {
                scene: black_box(&scene),
                tools: &[],
                surface: &SurfaceScene::IDEAL,
                sample_offset,
                spp,
            },
            black_box(&live),
            &mut frame.sums,
            &mut frame.half,
            &cancel,
            &mut FrameSolveReport::default(),
        );
        completed_gpu_pass(outcome, "live-tile megakernel", tuples)
    });
}
