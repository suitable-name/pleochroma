//! What the render thread reports to the window: progress and finished frames.

use super::{JobController, ownership::RunOwner, progress_gate::ProgressGate, with_controller};
use crate::MainWindow;
use pleochroma_render_jobs::{JobProgress, JobSink};
use slint::Weak;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How often a running job's progress reaches the window, at most.
pub(super) const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// The window may receive this after the run or its controller has retired. The queue
/// owns no vault reference and can only update the live controller's exact run.
pub(super) fn run_update<F>(
    owner: &Arc<RunOwner>,
    update: F,
) -> impl FnOnce() + Send + 'static + use<F>
where
    F: FnOnce(&JobController, &RunOwner) + Send + 'static,
{
    let owner = Arc::downgrade(owner);
    move || {
        with_controller(|controller| {
            if controller.pending_claim.closed() {
                return;
            }
            if let Some(owner) = owner.upgrade() {
                let current = controller
                    .state
                    .borrow()
                    .current
                    .as_ref()
                    .is_some_and(|run| Arc::ptr_eq(&run.owner, &owner));
                if current {
                    update(controller, &owner);
                }
            }
        });
    }
}

/// Forwards a running job's progress to the UI thread: progress at most four times a
/// second, every finished frame.
pub(super) struct UiSink {
    pub(super) ui: Weak<MainWindow>,
    pub(super) owner: Arc<RunOwner>,
    pub(super) gate: ProgressGate,
}

#[cfg(feature = "ui-harness")]
impl UiSink {
    /// After a tick that shows progress (`fraction` above 0 and below 1): waits, between two
    /// sample batches, while the harness holds render jobs and the job is not told to stop.
    /// Pause, Cancel and closing the app set the stop flag, so they end the wait.
    fn hold_after(&self, fraction: f32) {
        while self.holds_progress(fraction) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn holds_progress(&self, fraction: f32) -> bool {
        fraction > 0.0
            && fraction < 1.0
            && crate::harness_support::render_jobs_held()
            && !self.owner.cancel.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl JobSink for UiSink {
    fn progress(&mut self, progress: &JobProgress) {
        let send = self.gate.lets_through(Instant::now(), progress);
        // The harness must see the actual interior tick where it has parked the worker,
        // even when a tiny render reached that tick within the throttle interval.
        #[cfg(feature = "ui-harness")]
        let send = send || self.holds_progress(progress.fraction);
        if !send {
            return;
        }
        let progress = progress.clone();
        // The tick is sent before the harness's hold, so the window shows the first progress.
        #[cfg(feature = "ui-harness")]
        let fraction = progress.fraction;
        let update = run_update(&self.owner, move |controller, owner| {
            controller.on_progress(owner, progress);
        });
        let _ = self.ui.upgrade_in_event_loop(move |_| update());
        #[cfg(feature = "ui-harness")]
        self.hold_after(fraction);
    }

    fn frame_finished(&mut self, frames_done: u32, frames_total: u32) {
        // Tried once: the library's connection waits itself, and the next frame writes the
        // count again.
        match self.owner.record_frame(frames_done) {
            Ok(true) => {
                let update = run_update(&self.owner, move |controller, owner| {
                    controller.on_frame(owner, frames_done);
                });
                let _ = self.ui.upgrade_in_event_loop(move |_| update());
            }
            Ok(false) => {}
            Err(error) => tracing::warn!(
                "The progress of render job {} ({frames_done} of {frames_total} frames) could not be stored: {error:#}",
                self.owner.id
            ),
        }
    }
}
