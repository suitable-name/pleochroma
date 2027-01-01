//! Sharing the pixels of a trace out as tasks, tracing a task's pixels, and assembling the task
//! outputs into the records of every view.

use super::{
    ForwardError, ForwardInput, ViewTraceInput,
    records::{CHROMA_NEUTRAL, PixelLoss, ViewRecords, status},
    trace::{PixelScratch, PixelSink, PixelTask, TraceCtx, trace_working_pixel},
};

/// A run of pixels of one view that one task traces.
pub(super) struct Chunk {
    pub(super) slot: usize,
    pub(super) first: usize,
    pub(super) last: usize,
}

/// What a task returns: its pixels' results in pixel order.
#[derive(Default)]
pub(super) struct ChunkOut {
    pixels: Vec<u32>,
    status: Vec<u8>,
    samples: Vec<u16>,
    mc_mean: Vec<f32>,
    mc_variance: Vec<f32>,
    mc_mean_clear: Vec<f32>,
    mc_variance_clear: Vec<f32>,
    loss: Vec<PixelLoss>,
    counts: Vec<u8>,
    /// The flat records: `n_zones + 1` floats each.
    records: Vec<f32>,
    /// Three chroma codes per record (always stored here; a view of grey records drops them when
    /// it is assembled).
    chroma: Vec<u8>,
    total_samples: u64,
    max_range_mm: f32,
}

/// The pixels to trace in every view (row-major indices, masked pixels left out) and the tasks
/// that share them out.
pub(super) fn plan_chunks(input: &ForwardInput<'_>) -> (Vec<Vec<u32>>, Vec<Chunk>) {
    let opts = input.options;
    let mut actives: Vec<Vec<u32>> = Vec::with_capacity(input.views.len());
    let mut chunks: Vec<Chunk> = Vec::new();
    let chunk_pixels = opts.chunk_pixels.max(1);
    for (slot, v) in input.views.iter().enumerate() {
        let (w, h) = (v.grid.width, v.grid.height);
        let list: Vec<u32> = (0..w * h)
            .filter(|&p| {
                v.mask
                    .is_none_or(|m| m.get(p % w, p / w) & opts.skip_flags == 0)
            })
            .map(|p| u32::try_from(p).expect("a view has fewer than 2^32 pixels"))
            .collect();
        for first in (0..list.len()).step_by(chunk_pixels) {
            chunks.push(Chunk {
                slot,
                first,
                last: (first + chunk_pixels).min(list.len()),
            });
        }
        actives.push(list);
    }
    (actives, chunks)
}

/// Traces the pixels `pixels` (row-major indices) of one view: one task of `trace_rig`.
pub(super) fn trace_chunk(
    ctx: &TraceCtx<'_>,
    view: &ViewTraceInput<'_>,
    pixels: &[u32],
) -> ChunkOut {
    let width = view.grid.width;
    let mut scratch = PixelScratch::new(ctx.traced_bins);
    let mut out = ChunkOut::default();
    for &pixel_id in pixels {
        let p = pixel_id as usize;
        let target = view
            .rel_error_targets
            .and_then(|t| t.get(p))
            .copied()
            .filter(|t| t.is_finite() && *t > 0.0)
            .map_or(ctx.opts.target_rel_error, f64::from);
        let task = PixelTask {
            view: view.view,
            grid: &view.grid,
            x: p % width,
            y: p / width,
            target,
        };
        let sink = PixelSink {
            records: &mut out.records,
            chroma: &mut out.chroma,
            counts: &mut out.counts,
        };
        let px = trace_working_pixel(ctx, &task, &mut scratch, sink);
        out.pixels.push(pixel_id);
        out.status.push(px.status);
        out.samples.push(px.samples);
        out.mc_mean.push(px.mc_mean);
        out.mc_variance.push(px.mc_variance);
        out.mc_mean_clear.push(px.mc_mean_clear);
        out.mc_variance_clear.push(px.mc_variance_clear);
        out.loss.push(px.loss);
        out.total_samples += u64::from(px.samples);
        out.max_range_mm = out.max_range_mm.max(px.max_range_mm);
    }
    out
}

