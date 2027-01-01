//! The one run of each kind this window waits for.

use crate::gui::long_jobs::{JobId, JobTicket};

/// The one run of its kind this window waits for. Empty when none runs, and as soon as Cancel
/// or another design ended the wait, although the worker may still be busy.
#[derive(Default)]
pub(super) struct RunSlot(Option<JobTicket>);

impl RunSlot {
    /// Waits for the run of `ticket`. A ticket that is still there is dropped, which ends its
    /// job.
    pub(super) fn hold(&mut self, ticket: JobTicket) -> JobId {
        let id = ticket.id();
        self.0 = Some(ticket);
        id
    }

    /// The run waited for.
    #[must_use]
    pub(super) fn run(&self) -> Option<JobId> {
        self.0.as_ref().map(JobTicket::id)
    }

    /// Whether `run` is the run waited for.
    #[must_use]
    pub(super) fn awaits(&self, run: JobId) -> bool {
        self.0.as_ref().is_some_and(|ticket| ticket.id() == run)
    }

    /// Whether no run is waited for.
    #[cfg(test)]
    #[must_use]
    pub(super) const fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Ends the wait, whatever run it was for.
    pub(super) const fn take(&mut self) -> Option<JobTicket> {
        self.0.take()
    }

    /// Ends the wait for `run`. Another run's ticket stays.
    pub(super) fn take_run(&mut self, run: JobId) -> Option<JobTicket> {
        if self.awaits(run) { self.0.take() } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{DEEP_SOLVE_RUN, OPTIMIZE_RUN, clear_analysis_results},
        *,
    };
    use crate::gui::editor::callbacks::test_window::TestWindow;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    use pleochroma_cut_ui_units::on_ui_thread;

    #[test]
    fn only_the_run_whose_ticket_is_held_is_awaited() {
        let mut slot = RunSlot::default();
        assert!(slot.is_empty());
        assert!(slot.take().is_none());

        let one = slot.hold(JobTicket::for_test(1));
        assert_eq!(one.number(), 1);
        assert!(slot.awaits(one));
        assert!(slot.take().is_some());
        assert!(!slot.awaits(one));
        assert!(slot.take_run(one).is_none());

        let two = slot.hold(JobTicket::for_test(2));
        assert!(!slot.awaits(one));
        assert!(slot.take_run(one).is_none());
        assert!(slot.awaits(two));
        assert!(slot.take_run(two).is_some());
        assert!(slot.take_run(two).is_none());
        assert!(slot.is_empty());

        let older = slot.hold(JobTicket::for_test(1));
        slot.hold(JobTicket::for_test(2));
        assert!(!slot.awaits(older), "the newer run is awaited");
    }

    #[test]
    fn a_progress_tick_of_a_run_nobody_waits_for_is_dropped() {
        on_ui_thread(|| {
            let window = TestWindow::on(Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            ));
            let held = OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(1)));
            assert!(OPTIMIZE_RUN.with(|slot| slot.awaits(held)), "while held");

            OPTIMIZE_RUN.with_mut(RunSlot::take);
            assert!(!OPTIMIZE_RUN.with(|slot| slot.awaits(held)), "cancelled");

            let deep = DEEP_SOLVE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(2)));
            let optimize = OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(3)));
            clear_analysis_results(&window.ui);
            assert!(!DEEP_SOLVE_RUN.with(|slot| slot.awaits(deep)), "new design");
            assert!(!OPTIMIZE_RUN.with(|slot| slot.awaits(optimize)), "new design");

            let older = OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(4)));
            OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(5)));
            assert!(!OPTIMIZE_RUN.with(|slot| slot.awaits(older)), "newer run");
        });
    }
}
