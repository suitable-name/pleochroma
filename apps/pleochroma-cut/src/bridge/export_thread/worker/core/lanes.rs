//! The phases of one [`super::render_accumulation`] call: resolving the remote lane
//! (availability, then calibration), running the local and remote lanes concurrently
//! over one shared claim point, and merging each engine's buffer exactly once.

use super::super::{
    taps::{LinearImageKind, RenderTaps, SnapshotSchedule, summed},
    types::{Accumulation, AccumulationCarry, AccumulationOutcome},
};
use crate::{
    bridge::{
        export_thread::{
            ExportProgress, TracingTick,
            batch::{
                ClaimSize, ExportCtx, HYBRID_MIN_SPP, LaneStop, LocalRate, SharedLanes,
                calibrate_split_confirmed, local_chunk_size, run_local_batches,
            },
            params::ComputeTarget,
            preview::{Clock, PreviewThrottle, SystemClock, ThumbSums},
            remote::{self, RemoteCapability, RemoteLaneJob, RemoteProgress},
            sample_cursor::SampleCursor,
            scene_snapshot::SceneSnapshot,
        },
        progress_note::ProgressNote,
    },
    settings::{LocalComputeTarget, WorkerSettings},
};
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::SceneState;
use std::sync::atomic::{AtomicBool, Ordering};

/// The absolute index of the sample that is `done` samples into a render whose first sample
/// is `offset`. With `offset` 0 it is `done`.
#[must_use]
const fn absolute_sample(offset: u32, done: u32) -> u32 {
    offset.saturating_add(done)
}

mod both;
mod calibration;
use calibration::resolve_remote_rate;

mod claim;
use claim::claim_size_of;

mod probe;
pub(super) use probe::resolve_remote_capability;

mod verdicts;
use verdicts::lane_missing;

/// The speed the next frame starts from. One that was measured before the coordinator
/// changed says nothing.
fn next_remote_rate(
    outcome: &remote::RemoteLaneOutcome,
    planned: Option<f64>,
    carried: Option<f64>,
) -> Option<f64> {
    let rate = if outcome.capability.is_some() {
        outcome.final_rate
    } else {
        outcome.final_rate.or(planned).or(carried)
    };
    rate.filter(|rate| *rate > 0.0)
}

/// A `render_accumulation` call's fixed inputs, shared by its phases.
pub(super) struct RenderJob<'a> {
    /// The scene being rendered.
    pub(super) scene: &'a SceneSnapshot,
    /// The camera yaw this call renders from.
    pub(super) cam_yaw: f32,
    /// The camera pitch this call renders from.
    pub(super) cam_pitch: f32,
    /// Output width in pixels.
    pub(super) width: u32,
    /// Output height in pixels.
    pub(super) height: u32,
    /// Samples per pixel to accumulate.
    pub(super) samples_per_pixel: u32,
    /// The absolute index of the first sample (0 for an ordinary render): the render traces
    /// absolute samples `sample_offset..sample_offset + samples_per_pixel`.
    pub(super) sample_offset: u32,
    /// Which engines may render.
    pub(super) compute_target: ComputeTarget,
    /// The configured remote worker, if any.
    pub(super) worker: Option<&'a WorkerSettings>,
    /// Raised to abandon the render.
    pub(super) cancel: &'a AtomicBool,
}

/// What the remote lane needs for one call: the worker's capability, the scene as it is
/// sent and the starting throughput estimate. All `None` when no remote lane runs.
struct RemoteLanePlan {
    /// The worker's capability, once it is in play.
    capability: Option<RemoteCapability>,
    /// The scene state sent to the worker.
    scene_state: Option<SceneState>,
    /// `Some(rate)` once a lane is worth running this call -- either freshly
    /// calibrated, or carried forward from a prior call on the same carry.
    rate: Option<f64>,
}

impl RemoteLanePlan {
    /// The borrowed handles the concurrent phase runs the remote lane with; `None` when
    /// no remote lane is in play.
    fn lane<'a>(&'a self, progress: Option<&'a RemoteProgress>) -> Option<RemoteLane<'a>> {
        let rate = self.rate?;
        Some(RemoteLane {
            rate,
            capability: self
                .capability
                .as_ref()
                .expect("remote_rate implies remote_capability"),
            scene_state: self
                .scene_state
                .as_ref()
                .expect("remote_rate implies scene_state"),
            progress: progress.expect("remote_rate implies remote_progress"),
        })
    }
}

