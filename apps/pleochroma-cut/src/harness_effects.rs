//! Coverage outcomes and harness rules that need no app.
//!
//! Nothing here has a window. It is compiled for tests and for the harness only, so the crate's
//! unit tests judge the ledger, the export check, the planner waits and the coverage copy without
//! a window.
//!
//! The ledger keeps, for each attempt at a control, whether it was found, acted on and checked.
//! It reports a failure, an action nobody checked, and an outcome that does not fit its attempt,
//! each once and in the scenario that made it. A direct callback call never counts as a press of
//! the control.

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

pub mod allow_use;
pub mod clear_area;
pub mod closing;
pub mod coverage_copy;
pub mod denied;
pub mod ends;
pub mod exports;
pub mod forms;
pub mod geometry;
pub mod hover_diagnostics;
pub mod intervals;
pub mod judges;
pub mod lesson_designs;
pub mod menu_rows;
pub mod pictures;
pub mod receipts;
pub mod relaunch;
pub mod route_rules;
pub mod screen;
pub mod scroll_search;
pub mod search_line;
pub mod seed;
pub mod seed_source;
pub mod seed_text;
pub mod siblings;
pub mod steps;
pub mod video_rules;
pub mod waits;
pub mod window_work;

pub use closing::{left_open_problem, windows_left};
pub use ends::{Scope, panic_text};
pub use exports::export_problem;
pub use receipts::{
    DeepSolveEnd, DeepSolveState, PlanEnd, PlanReceipt, PlanState, SaveState, deep_solve_failure,
    deep_solve_settled, library_listed, plan_failure, plan_settled, plan_succeeded,
    save_failure, save_settled, write_of_save, ActionWrite,
};

/// What one event of the pass records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A control or callback was found, and an attempt at it began.
    Discovered,
    /// The real control was activated (a press that reached its handler).
    Activated,
    /// An asserted intended effect was observed.
    Verified,
    /// A direct callback invoke, an injected event or a written property stood in for the control.
    Synthetic,
    /// A finding was recorded (an unexpected picker failure, a failed assertion, a panic).
    Failure,
    /// An action whose effect was never checked.
    Unverified,
}

impl Outcome {
    /// The small arrays the counters live in, indexed by outcome.
    const COUNT: usize = 6;

    /// The counter slot of this outcome.
    const fn index(self) -> usize {
        match self {
            Self::Discovered => 0,
            Self::Activated => 1,
            Self::Verified => 2,
            Self::Synthetic => 3,
            Self::Failure => 4,
            Self::Unverified => 5,
        }
    }

    /// The label of this outcome's counter in summaries and failure sentences.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Activated => "activated",
            Self::Verified => "verified",
            Self::Synthetic => "synthetic",
            Self::Failure => "failures",
            Self::Unverified => "unchecked",
        }
    }
}

/// One attempt at a control in a scenario; outcomes of the attempt are recorded through it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Attempt {
    control: String,
    scenario: String,
    number: u32,
}

impl Attempt {
    /// The control this attempt is about.
    #[must_use]
    pub fn control(&self) -> &str {
        &self.control
    }

    /// The scenario this attempt was begun in.
    #[must_use]
    pub fn scenario(&self) -> &str {
        &self.scenario
    }

    /// The attempt number (1 for the first attempt at the control in its scenario).
    #[must_use]
    pub const fn number(&self) -> u32 {
        self.number
    }

    /// Records `outcome` for this attempt in the process-wide ledger.
    pub fn record(&self, outcome: Outcome) {
        mark_attempt(&self.control, &self.scenario, self.number, outcome);
    }
}

#[derive(Debug, Default)]
struct Action {
    activated: bool,
    synthetic: bool,
}

/// The counters, attempt states and pending findings of a coverage pass.
#[derive(Debug, Default)]
pub struct Ledger {
    numbers: HashMap<(String, String), u32>,
    actions: HashMap<Attempt, Action>,
    counts: [usize; Outcome::COUNT],
    problems: Vec<String>,
}

impl Ledger {
    /// An empty ledger.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records that an attempt at `control` in `scenario` was discovered.
    pub fn begin(&mut self, control: &str, scenario: &str) -> u32 {
        let number = self.numbers.entry((control.to_owned(), scenario.to_owned())).or_default();
        *number = number.saturating_add(1);
        let number = *number;
        self.mark(control, scenario, number, Outcome::Discovered);
        number
    }

    /// Records an outcome for the specified attempt.
    pub fn mark(&mut self, control: &str, scenario: &str, attempt: u32, outcome: Outcome) {
        self.push(
            Attempt { control: control.to_owned(), scenario: scenario.to_owned(), number: attempt },
            outcome,
        );
    }

