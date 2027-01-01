//! The hybrid CPU+GPU split: the calibration that measures it and the batch that runs it.
//!
//! The CPU share must not slow a render. Calibration is a short timing probe
//! (`calibrate_split`), and a GPU that does `HYBRID_MAX_GPU_SHARE` or more of the work runs
//! alone (`settled_gpu_share`).

#[cfg(doc)]
use super::split::{HYBRID_MAX_GPU_SHARE, cpu_threads_beside_gpu};
use super::{
    ExportCtx, HYBRID_MIN_SPP, halves,
    split::{
        CALIBRATION_SPP, CPU_PROBE_MAX, CPU_PROBE_MIN, HYBRID_CONFIRM_SPP, HYBRID_LOG,
        gpu_share_of, next_split, settled_gpu_share,
    },
};
use glam::Vec3;
use pleochroma::renderer::gpu_backend::GpuAccumulate;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

/// Measures both engines and returns the GPU's share of a hybrid batch, or `None` when the GPU
/// declines (no adapter, no `gpu` feature, or a scene it cannot trace) or `cancel` ends it.
///
/// The GPU takes two real 1-spp samples, both counted toward the export. The first includes
/// buffer allocation and driver warm-up, so only the second is timed.
///
/// The CPU side is a probe, not a sample: a few rows, timed for at most the GPU sample's time
/// and discarded. A whole CPU sample would cost as much as dozens of GPU samples, so the probe
/// is scaled up to a full sample's time.
///
/// Returns `1.0` (the GPU alone) when the share reaches [`HYBRID_MAX_GPU_SHARE`]. Checks
/// `cancel` between the GPU and CPU measurements.
pub(in crate::bridge::export_thread) fn calibrate_split(
    ctx: &ExportCtx<'_>,
    samples_done: &mut u32,
    gpu_accum: &mut [Vec3],
    cancel: &AtomicBool,
) -> Option<f64> {
    // A retired backend declines, without touching the possibly corrupted renderer.
    if ctx.scene.engine.is_ray() || ctx.gpu_retired.load(Ordering::Relaxed) {
        return None;
    }
    // Untimed warm-up sample: a real export sample (counted below), just not the one
    // whose wall-clock cost feeds the split.
    if ctx.try_gpu(*samples_done, 1, gpu_accum, cancel) != GpuAccumulate::Done {
        return None;
    }
    *samples_done += 1;

    let start = Instant::now();
    if ctx.try_gpu(*samples_done, 1, gpu_accum, cancel) != GpuAccumulate::Done {
        return None;
    }
    let gpu_elapsed = start.elapsed();
    *samples_done += 1;

    if cancel.load(Ordering::Relaxed) {
        return None;
    }

    let (rows, cpu_elapsed) = ctx.probe_cpu(
        *samples_done,
        gpu_elapsed.clamp(CPU_PROBE_MIN, CPU_PROBE_MAX),
        cancel,
    );
    let gpu_time = gpu_elapsed.as_secs_f64().max(1e-9);
    // The time of a whole CPU sample, scaled from the probe's rows. A probe that finished no row
    // within its budget is a CPU far slower than the GPU.
    let cpu_time = (rows > 0).then(|| {
        let probed = f64::from(u32::try_from(rows).unwrap_or(u32::MAX));
        (cpu_elapsed.as_secs_f64() * f64::from(ctx.height) / probed).max(1e-9)
    });
    // GPU share proportional to measured throughput (1/time per engine).
    let frac = cpu_time.map_or(1.0, |cpu_time| {
        (cpu_time / (gpu_time + cpu_time)).clamp(0.0, 1.0)
    });
    let settled = settled_gpu_share(frac);
    tracing::debug!(
        target: HYBRID_LOG,
        gpu_secs = gpu_time,
        cpu_secs = cpu_time.unwrap_or(f64::INFINITY),
        split = frac,
        settled,
        "hybrid calibration"
    );
    tracing::info!(
        target: "pleochroma_cut::render_bench",
        gpu_share_pct = frac * 100.0,
        gpu_only = settled >= 1.0,
        probe_rows = rows,
        "hybrid split: calibrated"
    );
    Some(settled)
}

/// [`calibrate_split`], then, when the render splits, one small real batch that checks the split.
///
/// One timing is noisy, so the seed can be far off. The confirmation batch
/// ([`HYBRID_CONFIRM_SPP`] samples) runs both engines on real shares, and [`hybrid_batch`]
/// corrects a lopsided split ([`next_split`]) before the first full batch. A GPU-only split needs
/// no confirmation. `available` is the samples left from `samples_done`. If there are too few for
/// the probe, the confirmation and a batch after it, the seed is used as is. `available` 0 skips
/// the confirmation, which renders with snapshots need.
pub(in crate::bridge::export_thread) fn calibrate_split_confirmed(
    ctx: &ExportCtx<'_>,
    samples_done: &mut u32,
    available: u32,
    accum: &mut [Vec3],
    gpu_accum: &mut [Vec3],
    cancel: &AtomicBool,
) -> Option<f64> {
    let mut frac = calibrate_split(ctx, samples_done, gpu_accum, cancel);
    let splits = frac.is_some_and(|share| share < 1.0);
    let room = available >= CALIBRATION_SPP + HYBRID_CONFIRM_SPP + HYBRID_MIN_SPP;
    // A cancelled confirmation counts no sample.
    if splits
        && room
        && !cancel.load(Ordering::Relaxed)
        && hybrid_batch(
            ctx,
            *samples_done,
            HYBRID_CONFIRM_SPP,
            &mut frac,
            (accum, gpu_accum),
            cancel,
        )
    {
        *samples_done += HYBRID_CONFIRM_SPP;
    }
    frac
}

