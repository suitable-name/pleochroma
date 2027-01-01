//! The hand-off of a `RemoteOnly` redraw to a worker thread.
//!
//! [`redraw_from_epoch`] runs on the UI thread for every `Frame`/`Preview` and at the epoch's
//! end. It only stamps a job and hands it through the door of [`TickUi`](super::ui::TickUi) to
//! a [`LatestWorker`]: the snapshot of the merged sum, the tonemap, the preview upscale and the
//! denoise bookkeeping run there ([`run_redraw`](run::run_redraw)), and the finished pixels come
//! back through the event loop. A burst replaces the waiting job (the latest wins), and a result
//! is shown only if its job is newer than the picture on screen and the epoch it was made from is
//! still the lane's ([`accept_newer`]). A job the system refuses a thread for is kept and handed
//! over again by the next tick.

mod run;

use super::{
    state::{Orchestrator, lock},
    wording::NOT_DRAWN,
    ui::Tick,
    update::is_combining,
};
use crate::{
    MainWindow,
    bridge::{render_thread::RenderContext, sample_cursor::LiveEpoch},
    gui::latest_worker::{LatestWorker, Refused, Turn},
};
use pleochroma_net::client::Accumulator;
use run::run_redraw;
#[cfg(test)]
pub(super) use run::{draw, show};
use slint::Weak;
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

/// One redraw of the epoch's merged sum, with everything the worker needs.
pub(super) struct RedrawJob {
    pub(super) ui_weak: Weak<MainWindow>,
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) state: Arc<Mutex<Orchestrator>>,
    pub(super) width: u32,
    pub(super) height: u32,
    /// The chunk whose latest preview is shown while the epoch has no sample yet.
    pub(super) preview: Option<Arc<Mutex<Accumulator>>>,
    /// The submission number ([`Orchestrator::redraw_seq`]); only a newer one than the one
    /// shown may reach the screen.
    pub(super) seq: u64,
    /// The time of the submission.
    pub(super) at: Instant,
}

/// Shows the epoch's merged remote sum for `LiveComputeTarget::RemoteOnly`: stamps a job and
/// hands it to the redraw worker, never blocking the UI thread on the snapshot or tonemap. The
/// job reads the live epoch, the context and the orchestrator fresh when it runs, so a
/// waiting job replaced by a newer one loses nothing.
pub(super) fn redraw_from_epoch(
    tick: Tick<'_>,
    width: u32,
    height: u32,
    preview: Option<Arc<Mutex<Accumulator>>>,
    now: Instant,
) {
    let job = {
        let mut orch = lock(tick.state);
        orch.redraw_seq += 1;
        // Stamped at submission: the Frame/Preview rate limit in `handle_remote_update` reads
        // it.
        orch.last_redraw_at = Some(now);
        // This job replaces one that was refused a thread.
        orch.owed_redraw = None;
        RedrawJob {
            ui_weak: tick.ui.handle(),
            render_ctx: Arc::clone(tick.render_ctx),
            state: Arc::clone(tick.state),
            width,
            height,
            preview,
            seq: orch.redraw_seq,
            at: now,
        }
    };
    hand_redraw(tick, job);
}

/// Hands `job` to its door. A refused job is kept for the next tick and the refusal noted.
pub(super) fn hand_redraw(tick: Tick<'_>, job: RedrawJob) {
    if let Err(refused) = tick.ui.draw(tick, job) {
        tracing::warn!(
            error = %refused.error,
            "Could not start the thread that draws the coordinator's picture."
        );
        let mut orch = lock(tick.state);
        orch.note_refused(NOT_DRAWN, &refused.error);
        orch.owed_redraw = Some(*refused.request);
    }
}

/// The worker that draws the remote picture, the newest job first. Its thread starts with the
/// first job; a panic is logged by the worker and the next frame redraws.
pub(super) fn redraw_worker() -> LatestWorker<RedrawJob> {
    LatestWorker::new(
        "remote-redraw",
        |job: &RedrawJob| job.seq,
        |job: RedrawJob, _turn: &Turn| run_redraw(job),
        |_: u64, _: &str| {},
    )
}

/// Hands `job` to the redraw worker, never running it on the calling thread.
///
/// # Errors
///
/// The job back when the operating system refused the worker thread.
pub(super) fn submit_redraw(
    state: &Arc<Mutex<Orchestrator>>,
    job: RedrawJob,
) -> Result<(), Refused<RedrawJob>> {
    let replaced = lock(state).redraw_worker.submit(job)?;
    // Dropped after the lock: an old job holds the state.
    drop(replaced);
    Ok(())
}

/// Whether a result of job `seq` may be shown given the newest `shown` one, recording it when
/// so. A result that finished after a newer one was shown is stale and dropped.
#[must_use]
pub(super) const fn accept_newer(shown: &mut u64, seq: u64) -> bool {
    if seq > *shown {
        *shown = seq;
        true
    } else {
        false
    }
}

/// The callback a finished background pass (guide prepass or denoise) runs: queues a checked
/// redraw of the epoch on the Slint event loop, so the finished picture appears without a timer
/// or further movement.
pub(super) fn redraw_when_ready(
    ui_weak: Weak<MainWindow>,
    render_ctx: Arc<Mutex<RenderContext>>,
    state: Arc<Mutex<Orchestrator>>,
    (width, height): (u32, u32),
) -> impl FnOnce() + Send + 'static {
    move || {
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            let tick = Tick {
                ui: &ui,
                render_ctx: &render_ctx,
                state: &state,
            };
            redraw_from_epoch(tick, width, height, None, Instant::now());
        });
    }
}

/// Whether a result computed from `epoch` still belongs on screen: the lane holds that epoch, the
/// render context's live epoch is the very same `Arc` (the render thread released or replaced it
/// otherwise, up to a poll tick before the lane notices), and the render thread does not draw the
/// combined image (`Both`).
#[must_use]
pub(super) fn epoch_is_current(
    lane_epoch: Option<&Arc<LiveEpoch>>,
    context_epoch: Option<&Arc<LiveEpoch>>,
    combining: bool,
    epoch: &Arc<LiveEpoch>,
) -> bool {
    !combining
        && lane_epoch.is_some_and(|lane| Arc::ptr_eq(lane, epoch))
        && context_epoch.is_some_and(|context| Arc::ptr_eq(context, epoch))
}

/// Whether the result computed from `epoch` as job `seq` is still to be shown: it passes
/// [`epoch_is_current`] and no newer result was shown.
pub(super) fn deliverable(
    state: &Arc<Mutex<Orchestrator>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    epoch: &Arc<LiveEpoch>,
    seq: u64,
) -> bool {
    let combining = is_combining(render_ctx);
    let context_epoch = RenderContext::lock(render_ctx).live_epoch.clone();
    let mut orch = lock(state);
    let current = epoch_is_current(
        orch.live_lane
            .as_ref()
            .map(crate::bridge::remote::live_lane::LiveLane::epoch),
        context_epoch.as_ref(),
        combining,
        epoch,
    );
    current && accept_newer(&mut orch.shown_redraw_seq, seq)
}

#[cfg(test)]
mod tests;
