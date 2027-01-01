//! The waits of the loop: of a pass that cannot run, with what is shown before it, of an idle
//! loop and of an iteration that has to wait for the display.
//!
//! A parked loop has no time limit. What another thread delivers reaches it through the
//! [`LoopWake`](super::super::context::wake::LoopWake): the Stone Shadow builder, the metrics
//! worker, the display thread and the remote frames of a combined image notify it, and every
//! edit of the context does. The next iteration reads the result and comes back here.

use super::{
    super::{frame_helpers::ProgressAfterStop, pacing::next_cycle_at},
    Flow,
    frame::{Frame, PhaseView, StillSync},
    skip,
    state::LiveLoop,
};

impl LiveLoop {
    /// Nothing to do until an edit or a delivery of another thread. Only the pause after a
    /// released pose drag ends by time, so it alone sets a clock.
    pub(super) fn rest<T>(&self) -> Flow<T> {
        self.tracer
            .retreat
            .wait_until(self.scene.pose_hold.settles_at());
        skip()
    }

    /// Nothing was traced and the picture could not be shown yet: waits for the display cycle
    /// that runs (its end wakes the loop), or until the next one is due.
    pub(super) fn wait_for_the_display(&self, denoise: bool) -> Flow {
        let until = if self.display.busy() {
            None
        } else {
            next_cycle_at(self.accum.last_cycle_at, denoise)
        };
        self.tracer.retreat.wait_until(until);
        skip()
    }

    /// Shows what a parked loop would otherwise hold back, then waits for the next wake.
    pub(super) fn park(&mut self, f: &Frame, pv: &PhaseView, st: &StillSync) -> Flow {
        // Nothing is prepared for a frame that cannot run, and nothing would poll it.
        self.tracer.gpu_backend.clear_preparing_status();
        self.reports
            .gpu_status(self.tracer.gpu_backend.status_message());
        // No display cycle will carry the metrics. A busy display thread wakes the loop when
        // its cycle ends.
        self.reports.metrics_fresh(!self.display.busy());
        // The pass of this iteration failed after the notes were pushed.
        self.publish_refusal(&f.inp);
        // A combined image still progresses while a remote chunk is being traced.
        let delivering = f.remote.done_now < f.inp.target_samples
            && f.remote
                .epoch
                .as_ref()
                .is_some_and(|epoch| epoch.has_chunk_in_flight());
        self.show_remote_progress(f, pv, st)?;
        // A display cycle on its way would start the activity again behind the stop; its
        // end wakes the loop, which comes back here. A finished picture the window has not
        // answered for yet ends the activity itself, and a stop behind it would clear its
        // progress; the answer wakes the loop too.
        let finishing = self.reports.sent.is_some_and(|sent| sent.converged);
        if !delivering && !finishing && !self.display.busy() {
            self.reports.trace_stopped(ProgressAfterStop::Clear);
        }
        // The pause after a released pose drag ends by time, and a parked loop has no clock:
        // the shadow build it holds back starts in the next iteration instead.
        if !f.inp.holds.pose_held() && self.scene.pose_hold.end_settle() {
            return skip();
        }
        self.tracer.retreat.wait();
        skip()
    }

    /// The display cycle of a combined image whose remote half advanced: the local pass
    /// cannot run, the remote samples are still the picture.
    fn show_remote_progress(&mut self, f: &Frame, pv: &PhaseView, st: &StillSync) -> Flow {
        // A preview is smaller than the epoch's image, so nothing could be added to it.
        let combinable = !pv.phase.is_preview()
            && f.remote
                .epoch
                .as_ref()
                .is_some_and(|epoch| epoch.dimensions() == (pv.width, pv.height));
        if !combinable || f.remote.done_now <= self.accum.last_displayed_remote_samples {
            return Flow::Continue(());
        }
        // The last samples must not wait out the display interval: no later cycle may come.
        self.accum.last_cycle_at = None;
        self.present(f, pv, st)?;
        Flow::Continue(())
    }
}