/// The remote lane's borrowed inputs for the concurrent phase.
#[derive(Clone, Copy)]
struct RemoteLane<'a> {
    /// The lane's starting throughput estimate (samples/sec).
    rate: f64,
    /// The worker's capability.
    capability: &'a RemoteCapability,
    /// The scene state sent to the worker.
    scene_state: &'a SceneState,
    /// Where the lane merges its finished chunks.
    progress: &'a RemoteProgress,
}

/// What the concurrent phase's local and remote lanes share.
struct LaneSetup<'a, 'b> {
    /// The scene/camera/environment context the local batches render with.
    ctx: &'a ExportCtx<'b>,
    /// The claim point both lanes draw samples from.
    cursor: SampleCursor,
    /// How many samples the local lane claims at a time.
    local_claim_size: u32,
    /// `--progress-raw` without a remote lane: the samples per pixel done before the
    /// local lane starts. Each claim is then capped to end on the next snapshot point.
    snapshot_base: Option<u32>,
    /// Output width in pixels.
    width: u32,
    /// Output height in pixels.
    height: u32,
    /// Raised to abandon the render.
    cancel: &'a AtomicBool,
    /// `true` only for `ComputeTarget::Both` -- gates whether a remote chunk's
    /// unfinished remainder is handed to the cursor for local to pick up, or fails the
    /// render outright. `RemoteOnly` never falls back: no local lane runs under it.
    fallback_to_local: bool,
    /// `false` only for `RemoteOnly` -- local claims nothing and the calling thread
    /// just polls for progress while remote's lane runs.
    run_local: bool,
    /// The speed the local loop publishes for the remote lane.
    local_rate: &'a LocalRate,
}

impl LaneSetup<'_, '_> {
    /// The local lane's next claim, `traced` samples per pixel into its own share: the
    /// chunk size, capped at the next snapshot point when the render takes snapshots.
    fn claim_size(&self, traced: u32) -> ClaimSize {
        claim_size_of(self.local_claim_size, self.snapshot_base, traced)
    }
}

/// `Err(Cancelled)` once `cancel` is set.
fn check_not_cancelled(cancel: &AtomicBool) -> Result<(), AccumulationOutcome> {
    if cancel.load(Ordering::Relaxed) {
        Err(AccumulationOutcome::Cancelled)
    } else {
        Ok(())
    }
}

/// Resolves the remote lane's availability and starting throughput estimate for this
/// call (remote availability, then remote calibration), spending any calibration
/// samples from `job`'s budget into `accum`/`samples_done`. `Err` carries the message
/// that fails the whole render (`RemoteOnly` only).
fn prepare_remote_lane(
    job: &RenderJob<'_>,
    carry: &mut AccumulationCarry,
    samples_done: &mut u32,
    (accum, lost): (&mut [Vec3], &mut FrameSolveReport),
    pending_note: &mut Option<String>,
) -> Result<RemoteLanePlan, String> {
    // ---- Remote availability --------------------------------------------------------
    let mut capability = resolve_remote_capability(
        carry,
        job.compute_target,
        job.worker,
        job.scene,
        job.width,
        job.height,
        pending_note,
    )?;
    let scene_state = capability.as_ref().map(|_| {
        remote::scene_state_from_snapshot(
            job.scene,
            job.width,
            job.height,
            job.cam_yaw,
            job.cam_pitch,
        )
    });

    // ---- Remote calibration: an initial throughput estimate, not a fixed split ----
    // `Some(rate)` once a lane is worth running this call -- either freshly
    // calibrated, or carried forward from a prior call on the same `carry`. `None`
    // means no remote lane this call: declined outright (handled above), too little
    // budget left, or a fresh probe failed/was cancelled/ran short.
    let rate: Option<f64> = if let (Some(cap), Some(state)) = (capability.as_mut(), &scene_state) {
        resolve_remote_rate(
            job,
            carry,
            (cap, state),
            samples_done,
            (accum, lost),
            pending_note,
        )?
    } else {
        None
    };
    Ok(RemoteLanePlan {
        capability,
        scene_state,
        rate,
    })
}