    fn push(&mut self, attempt: Attempt, outcome: Outcome) {
        let count = &mut self.counts[outcome.index()];
        *count = count.saturating_add(1);
        if outcome == Outcome::Discovered {
            self.actions.entry(attempt).or_default();
            return;
        }

        let Attempt { control, scenario, number } = &attempt;
        let named = || format!("{control:?} in scenario {scenario:?} attempt {number}");
        let Some(action) = self.actions.get_mut(&attempt) else {
            self.problems.push(format!("{} {} without a discovered control", outcome.label(), named()));
            return;
        };

        let problem = match outcome {
            Outcome::Activated if action.synthetic => {
                format!("a synthetic action of {} cannot record an activation", named())
            }
            Outcome::Activated => {
                action.activated = true;
                return;
            }
            Outcome::Synthetic => {
                action.synthetic = true;
                return;
            }
            Outcome::Verified if !action.activated && !action.synthetic => {
                format!("a verified effect of {} without an action", named())
            }
            Outcome::Failure => {
                let after = if action.activated { " after an activation of the control" } else { "" };
                format!("{control}{after} in scenario {scenario:?} (attempt {number})")
            }
            Outcome::Unverified => format!("the effect of {} was never checked", named()),
            Outcome::Discovered | Outcome::Verified => return,
        };
        self.problems.push(problem);
    }

    /// The five original counts as `(discovered, activated, verified, synthetic, failures)`.
    #[must_use]
    pub const fn counts(&self) -> (usize, usize, usize, usize, usize) {
        let [discovered, activated, verified, synthetic, failures, _] = self.counts;
        (discovered, activated, verified, synthetic, failures)
    }

    /// The count of each outcome of the scenarios' presses and calls, in coverage summary order.
    #[must_use]
    pub fn summary(&self) -> String {
        let [discovered, activated, verified, synthetic, failures, unchecked] = self.counts;
        format!(
            "presses and calls of the scenarios: discovered {discovered}, activated {activated}, verified {verified}, synthetic {synthetic}, failures {failures}, unchecked {unchecked}"
        )
    }

    /// Drains the findings recorded since the previous call.
    pub fn take_findings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }
}

static LEDGER: LazyLock<Mutex<Ledger>> = LazyLock::new(|| Mutex::new(Ledger::new()));

/// Locks the process-wide ledger (a poisoned lock is still usable: the records stay valid).
fn ledger() -> MutexGuard<'static, Ledger> {
    LEDGER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Begins an attempt at `control` in `scenario`: records the control as discovered and returns
/// the attempt to record its outcomes with.
#[must_use]
pub fn begin_attempt(control: &str, scenario: &str) -> Attempt {
    let number = ledger().begin(control, scenario);
    Attempt {
        control: control.to_owned(),
        scenario: scenario.to_owned(),
        number,
    }
}

/// Records `outcome` for attempt `attempt` of `control` in `scenario` in the process-wide ledger.
pub fn mark_attempt(control: &str, scenario: &str, attempt: u32, outcome: Outcome) {
    ledger().mark(control, scenario, attempt, outcome);
}

/// The five counts as `(discovered, activated, verified, synthetic, failures)`.
#[must_use]
pub fn counts() -> (usize, usize, usize, usize, usize) {
    ledger().counts()
}

/// The process-wide outcome counts as display text.
#[must_use]
pub fn summary() -> String {
    ledger().summary()
}

/// Drains the process-wide findings since the last call.
#[must_use]
pub fn take_findings() -> Vec<String> {
    ledger().take_findings()
}

/// Whether a table row runs in this pass.
///
/// A checked row asserts an effect, so an earlier hit on its key (another piece, a pre-marked
/// key) never skips it; a generated row only fills coverage, so it runs when nothing reached its
/// key yet.
#[must_use]
pub fn must_run(checked: bool, key: &str, reached: impl Fn(&str) -> bool) -> bool {
    checked || !reached(key)
}

/// How many rows each of two lists needs to be as long as the other.
#[must_use]
pub const fn rows_to_even(first: usize, second: usize) -> (usize, usize) {
    (second.saturating_sub(first), first.saturating_sub(second))
}

/// How the credit of a direct-invoke row ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowEnd {
    Verified,
    Reached,
    Failed,
}

/// A checked row has seen its effect; a generated one can only show that nothing broke.
#[must_use]
pub const fn row_end(checked: bool, passed: bool) -> RowEnd {
    if !passed {
        RowEnd::Failed
    } else if checked {
        RowEnd::Verified
    } else {
        RowEnd::Reached
    }
}

#[cfg(test)]
mod tests;