/// Assembles the task outputs in view, then pixel order: the records of every view, the total
/// sample count and the largest cluster range. Every view's store is allocated once at its final
/// size, each chunk's buffer is freed as soon as it is moved, and the CSR invariants of the result
/// are checked before it is returned.
pub(super) fn assemble_views(
    input: &ForwardInput<'_>,
    chunks: &[Chunk],
    outputs: &mut [Option<ChunkOut>],
    traced_bins: usize,
    n_zones: usize,
) -> Result<(Vec<ViewRecords>, u64, f32), ForwardError> {
    let mut views = Vec::with_capacity(input.views.len());
    let mut total_samples = 0_u64;
    let mut max_range = 0.0_f32;
    for (slot, v) in input.views.iter().enumerate() {
        let n = v.grid.width * v.grid.height;
        let floats: usize = chunks
            .iter()
            .zip(outputs.iter())
            .filter(|(chunk, _)| chunk.slot == slot)
            .map(|(_, out)| out.as_ref().map_or(0, |o| o.records.len()))
            .sum();
        let mut view = ViewRecords {
            view: v.view,
            grid: v.grid,
            status: vec![status::SKIPPED; n],
            samples: vec![0; n],
            mc_mean: vec![0.0; n],
            mc_variance: vec![0.0; n],
            mc_mean_clear: vec![0.0; n],
            mc_variance_clear: vec![0.0; n],
            loss: vec![PixelLoss::default(); n],
            offsets: Vec::with_capacity(n * traced_bins + 1),
            stride: n_zones + 1,
            records: Vec::with_capacity(floats),
            chroma: Vec::with_capacity(floats / (n_zones + 1) * 3),
        };
        view.offsets.push(0);
        let mut running = 0_u32;
        let mut next_pixel = 0_usize;
        for (task, chunk) in chunks.iter().enumerate() {
            if chunk.slot != slot {
                continue;
            }
            let Some(mut out) = outputs[task].take() else {
                return Err(ForwardError::Cancelled);
            };
            for (k, &p) in out.pixels.iter().enumerate() {
                let p = p as usize;
                while next_pixel < p {
                    for _ in 0..traced_bins {
                        view.offsets.push(running);
                    }
                    next_pixel += 1;
                }
                view.status[p] = out.status[k];
                view.samples[p] = out.samples[k];
                view.mc_mean[p] = out.mc_mean[k];
                view.mc_variance[p] = out.mc_variance[k];
                view.mc_mean_clear[p] = out.mc_mean_clear[k];
                view.mc_variance_clear[p] = out.mc_variance_clear[k];
                view.loss[p] = out.loss[k];
                for b in 0..traced_bins {
                    running = running
                        .checked_add(u32::from(out.counts[k * traced_bins + b]))
                        .ok_or(ForwardError::BadOptions("too many records for one view"))?;
                    view.offsets.push(running);
                }
                next_pixel = p + 1;
            }
            view.records.append(&mut out.records);
            view.chroma.append(&mut out.chroma);
            total_samples += out.total_samples;
            max_range = max_range.max(out.max_range_mm);
        }
        while next_pixel < n {
            for _ in 0..traced_bins {
                view.offsets.push(running);
            }
            next_pixel += 1;
        }
        // A view whose light is grey keeps no codes: the evaluator then runs the grey arithmetic.
        if view.chroma.iter().all(|&code| code == CHROMA_NEUTRAL) {
            view.chroma = Vec::new();
        }
        view.check_offsets(traced_bins, input.options.max_records)
            .map_err(|what| ForwardError::Internal(format!("view {}: {what}", slot + 1)))?;
        views.push(view);
    }
    Ok((views, total_samples, max_range))
}
