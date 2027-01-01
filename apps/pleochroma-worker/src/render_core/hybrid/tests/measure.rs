//! The manual GPU-only against hybrid measurement. It is `#[ignore]`d: it needs a real adapter and
//! compares throughput, not sums.

use super::*;
use crate::stream_emit::{BatchRamp, TARGET_SUBBATCH};
use std::time::Duration;

/// Runs `trace` over `total` samples in adaptively sized sub-batches, as `run_tracer` does (the
/// same [`BatchRamp`]), and returns the wall time. The measurement legs share it, so all
/// configurations are timed under the same batching.
fn time_adaptive_loop(total: u32, mut trace: impl FnMut(u32, u32)) -> Duration {
    let overall = Instant::now();
    let mut ramp = BatchRamp::seeded(1, TARGET_SUBBATCH);
    let mut produced = 0u32;
    while produced < total {
        let this_batch = ramp.next(total - produced);
        let start = Instant::now();
        trace(produced, this_batch);
        ramp.record(this_batch, start.elapsed());
        produced += this_batch;
    }
    overall.elapsed()
}

/// One untimed 1-spp dispatch that pays the GPU's one-time warm-up cost before a measurement
/// starts.
fn warm_up_gpu(gpu: &GpuBackend, scene: &SceneState) {
    let mut warm = vec![Vec3::ZERO; scene.width as usize * scene.height as usize];
    let camera = crate::render_core::scene_camera(scene).expect("the test scene's camera is valid");
    let environment = scene
        .lighting_preset
        .studio(scene.exposure, scene.light_yaw, scene.light_pitch)
        .with_backdrop(scene.backdrop);
    let _ = gpu.try_accumulate(
        &crate::render_core::prepared::gpu_scene_ref(
            scene,
            &camera,
            environment,
            (&[], &scene.material),
            None,
        ),
        0,
        1,
        &mut warm,
    );
}

/// Manual measurement, not a correctness check. It reports GPU-only against hybrid throughput on
/// this machine's real adapter, both through the adaptive sub-batch loop of `run_tracer`. A
/// single huge `hybrid_trace` call would keep the first calibration for the whole batch, while
/// real use re-measures per batch. Needs `--features gpu` and real hardware.
#[test]
#[ignore = "manual measurement: prints GPU-only vs. hybrid throughput on this machine's real adapter"]
fn measure_hybrid_speedup_against_gpu_only() {
    let gpu = GpuBackend::acquire();
    assert!(
        gpu.adapter_label().is_some(),
        "this measurement requires a real adapter -- run probe_gpu_adapter first"
    );

    let scene = SceneState {
        width: 800,
        height: 600,
        max_bounces: 6,
        ..sized_scene(8, 8)
    };
    let total_samples: u32 = 2000;
    let threads = 0;

    // Warm up the GPU (adapter/pipeline compile) before either measurement, so neither one
    // unfairly eats that one-time cost.
    warm_up_gpu(&gpu, &scene);

    // GPU-only baseline, adaptively sub-batched like `run_tracer` without hybrid.
    let gpu_only_elapsed = time_adaptive_loop(total_samples, |first, n| {
        let _ = crate::render_core::trace_samples_with_gpu(&gpu, &scene, first, n, threads);
    });

    // Hybrid, with the same sub-batching: it calibrates once up front, then splits and blends
    // every sub-batch, as `run_tracer` does once a job clears `HYBRID_MIN_SPP`.
    let hybrid_start = Instant::now();
    {
        let mut calib_buf = vec![Vec3::ZERO; scene.width as usize * scene.height as usize];
        let (frac, consumed) = match calibrate(
            &gpu,
            input(&scene, (0, total_samples), threads, &never_cancel()),
            &mut calib_buf,
        ) {
            CalibrationOutcome::Split(frac, consumed) => (frac, consumed),
            other => panic!("gpu available, expected a Split outcome, got {other:?}"),
        };
        let mut gpu_frac = Some(frac);
        let mut ramp = BatchRamp::seeded(1, TARGET_SUBBATCH);
        let mut produced = consumed;
        while produced < total_samples {
            let this_batch = ramp.next(total_samples - produced);
            let start = Instant::now();
            let _ = hybrid_trace(
                &gpu,
                &scene,
                (produced, this_batch),
                threads,
                &mut gpu_frac,
                &never_cancel(),
            );
            ramp.record(this_batch, start.elapsed());
            produced += this_batch;
        }
        eprintln!("final gpu_frac={gpu_frac:?}");
    }
    let hybrid_elapsed = hybrid_start.elapsed();

    // CPU-only reference, same adaptive loop, no GPU involved. It shows why hybrid helps or
    // not: the wall time per hybrid batch is max(gpu_time, cpu_time), not a weighted average.
    let cpu_only_samples: u32 = 200; // fewer: the CPU is much slower per sample here.
    let cpu_only_elapsed = time_adaptive_loop(cpu_only_samples, |first, n| {
        let _ = crate::render_core::trace_samples(&scene, first, n, threads);
    });
    let cpu_only_rate = f64::from(cpu_only_samples) / cpu_only_elapsed.as_secs_f64();

    let gpu_only_rate = f64::from(total_samples) / gpu_only_elapsed.as_secs_f64();
    let hybrid_rate = f64::from(total_samples) / hybrid_elapsed.as_secs_f64();
    eprintln!(
        "GPU-only: {total_samples} samples in {gpu_only_elapsed:?} ({gpu_only_rate:.1} samples/s)"
    );
    eprintln!(
        "Hybrid:   {total_samples} samples in {hybrid_elapsed:?} ({hybrid_rate:.1} samples/s)"
    );
    eprintln!(
        "CPU-only: {cpu_only_samples} samples in {cpu_only_elapsed:?} ({cpu_only_rate:.1} samples/s)"
    );
    eprintln!(
        "Speedup (hybrid vs GPU-only): {:.2}x",
        hybrid_rate / gpu_only_rate
    );
    eprintln!(
        "GPU is {:.1}x faster than CPU per-sample on this scene",
        gpu_only_rate / cpu_only_rate
    );
}
