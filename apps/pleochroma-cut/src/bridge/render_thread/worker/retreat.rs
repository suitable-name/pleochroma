//! How the loop backs off after a pass that cannot run (an invalid camera, a scene the engine
//! declines): it reports the failure once per scene generation and parks until its input
//! changes, a result arrives from another thread, or the loop is stopped.
//! Only an edit can make the pass run, so there is no time limit and no
//! repeated attempt. The `park` module holds the wait.

use crate::bridge::render_thread::context::wake::LoopWake;
use std::{borrow::Cow, sync::Arc, time::Instant};

/// Which failure is reported.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    /// The pose makes no camera.
    Camera,
    /// The engine declines the scene.
    Engine,
}

/// The loop's back-off state.
pub(super) struct Retreat {
    /// Woken by every committed edit of the context, the stop of the loop included.
    wake: Arc<LoopWake>,
    /// The edit count read before the inputs of this iteration were.
    seen: u64,
    /// The scene generation each failure was last reported for.
    reported: [Option<u64>; 2],
    /// Why the pass of a scene generation cannot run, in the words the cutter is shown.
    refusal: Option<(u64, Cow<'static, str>)>,
}

impl Retreat {
    /// A back-off that waits on `wake`.
    pub(super) const fn new(wake: Arc<LoopWake>) -> Self {
        Self {
            wake,
            seen: 0,
            reported: [None, None],
            refusal: None,
        }
    }

    /// Takes over the edit count `old` read for its iteration, so an edit made since then
    /// still ends the next wait.
    pub(super) const fn resume_from(&mut self, old: &Self) {
        self.seen = old.seen;
    }

    /// Records why the pass of `generation` cannot run.
    pub(super) fn refuse(&mut self, generation: u64, reason: impl Into<Cow<'static, str>>) {
        self.refusal = Some((generation, reason.into()));
    }

    /// Why the pass of `generation` cannot run; `None` for any other scene.
    pub(super) fn refusal(&self, generation: u64) -> Option<&str> {
        self.refusal
            .as_ref()
            .filter(|(refused, _)| *refused == generation)
            .map(|(_, reason)| reason.as_ref())
    }

    /// Called before an iteration reads its inputs: an edit committed after this wakes a wait.
    pub(super) fn begin_iteration(&mut self) {
        self.seen = self.wake.epoch();
    }

    /// `true` the first time `failure` is seen for `generation`; the caller logs only then.
    pub(super) fn first_report(&mut self, failure: Failure, generation: u64) -> bool {
        let slot = &mut self.reported[usize::from(failure == Failure::Engine)];
        let first = *slot != Some(generation);
        *slot = Some(generation);
        first
    }

    /// Parks until a wake since the iteration began: an edit (the stop of the loop included)
    /// or a result of another thread.
    pub(super) fn wait(&self) {
        self.wake.wait_after(self.seen);
    }

    /// Like [`Self::wait`], but no longer than until `until`; `None` sets no deadline.
    pub(super) fn wait_until(&self, until: Option<Instant>) {
        self.wake.wait_until(self.seen, until);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failure is logged once per scene generation, and again for the next one.
    #[test]
    fn a_failure_is_reported_once_per_generation() {
        let mut retreat = Retreat::new(Arc::default());
        assert!(retreat.first_report(Failure::Camera, 7));
        assert!(!retreat.first_report(Failure::Camera, 7));
        assert!(
            retreat.first_report(Failure::Engine, 7),
            "each failure has its own record"
        );
        assert!(!retreat.first_report(Failure::Engine, 7));
        assert!(
            retreat.first_report(Failure::Camera, 8),
            "a new generation reports again"
        );
    }

    /// A refusal belongs to one scene generation; a fixed and an owned text are both kept and
    /// the last one counts.
    #[test]
    fn a_refusal_belongs_to_one_scene_and_the_last_reason_counts() {
        let mut retreat = Retreat::new(Arc::default());
        assert_eq!(retreat.refusal(7), None);
        retreat.refuse(7, "a");
        assert_eq!(retreat.refusal(7), Some("a"));
        assert_eq!(retreat.refusal(8), None);
        retreat.refuse(7, String::from("b"));
        assert_eq!(retreat.refusal(7), Some("b"));
    }

    /// An edit committed after the iteration began ends the wait.
    #[test]
    fn an_edit_during_the_iteration_ends_the_wait_early() {
        let wake: Arc<LoopWake> = Arc::default();
        let mut retreat = Retreat::new(Arc::clone(&wake));
        retreat.begin_iteration();
        wake.notify();
        // Checked first, so a lost edit fails here instead of parking the test.
        assert_ne!(wake.epoch(), retreat.seen, "the edit is recorded");
        retreat.wait();
    }
}
