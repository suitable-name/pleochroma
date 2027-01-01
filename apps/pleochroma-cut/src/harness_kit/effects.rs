//! Records coverage actions and the effects observed by each scenario.

use std::cell::RefCell;
use uiprobe::{ElementHandle, report::Report};

pub use crate::harness_effects::{
    Attempt, Outcome, RowEnd, counts, export_problem, must_run, plan_failure, plan_settled,
    plan_succeeded, row_end, rows_to_even, save_failure, save_settled, summary, take_findings,
};

thread_local! {
    /// The piece the runner entered in this process (`tests/ui_harness/main.rs` sets it around
    /// each piece, like `part::set`): the scenario the ledger records events under.
    static SCENARIO: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Sets the scenario (piece) name the ledger records events under; an empty name reads as
/// "unnamed scenario".
pub fn enter_scenario(name: &str) {
    SCENARIO.with(|scenario| {
        let mut scenario = scenario.borrow_mut();
        scenario.clear();
        scenario.push_str(name);
    });
}

/// The raw scenario name, empty outside a named piece.
#[must_use]
pub fn entered_scenario() -> String {
    SCENARIO.with(|scenario| scenario.borrow().clone())
}

/// The entered scenario name, or "unnamed scenario" outside a named piece.
fn scenario_name() -> String {
    SCENARIO.with(|scenario| {
        let name = scenario.borrow();
        if name.is_empty() {
            "unnamed scenario".to_owned()
        } else {
            name.clone()
        }
    })
}

/// Begins an attempt at `control` in the entered scenario: records the control as discovered
/// and returns the attempt to record its outcomes with.
#[must_use]
pub fn discover(control: &str) -> Attempt {
    crate::harness_effects::begin_attempt(control, &scenario_name())
}

/// Records a synthetic action (a direct callback invoke, an injected event or a written
/// property) standing in for `control`, as an attempt of its own.
pub fn synthetic(control: &str) {
    discover(control).record(Outcome::Synthetic);
}

/// Records a failed assertion or finding on `control`, as an attempt of its own.
///
/// This is for a failure that has no press. For a failed check of a press use
/// [`Credit::failed`], which names the same attempt.
pub fn failure(control: &str) {
    discover(control).record(Outcome::Failure);
}

/// A printable name of `handle` for the ledger: its accessible label, else its id, else its
/// type name.
#[must_use]
pub fn control_name(handle: &ElementHandle) -> String {
    if let Some(label) = handle.accessible_label()
        && !label.as_str().trim().is_empty()
    {
        return label.to_string();
    }
    if let Some(id) = handle.id()
        && !id.is_empty()
    {
        return id.to_string();
    }
    if let Some(name) = handle.type_name() {
        let name = name.to_string();
        if !name.is_empty() {
            return name;
        }
    }
    "unnamed control".to_owned()
}

/// A coverage action that owes a check of its effect.
#[must_use = "say whether the effect was seen: verified() or failed()"]
pub struct Credit {
    attempt: Option<Attempt>,
    callback: Option<String>,
}

impl Credit {
    /// Records a direct invocation as a synthetic action.
    pub fn callback(key: &str) -> Self {
        let attempt = discover(key);
        attempt.record(Outcome::Synthetic);
        let callback = Some(key.to_owned());
        Self { attempt: Some(attempt), callback }
    }

    /// Records an element press while the element is still available.
    pub fn pressed(root: &ElementHandle, element: &ElementHandle) -> Self {
        uiprobe::coverage::record_activation(element);
        Self::element(root, element, false)
    }

    /// Records a field interaction while the element is still available.
    pub fn touched(root: &ElementHandle, element: &ElementHandle) -> Self {
        uiprobe::coverage::record_touch(element);
        Self::element(root, element, true)
    }

    fn element(root: &ElementHandle, element: &ElementHandle, touched: bool) -> Self {
        uiprobe::coverage::record_wrappers(root, element, touched);
        let attempt = discover(&control_name(element));
        attempt.record(Outcome::Activated);
        Self { attempt: Some(attempt), callback: None }
    }

    /// Also records coverage for the callback driven by this action when verified.
    #[must_use = "use the credit to check the effect of this callback"]
    pub fn drives(mut self, callback: &str) -> Self {
        self.callback = Some(callback.to_owned());
        self
    }

    /// Records that the expected effect was observed.
    pub fn verified(mut self) {
        self.finish(Outcome::Verified);
        self.reached();
    }

    /// Records that the expected effect was absent.
    pub fn failed(mut self) {
        self.finish(Outcome::Failure);
    }

    /// Records the result of the effect check.
    pub fn judge(self, seen: bool) {
        if seen {
            self.verified();
        } else {
            self.failed();
        }
    }

    /// Records a generated row whose callback ran without claiming an effect.
    pub fn reached(mut self) {
        self.attempt = None;
        if let Some(callback) = self.callback.take() {
            uiprobe::coverage::record_callback(&callback);
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        if let Some(attempt) = self.attempt.take() {
            attempt.record(outcome);
        }
    }
}

impl Drop for Credit {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.finish(Outcome::Unverified);
        }
    }
}

/// Records what an unrestorable field visit left as a finding.
///
/// Every problem of `label` becomes a `field-not-restored` finding and a failure of the
/// ledger, one per control.
pub fn report_field_problems(report: &mut Report, label: &str, problems: Vec<String>) {
    for problem in problems {
        failure(&problem);
        report.add_simple(
            "MainWindow",
            "field-not-restored",
            format!("{label}: {problem}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::catch_unwind;

    #[test]
    fn a_credit_ends_in_exactly_one_way() {
        enter_scenario("credit test");
        Credit::callback("M.a").verified();
        Credit::callback("M.b").failed();
        Credit::callback("M.c").reached();
        drop(Credit::callback("M.d"));
        Credit::callback("M.e").judge(true);
        Credit::callback("M.f").judge(false);

        let pressed = |control| {
            let attempt = discover(control);
            attempt.record(Outcome::Activated);
            Credit { attempt: Some(attempt), callback: None }
        };
        pressed("Button.g").drives("M.g").verified();
        pressed("Button.h").drives("M.h").failed();
        assert!(catch_unwind(|| {
            let _credit = Credit::callback("M.i");
            panic!("exercise the credit's panic drop");
        }).is_err());

        let findings = take_findings();
        assert_eq!(
            findings,
            [
                "M.b in scenario \"credit test\" (attempt 1)",
                "the effect of \"M.d\" in scenario \"credit test\" attempt 1 was never checked",
                "M.f in scenario \"credit test\" (attempt 1)",
                "Button.h after an activation of the control in scenario \"credit test\" (attempt 1)",
            ]
        );
        assert_eq!(take_findings(), [] as [String; 0]);

        let recorded = crate::harness_kit::coverage::recorded_callbacks();
        for key in ["M.a", "M.c", "M.e", "M.g"] {
            assert!(recorded.contains(key), "{key} must have callback coverage");
        }
        for key in ["M.b", "M.d", "M.f", "M.h", "M.i"] {
            assert!(!recorded.contains(key), "{key} must have no callback coverage");
        }
        enter_scenario("");
    }
}