/// Runs the concurrent phase: the local lane (unless `RemoteOnly`) and, if `remote` is
/// in play, the remote lane on its own thread, both claiming from `setup.cursor`.
/// Returns what the remote lane ended with (nothing without one).
fn run_lanes(
    setup: &LaneSetup<'_, '_>,
    remote_lane: Option<RemoteLane<'_>>,
    gpu_frac: &mut Option<f64>,
    accum: &mut [Vec3],
    gpu_accum: Option<&mut [Vec3]>,
    on_local_batch: impl FnMut(u32, &[Vec3], Option<&[Vec3]>),
) -> remote::RemoteLaneOutcome {
    let cursor = &setup.cursor;
    let cancel = setup.cancel;
    let Some(RemoteLane {
        rate,
        capability,
        scene_state,
        progress,
    }) = remote_lane
    else {
        if !setup.run_local {
            return remote::RemoteLaneOutcome {
                fatal: None,
                final_rate: None,
                capability: None,
            };
        }
        // No remote lane in play at all -- an already-`true` "remote lane done" flag
        // collapses `run_local_batches`' stop condition to "stop once the cursor is
        // empty", with no separate single-engine code path to keep in sync.
        let no_remote_lane = AtomicBool::new(true);
        let abandoned = AtomicBool::new(false);
        let end = run_local_batches(
            setup.ctx,
            SharedLanes {
                cursor,
                stop: LaneStop {
                    cancel,
                    abandoned: &abandoned,
                },
                remote_lane_done: &no_remote_lane,
                local_rate: setup.local_rate,
            },
            |traced| setup.claim_size(traced),
            gpu_frac,
            (accum, gpu_accum),
            on_local_batch,
        );
        // A CPU refusal is a failed export with its reason, not a cancel.
        return remote::RemoteLaneOutcome {
            fatal: end.failure(),
            final_rate: None,
            capability: None,
        };
    };
    let (width, height, fallback_to_local) = (setup.width, setup.height, setup.fallback_to_local);
    // Set by `run_remote_lane` as the LAST thing it does, once its claim loop has
    // permanently ended -- `run_local_batches` depends on that ordering to know
    // it's safe to stop waiting for a possible late `return_to_local`.
    let remote_lane_done = AtomicBool::new(false);
    let abandoned = AtomicBool::new(false);
    let shared = SharedLanes {
        cursor,
        stop: LaneStop {
            cancel,
            abandoned: &abandoned,
        },
        remote_lane_done: &remote_lane_done,
        local_rate: setup.local_rate,
    };
    let job = RemoteLaneJob {
        capability,
        scene_state,
        progress,
        width,
        height,
        initial_rate: rate,
        fallback_to_local,
    };

    both::run_both(setup, shared, &job, gpu_frac, (accum, gpu_accum), on_local_batch)
}

/// Merges remote's and the GPU's separate accumulations into `accum`, each exactly once,
/// now that the concurrent phase has ended.
fn merge_lane_buffers(
    accum: &mut [Vec3],
    remote: Option<RemoteProgress>,
    gpu_accum: Option<&[Vec3]>,
) {
    // Merge remote's full contribution exactly once, now that the concurrent phase has
    // ended -- merging earlier would race local's CPU threads writing the same pixel
    // indices. Mirrors the GPU buffer's own single end-of-render merge just below.
    if let Some(progress) = remote {
        let remote_buf = progress.into_buffer();
        for (dst, src) in accum.iter_mut().zip(&remote_buf) {
            *dst += *src;
        }
    }

    // Merge the GPU's separate accumulation exactly once. A render no card takes part in has
    // none.
    for (px, gpu_px) in accum.iter_mut().zip(gpu_accum.unwrap_or_default()) {
        *px += *gpu_px;
    }
}

