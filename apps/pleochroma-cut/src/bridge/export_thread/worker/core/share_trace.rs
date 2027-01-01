//! The traced part of the viewer's share of a final picture, on the context of one render: the
//! calibration, the batches and the merge of the card's sums.

use super::{
    ClaimSize, ExportCtx, HYBRID_MIN_SPP, LaneStop, LocalComputeTarget, LocalShareEnd,
    MAX_LOCAL_CHUNK, SampleCursor, SharedLanes, Vec3, calibrate_split_confirmed, local_chunk_size,
    run_local_batches,
};
use crate::bridge::export_thread::batch::LocalRate;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Traces `[first, first + samples)` on `ctx`; [`super::render_local_share`] says what the other
/// arguments and the answer mean.
pub(super) fn trace_share(
    ctx: &ExportCtx<'_>,
    (first, samples): (u32, u32),
    local_compute: LocalComputeTarget,
    hybrid_frac: &mut Option<f64>,
    (stop, done): (&AtomicBool, &AtomicU32),
    lost_light: &mut bool,
) -> LocalShareEnd {
    let mut accum = vec![Vec3::ZERO; (ctx.width as usize) * (ctx.height as usize)];
    let mut gpu_accum = ctx.card_buffer(local_compute, accum.len());
    // Absolute cursor for the calibration probe, starting at the tail's first sample.
    let mut next = first;
    let mut gpu_frac = match gpu_accum.as_deref_mut() {
        Some(card)
            if !ctx.scene.engine.is_ray()
                && local_compute == LocalComputeTarget::CpuGpu
                && samples >= HYBRID_MIN_SPP =>
        {
            hybrid_frac.or_else(|| {
                calibrate_split_confirmed(ctx, &mut next, samples, &mut accum, card, stop)
            })
        }
        _ => None,
    };
    // A share stopped before its first batch has still done what the calibration traced.
    done.store(next - first, Ordering::Relaxed);

    let cursor = SampleCursor::new(next, first + samples);
    // No remote lane to wait on: a `true` "remote lane done" flag makes the stop condition "stop
    // once the cursor is empty".
    let no_remote = AtomicBool::new(true);
    let abandoned = AtomicBool::new(false);
    // No lane beside this share asks for the speed.
    let local_rate = LocalRate::default();
    let end = run_local_batches(
        ctx,
        SharedLanes {
            cursor: &cursor,
            stop: LaneStop {
                cancel: stop,
                abandoned: &abandoned,
            },
            remote_lane_done: &no_remote,
            local_rate: &local_rate,
        },
        |_| ClaimSize {
            samples: local_chunk_size(samples),
            limit: MAX_LOCAL_CHUNK,
        },
        &mut gpu_frac,
        (&mut accum, gpu_accum.as_deref_mut()),
        |traced, _accum, _gpu_accum| {
            done.store((next - first) + traced, Ordering::Relaxed);
        },
    );
    *hybrid_frac = gpu_frac;
    *lost_light = ctx.lost_light();
    if let Some(early) = LocalShareEnd::cut_short(end, stop.load(Ordering::Relaxed)) {
        return early;
    }

    // Merge the GPU's accumulation once, as `render_accumulation` does at its end. A share no
    // card takes part in has no such buffer.
    for (px, gpu_px) in accum
        .iter_mut()
        .zip(gpu_accum.as_deref().unwrap_or_default())
    {
        *px += *gpu_px;
    }
    LocalShareEnd::Done(accum)
}