/// One hybrid batch: the GPU traces the lower sample range into `gpu_accum` on a scoped thread
/// while the CPU traces the upper range into `accum`. The ranges are disjoint, so each engine's
/// stratification stays consistent. If the GPU declines (e.g. device loss), its share is retraced
/// on the CPU so the sample count stays exact, and `gpu_frac` is cleared.
///
/// # Adapting the split
///
/// `calibrate_split` measures only one dispatch pair, and a fixed split would ignore drift over a
/// long export. A batch that measures both engines updates `gpu_frac` through [`next_split`]. A
/// batch that runs one engine leaves it unchanged, since there is no second timing to compare.
///
/// # When the CPU share is dropped
///
/// A share that reaches [`HYBRID_MAX_GPU_SHARE`] is stored as `1.0` ([`settled_gpu_share`]), and
/// later batches run on the GPU alone. While both engines run, the CPU leaves one core to the
/// thread that feeds the GPU ([`cpu_threads_beside_gpu`]).
///
/// # Cancellation
///
/// `false` when `cancel` ended a share: the batch counts for nothing and the buffers are
/// discarded with the export. A share on the GPU ends at its next turn, and its sums are
/// discarded; nothing of it is traced again.
pub(super) fn hybrid_batch(
    ctx: &ExportCtx<'_>,
    samples_done: u32,
    this_batch: u32,
    gpu_frac: &mut Option<f64>,
    (accum, gpu_accum): (&mut [Vec3], &mut [Vec3]),
    cancel: &AtomicBool,
) -> bool {
    // A retired backend forces this batch onto the CPU and ends any GPU share.
    let frac = if ctx.gpu_retired.load(Ordering::Relaxed) {
        *gpu_frac = None;
        0.0
    } else {
        gpu_frac.unwrap_or(0.0)
    };
    let gpu_share = gpu_share_of(this_batch, frac);
    let cpu_share = this_batch - gpu_share;

    if gpu_share == 0 {
        return ctx.render_cpu(this_batch, samples_done, accum, cancel);
    }

    let (gpu_end, gpu_elapsed, (cpu_done, cpu_elapsed)) = if cpu_share == 0 {
        let start = Instant::now();
        let end = ctx.try_gpu(samples_done, gpu_share, gpu_accum, cancel);
        (end, start.elapsed(), (true, None))
    } else {
        halves::run_halves(
            ctx,
            (samples_done, gpu_share, cpu_share),
            (&mut *accum, &mut *gpu_accum),
            cancel,
        )
    };

    match gpu_end {
        GpuAccumulate::Done => {}
        GpuAccumulate::Cancelled => return false,
        GpuAccumulate::Declined(_) | GpuAccumulate::Refused(_) => {
            let retraced = ctx.render_cpu(gpu_share, samples_done, accum, cancel);
            if cpu_share == 0 || cpu_elapsed.is_some() {
                *gpu_frac = None;
            }
            return cpu_done && retraced;
        }
    }

    // Only completed, concurrent shares measure a split.
    if let Some(cpu_elapsed) = cpu_elapsed.filter(|_| cpu_done) {
        let gpu_secs = gpu_elapsed.as_secs_f64().max(1e-9);
        let cpu_secs = cpu_elapsed.as_secs_f64().max(1e-9);
        let gpu_rate = f64::from(gpu_share) / gpu_secs;
        let cpu_rate = f64::from(cpu_share) / cpu_secs;
        let measured_frac = gpu_rate / (gpu_rate + cpu_rate);
        let updated = next_split(frac, measured_frac, (gpu_secs, cpu_secs));
        let settled = settled_gpu_share(updated);
        tracing::debug!(
            target: HYBRID_LOG,
            gpu_share,
            cpu_share,
            gpu_secs,
            cpu_secs,
            split = frac,
            measured = measured_frac,
            next = settled,
            "hybrid batch"
        );
        if settled > updated {
            tracing::info!(
                target: "pleochroma_cut::render_bench",
                gpu_share_pct = updated * 100.0,
                "hybrid split: the GPU share reached the limit, the rest of this render runs on the GPU alone"
            );
        }
        *gpu_frac = Some(settled);
    }
    cpu_done
}