/// The hybrid CPU+GPU split the concurrent phase starts from.
///
/// That is the split carried from a prior call (`carried`), or else a fresh timing probe with its
/// confirmation batch. The probe's samples are real: `samples_done` moves past them, into
/// `buffers` (`(accum, gpu_accum)`). A render that takes snapshots (`snapshots`) gets the probe
/// alone: its first claims end on the snapshot points, and a confirmation batch would run past
/// the first one. `None` is one engine per batch: the Ray-Traced engine, a render with a path
/// cache (`CacheRun::accumulate` runs one engine per batch), any compute choice but `CpuGpu`,
/// no buffer for a card's sums (a carried split is dropped then), or too few samples left to
/// split. `Some(1.0)` is the GPU alone, chosen because the GPU does
/// nearly all of the work (`batch::calibrate_split`).
fn starting_split(
    ctx: &ExportCtx<'_>,
    job: &RenderJob<'_>,
    local_compute: LocalComputeTarget,
    carried: Option<f64>,
    snapshots: bool,
    samples_done: &mut u32,
    buffers: (&mut [Vec3], Option<&mut [Vec3]>),
) -> Option<f64> {
    if matches!(job.compute_target, ComputeTarget::RemoteOnly)
        || ctx.scene.engine.is_ray()
        || ctx.path_cache.is_some()
        || local_compute != LocalComputeTarget::CpuGpu
        || job.samples_per_pixel - *samples_done < HYBRID_MIN_SPP
    {
        return None;
    }
    let (accum, gpu_accum) = buffers;
    let gpu_accum = gpu_accum?;
    carried.or_else(|| {
        // `samples_done` counts samples; the probe wants the absolute index it starts at.
        let mut absolute = absolute_sample(job.sample_offset, *samples_done);
        let available = if snapshots {
            0
        } else {
            job.samples_per_pixel - *samples_done
        };
        let frac =
            calibrate_split_confirmed(ctx, &mut absolute, available, accum, gpu_accum, job.cancel);
        *samples_done = absolute.saturating_sub(job.sample_offset);
        frac
    })
}

/// The progress report of one tick of the ordinary render: `total_done` of `samples_per_pixel`
/// samples, with the tick's thumbnail.
const fn tick_report(
    total_done: u32,
    samples_per_pixel: u32,
    preview: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
) -> TracingTick {
    TracingTick {
        fraction: total_done as f32 / samples_per_pixel as f32,
        samples_done: total_done,
        samples_total: samples_per_pixel,
        preview,
    }
}

/// Reports the same sample count that went into each thumbnail. A skipped thumbnail
/// needs only the already-published scalar count.
struct LaneProgress<'a, C: Clock = SystemClock> {
    dimensions: (u32, u32),
    budget: u32,
    calibration: u32,
    local_done: u32,
    reported: u32,
    remote: Option<&'a RemoteProgress>,
    pending_note: Option<ProgressNote>,
    taps: &'a RenderTaps,
    preview: PreviewThrottle<C>,
    snapshots: SnapshotSchedule,
}

