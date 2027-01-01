//! The hybrid CPU+GPU path of the tracer, observed in the tracer's own statistics (not on the
//! wire, where a split is invisible): how many samples each engine traced.
//!
//! Needs a GPU adapter: without one the test prints a skip line, or fails under
//! `PLEOCHROMA_REQUIRE_GPU=1`.

use super::fixtures::tiny_scene;
use crate::{
    assets::TrayPin,
    cli::ComputeMode,
    render_core::hybrid::{HYBRID_MIN_SPP, job_key, seed_split_for_test},
    stream_emit::{sizing::SubbatchSeeds, tracer::trace_range_held_split},
    test_support::adapter::require_gpu,
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use std::sync::{Arc, atomic::AtomicBool};

/// A thread count no other test keys a calibration under (the cache is process-wide, keyed on
/// the resource profile).
const OWN_THREADS: usize = 29;

/// A hybrid job that starts on a seeded 0.5 split, held for the whole job (no recalibration, no
/// blend), has both engines trace samples, and between them exactly the requested range. The
/// final cache decision is not looked at: on a fast adapter it can be GPU-only, which says
/// nothing about whether the job split. The split path is entered only for `Hybrid` with at
/// least [`HYBRID_MIN_SPP`] samples on a scene the GPU can trace.
#[test]
fn a_hybrid_job_on_a_held_split_traces_samples_on_both_engines() {
    let gpu = GpuBackend::acquire();
    if !require_gpu(
        gpu.adapter_label().is_some(),
        "a_hybrid_job_on_a_held_split_traces_samples_on_both_engines",
    ) {
        return;
    }
    let scene = tiny_scene();
    let key = job_key(&gpu, &scene, OWN_THREADS, ComputeMode::Hybrid);
    seed_split_for_test(key, 0.5);
    let samples = HYBRID_MIN_SPP * 4;

    let traced = trace_range_held_split(
        &scene,
        (0, samples),
        (OWN_THREADS, ComputeMode::Hybrid),
        &gpu,
        (&AtomicBool::new(false), &Arc::new(TrayPin::new(None))),
        &SubbatchSeeds::isolated(),
    );

    assert_eq!(traced.done, samples, "the whole range is traced");
    assert!(!traced.panicked && traced.failed.is_none());
    let engines = traced.engines;
    assert!(engines.gpu > 0, "the GPU traced nothing: {engines:?}");
    assert!(engines.cpu > 0, "the CPU traced nothing: {engines:?}");
    assert_eq!(
        engines.gpu + engines.cpu,
        u64::from(samples),
        "the engines together trace the range: {engines:?}"
    );
}

/// The same live backend can serve a CPU-only lane. Every row must reach the CPU
/// collector even though this scene could run on the adapter.
#[test]
fn a_cpu_only_lane_never_dispatches_to_a_live_gpu() {
    use crate::render_core::row_progress::{OnRow, RowSink};

    let gpu = GpuBackend::acquire();
    if !require_gpu(
        gpu.adapter_label().is_some(),
        "a_cpu_only_lane_never_dispatches_to_a_live_gpu",
    ) {
        return;
    }
    let scene = tiny_scene();
    assert!(crate::render_core::scene_uses_gpu(&scene, &gpu));
    let counter = Arc::new(OnRow::new(|| {}));
    let sink: Arc<dyn RowSink> = counter.clone();
    let range = crate::stream_emit::tracer::trace_range_counting(
        &scene,
        (0, 2),
        (1, ComputeMode::OnlyCpu),
        &gpu,
        (&AtomicBool::new(false), &Arc::new(TrayPin::new(None))),
        (&SubbatchSeeds::isolated(), sink),
    );
    assert_eq!(range.done, 2);
    assert_eq!(counter.rows(), u64::from(2 * scene.height));
}

/// A cold ramp dispatches one sample twice. A worker scratch frame would have a
/// different address. No CPU row may be collected during either successful GPU pass.
#[test]
fn successive_gpu_passes_accumulate_directly_into_the_returned_sum() {
    let gpu = GpuBackend::acquire();
    if !require_gpu(
        gpu.adapter_label().is_some(),
        "successive_gpu_passes_accumulate_directly_into_the_returned_sum",
    ) {
        return;
    }
    let scene = tiny_scene();
    let trace = |first, count| {
        crate::stream_emit::tracer::trace_range_seeded(
            &scene,
            (first, count),
            (1, ComputeMode::OnlyGpu),
            &gpu,
            (&AtomicBool::new(false), &Arc::new(TrayPin::new(None))),
            &SubbatchSeeds::isolated(),
        )
    };
    // Any CPU row counted here would run the sink and fail the test.
    let (range, targets) = crate::render_core::dispatch::dispatch_targets(|| {
        crate::stream_emit::tracer::trace_range_counting(
            &scene,
            (0, 2),
            (1, ComputeMode::OnlyGpu),
            &gpu,
            (&AtomicBool::new(false), &Arc::new(TrayPin::new(None))),
            (
                &SubbatchSeeds::isolated(),
                Arc::new(crate::render_core::row_progress::OnRow::new(|| {
                    panic!("the GPU declined this pass")
                })),
            ),
        )
    });
    assert_eq!(range.done, 2);
    assert!(!range.panicked && range.failed.is_none());
    assert_eq!(targets, [range.sum.as_ptr() as usize; 2]);
    let first = trace(0, 1);
    let second = trace(1, 1);
    assert_eq!((first.done, second.done), (1, 1));
    let expected: Vec<_> = first
        .sum
        .iter()
        .zip(second.sum)
        .map(|(a, b)| *a + b)
        .collect();
    assert_eq!(range.sum, expected);
}
