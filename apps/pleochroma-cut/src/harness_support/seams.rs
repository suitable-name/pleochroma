//! Faults and holds kept until the current scenario ends.

use std::cell::RefCell;

use super::{
    fault_guard::{ArmedFault, take_unreached},
    holds::{Switch, SwitchHold, replace_same},
    long_jobs::HeldJob,
};

enum Kept {
    Fault(ArmedFault),
    Switch(SwitchHold),
    Job(HeldJob),
}

thread_local! {
    static KEPT: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// Lets go of the kept seams and returns faults that the scenario never reached.
#[must_use]
pub fn end_scenario() -> Vec<String> {
    for entry in KEPT.take() {
        match entry {
            Kept::Fault(fault) => drop(fault),
            Kept::Switch(hold) => drop(hold),
            Kept::Job(job) => drop(job),
        }
    }
    take_unreached()
}

/// Ends the jobs kept for the scenario, whose window is going away.
///
/// A held job owns a strong handle to its window, which would keep the window and its design
/// library open after the shutdown. Faults and switches stay armed.
pub(super) fn end_held_jobs() {
    let held: Vec<_> = KEPT.with_borrow_mut(|kept| {
        kept.extract_if(.., |entry| matches!(entry, Kept::Job(_)))
            .collect()
    });
    // Ending a job calls the app, so the list is free by now.
    drop(held);
}

impl ArmedFault {
    /// Keeps the fault armed until the scenario ends.
    pub fn for_scenario(self) {
        KEPT.with_borrow_mut(|kept| kept.push(Kept::Fault(self)));
    }
}

impl SwitchHold {
    /// Keeps the switch held until the scenario ends or the switch is released.
    pub fn for_scenario(self) {
        KEPT.with_borrow_mut(|kept| kept.push(Kept::Switch(self)));
    }
}

impl HeldJob {
    /// Keeps the job running until the scenario ends.
    ///
    /// A second hold of the same job takes the place of the first, so the job is never free in
    /// between.
    pub fn for_scenario(self) {
        let job = self.job();
        let old = KEPT.with_borrow_mut(|kept| {
            replace_same(kept, Kept::Job(self), |one| {
                matches!(one, Kept::Job(held) if held.job() == job)
            })
        });
        // Ending a job calls the app, so the list is free by now.
        drop(old);
    }
}

pub(super) fn let_go(switch: &'static Switch) {
    let released: Vec<_> = KEPT.with_borrow_mut(|kept| {
        kept.extract_if(.., |entry| matches!(entry, Kept::Switch(hold) if hold.is_of(switch)))
            .collect()
    });
    drop(released);
}

#[cfg(test)]
mod tests {
    use super::{Switch, end_held_jobs, end_scenario, let_go};
    use crate::harness_support::{
        fault_guard::OneShot,
        long_jobs::{hold_long_job, running_jobs},
    };
    use pleochroma_editor::long_jobs::LongJob;
    use std::panic::catch_unwind;

    #[test]
    fn a_held_job_lasts_until_the_scenario_ends() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = crate::MainWindow::new().expect("the window is built");
            hold_long_job(&ui, LongJob::Optimize).for_scenario();
            assert_eq!(running_jobs(), [LongJob::Optimize.id()]);
            hold_long_job(&ui, LongJob::Optimize).for_scenario();
            assert_eq!(running_jobs(), [LongJob::Optimize.id()]);
            assert_eq!(end_scenario(), [] as [String; 0]);
            assert_eq!(running_jobs(), [] as [&str; 0]);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn closing_the_window_ends_the_kept_jobs() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = crate::MainWindow::new().expect("the window is built");
            hold_long_job(&ui, LongJob::Optimize).for_scenario();
            end_held_jobs();
            assert_eq!(running_jobs(), [] as [&str; 0]);
            assert_eq!(end_scenario(), [] as [String; 0]);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_guard_dropped_by_a_panic_lets_go_and_reports_nothing() {
        static SWITCH: Switch = Switch::new();
        static OTHER: Switch = Switch::new();
        static FAULTS: OneShot<u8> = OneShot::new();

        let result = catch_unwind(|| {
            let _hold = SWITCH.hold();
            let _fault = FAULTS.arm(1, "in a panic");
            panic!("wanted");
        });
        assert!(matches!(result, Err(payload) if payload.downcast_ref::<&str>() == Some(&"wanted")));
        assert!(!SWITCH.is_on());
        assert_eq!(FAULTS.take_if(|_| true), None);
        assert_eq!(end_scenario(), [] as [String; 0]);

        SWITCH.hold().for_scenario();
        FAULTS.arm(1, "kept fault").for_scenario();
        assert!(SWITCH.is_on());
        assert_eq!(end_scenario(), ["kept fault"]);
        assert!(!SWITCH.is_on());
        assert_eq!(FAULTS.take_if(|_| true), None);
        assert_eq!(end_scenario(), [] as [String; 0]);

        SWITCH.hold().for_scenario();
        OTHER.hold().for_scenario();
        let_go(&SWITCH);
        assert!(!SWITCH.is_on());
        assert!(OTHER.is_on());
        let_go(&SWITCH);
        assert!(!SWITCH.is_on());
        assert!(OTHER.is_on());
        assert_eq!(end_scenario(), [] as [String; 0]);
        assert!(!OTHER.is_on());
    }
}