impl<C: Clock> LaneProgress<'_, C> {
    fn tick(&mut self, local_done: u32, (cpu, gpu): (&[Vec3], Option<&[Vec3]>)) -> TracingTick {
        let (preview, total) = self.preview_and_total(local_done, (cpu, gpu));
        self.reported = total;
        let report = tick_report(total, self.budget, preview);
        let local_total = self.calibration + local_done;
        if local_done > 0
            && self.remote.is_none()
            && self.taps.wants_snapshots()
            && self.snapshots.due(local_total)
        {
            self.taps.publish(
                LinearImageKind::Snapshot,
                self.dimensions,
                local_total,
                &summed(cpu, gpu),
            );
        }
        report
    }

    /// Sends the waiting note and a waiting loss of light, then the tick.
    fn report_tick(
        &mut self,
        ctx: &ExportCtx<'_>,
        local_done: u32,
        buffers: (&[Vec3], Option<&[Vec3]>),
        report: &mut impl FnMut(ExportProgress),
    ) {
        if let Some(note) = self.take_note(ctx) {
            report(ExportProgress::Note(note.into_text()));
        }
        super::notes::send_lost_light(ctx, report);
        report(ExportProgress::Tracing(self.tick(local_done, buffers)));
    }

    /// The thumbnail of this tick, only when the throttle says it is due, and the sample count the
    /// tick reports. The remote pixels are read inside the due closure, never before it. The
    /// thumbnail is divided by the verified samples; the count also holds the running ones, and
    /// it never goes back.
    fn preview_and_total(
        &mut self,
        local_done: u32,
        (cpu, gpu): (&[Vec3], Option<&[Vec3]>),
    ) -> (Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>, u32) {
        self.local_done = local_done;
        let local_total = self.calibration + local_done;
        let (width, height) = self.dimensions;
        let remote = self.remote;
        let preview = self.preview.on_due(|| {
            let mut thumb = ThumbSums::new(width, height);
            thumb.add(cpu);
            if let Some(card) = gpu {
                thumb.add(card);
            }
            let verified = remote.map_or(0, |progress| progress.fold_into(&mut thumb));
            thumb.into_picture(local_total.saturating_add(verified))
        });
        let total = local_total
            .saturating_add(remote.map_or(0, RemoteProgress::shown_samples))
            .max(self.reported)
            .min(self.budget);
        (preview, total)
    }

    fn take_note(&mut self, ctx: &ExportCtx<'_>) -> Option<ProgressNote> {
        self.pending_note
            .take()
            .or_else(|| ctx.take_cache_note())
            .or_else(|| {
                self.remote
                    .and_then(RemoteProgress::take_note)
                    .map(ProgressNote::new)
            })
    }

    fn committed(&self) -> Result<u32, AccumulationOutcome> {
        let committed = self.calibration
            + self.local_done
            + self.remote.map_or(0, RemoteProgress::committed_samples);
        if committed != self.budget {
            return Err(AccumulationOutcome::Failed(format!(
                "Render completed {committed} of {} required samples.",
                self.budget,
            )));
        }
        Ok(committed)
    }

    /// Closes the progress of a render that holds all `committed` samples.
    ///
    /// What the remote lane lost is noted once, the notes still waiting are reported and, when
    /// no report reached `committed` yet, a last one is.
    fn report_completion(
        &mut self,
        ctx: &ExportCtx<'_>,
        committed: u32,
        report_progress: &mut impl FnMut(ExportProgress),
    ) {
        // Noted once for the export, also when the local lanes lost light too.
        if let Some(remote) = self.remote {
            ctx.note_solve_failures(&remote.lost_report());
        }
        while let Some(note) = self.take_note(ctx) {
            report_progress(ExportProgress::Note(note.into_text()));
        }
        super::notes::send_lost_light(ctx, report_progress);
        if self.reported != committed {
            report_progress(ExportProgress::Tracing(tick_report(
                committed,
                self.budget,
                None,
            )));
        }
    }
}

