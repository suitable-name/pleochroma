//! CPU and GPU shares of one hybrid batch.

use super::{
    ExportCtx,
    split::{all_cpu_threads, cpu_threads_beside_gpu},
};
use crate::gui::{background::guarded, thread_start::start_scoped};
use glam::Vec3;
use pleochroma::renderer::gpu_backend::GpuAccumulate;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// Runs both shares. The CPU timing is available only when the shares ran concurrently.
pub(super) fn run_halves(
    ctx: &ExportCtx<'_>,
    (samples_done, gpu_share, cpu_share): (u32, u32, u32),
    (accum, gpu_accum): (&mut [Vec3], &mut [Vec3]),
    cancel: &AtomicBool,
) -> (GpuAccumulate, Duration, (bool, Option<Duration>)) {
    let cpu_samples = (cpu_share, samples_done + gpu_share);
    let concurrent = thread::scope(|scope| {
        let task = match start_scoped("export-gpu", scope, || {
            gpu_half(ctx, samples_done, gpu_share, &mut *gpu_accum, cancel)
        }) {
            Ok(task) => task,
            Err(error) => {
                tracing::warn!(%error, "the GPU half of the batch runs on the export thread");
                return None;
            }
        };
        let (cpu_done, cpu_elapsed) = cpu_half(ctx, cpu_samples, accum, cancel);
        let (gpu_end, gpu_elapsed) = task
            .join()
            .unwrap_or_else(|payload| std::panic::resume_unwind(payload));
        Some((gpu_end, gpu_elapsed, (cpu_done, Some(cpu_elapsed))))
    });
    concurrent.unwrap_or_else(|| {
        let (gpu_end, gpu_elapsed) = gpu_half(ctx, samples_done, gpu_share, gpu_accum, cancel);
        let (cpu_done, _) = cpu_half(ctx, cpu_samples, accum, cancel);
        (gpu_end, gpu_elapsed, (cpu_done, None))
    })
}

fn gpu_half(
    ctx: &ExportCtx<'_>,
    first: u32,
    samples: u32,
    target: &mut [Vec3],
    cancel: &AtomicBool,
) -> (GpuAccumulate, Duration) {
    let start = Instant::now();
    let end = guarded("the GPU half of the batch", || {
        ctx.try_gpu(first, samples, target, cancel)
    })
    .unwrap_or_else(|_| {
        ctx.gpu_retired.store(true, Ordering::Relaxed);
        GpuAccumulate::Declined("the GPU half stopped unexpectedly")
    });
    (end, start.elapsed())
}

fn cpu_half(
    ctx: &ExportCtx<'_>,
    samples: (u32, u32),
    target: &mut [Vec3],
    cancel: &AtomicBool,
) -> (bool, Duration) {
    let start = Instant::now();
    let threads = cpu_threads_beside_gpu(all_cpu_threads());
    let done = ctx.render_cpu_on(threads, samples, target, cancel);
    (done, start.elapsed())
}