/// The body of [`super::render_accumulation`], run once [`super::with_export_ctx`] built `ctx`.
/// `Err` is an early end of the render (cancelled or failed); `Ok` the finished buffer.
pub(super) fn render_on_ctx(
    ctx: &ExportCtx<'_>,
    job: &RenderJob<'_>,
    local_compute: LocalComputeTarget,
    carry: &mut AccumulationCarry,
    mut report_progress: impl FnMut(ExportProgress),
) -> Result<Accumulation, AccumulationOutcome> {
    let (width, height, samples_per_pixel) = (job.width, job.height, job.samples_per_pixel);
    let sample_end = job
        .sample_offset
        .checked_add(samples_per_pixel)
        .ok_or_else(|| {
            AccumulationOutcome::Failed("The requested sample range is too large.".to_owned())
        })?;
    let mut accum = vec![Vec3::ZERO; (width as usize) * (height as usize)];
    let mut samples_done = 0u32;
    let mut pending_note: Option<String> = None;
    // What the calibration probe's samples lost on the remote computer.
    let mut probe_lost = FrameSolveReport::default();
    let remote_plan = prepare_remote_lane(
        job,
        carry,
        &mut samples_done,
        (&mut accum, &mut probe_lost),
        &mut pending_note,
    );
    ctx.note_solve_failures(&probe_lost);
    check_not_cancelled(job.cancel)?;
    let remote_plan = remote_plan.map_err(AccumulationOutcome::Failed)?;
    if let Some(why) = lane_missing(
        job.compute_target,
        remote_plan.rate,
        samples_per_pixel - samples_done,
    ) {
        return Err(AccumulationOutcome::Failed(why.to_owned()));
    }
    let mut gpu_accum = job.card_buffer(ctx, local_compute, accum.len());
    check_not_cancelled(job.cancel)?;
    // The path cache's note leads the first progress tick.
    let pending_note =
        ProgressNote::joined(ctx.take_cache_note(), pending_note.map(ProgressNote::new));

    // CPU and GPU trace disjoint ranges and accumulate into separate buffers.
    let mut gpu_frac = starting_split(
        ctx,
        job,
        local_compute,
        carry.hybrid_frac,
        carry.taps.wants_snapshots(),
        &mut samples_done,
        (&mut accum, gpu_accum.as_deref_mut()),
    );
    check_not_cancelled(job.cancel)?;

    // ---- The concurrent phase: local and (if in play) remote share one cursor -----
    // Both calibration probes above are real, already-counted work -- `samples_done`
    // marks where the shared claim point for the REST of the budget begins. A single
    // atomic claim point both lanes draw from concurrently avoids handing a lane a
    // fixed slice that finishes early with nothing further to claim.
    let local_rate = LocalRate::starting_at(carry.local_rate);
    let setup = LaneSetup {
        ctx,
        cursor: SampleCursor::new(absolute_sample(job.sample_offset, samples_done), sample_end),
        local_claim_size: local_chunk_size(samples_per_pixel),
        // Snapshots come from the local buffers only, so a remote lane takes none.
        snapshot_base: (carry.taps.wants_snapshots() && remote_plan.rate.is_none())
            .then_some(samples_done),
        width,
        height,
        cancel: job.cancel,
        fallback_to_local: matches!(job.compute_target, ComputeTarget::Both),
        run_local: job.runs_local(),
        local_rate: &local_rate,
    };
    let remote_progress = remote_plan.rate.map(|_| RemoteProgress::new(accum.len()));
    let mut progress = LaneProgress {
        dimensions: (width, height),
        budget: samples_per_pixel,
        calibration: samples_done,
        local_done: 0,
        reported: 0,
        remote: remote_progress.as_ref(),
        pending_note,
        taps: &carry.taps,
        preview: PreviewThrottle::new(),
        snapshots: SnapshotSchedule::new(),
    };
    let outcome = run_lanes(
        &setup,
        remote_plan.lane(remote_progress.as_ref()),
        &mut gpu_frac,
        &mut accum,
        gpu_accum.as_deref_mut(),
        |done, cpu, gpu| {
            if !job.cancel.load(Ordering::Relaxed) {
                progress.report_tick(ctx, done, (cpu, gpu), &mut report_progress);
            }
        },
    );

    // Carry calibration forward to the next frame when rendering a sequence.
    carry.hybrid_frac = gpu_frac;
    if let Some(capability) = &outcome.capability {
        carry.remote_capability = Some(capability.clone());
    }
    carry.remote_rate = next_remote_rate(&outcome, remote_plan.rate, carry.remote_rate);
    carry.local_rate = local_rate.get();

    // A user-initiated cancel discards the whole render, remote's partial contribution
    // included. `run_remote_batch` already sent `CANCEL` to the worker for whatever
    // chunk was in flight once it observed `cancel`, so this is just bookkeeping
    // catching up.
    check_not_cancelled(job.cancel)?;

    // An unrecovered lane failure precludes publication even if pixels arrived.
    if let Some(message) = outcome.fatal {
        return Err(AccumulationOutcome::Failed(message));
    }

    let committed = progress.committed()?;
    progress.report_completion(ctx, committed, &mut report_progress);

    merge_lane_buffers(&mut accum, remote_progress, gpu_accum.as_deref());
    check_not_cancelled(job.cancel)?;

    Ok(finished_accumulation(accum, samples_per_pixel))
}

/// The finished buffer of an ordinary render.
const fn finished_accumulation(accum: Vec<Vec3>, samples_per_pixel: u32) -> Accumulation {
    Accumulation {
        accum,
        samples_per_pixel,
        #[cfg(any(test, feature = "adaptive-sampling"))]
        adaptive: None,
    }
}

#[cfg(test)]
mod progress_tests;

#[cfg(test)]
mod tests;
