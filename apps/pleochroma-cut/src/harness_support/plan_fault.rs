//! Faults the harness arms for the Rough Planner's next plan: one whose clock passes the Scan
//! Plan Time Limit as soon as the plan shows its first layouts, and one whose rows cannot be
//! formatted.

use super::fault_guard::{ArmedFault, OneShot};

/// Whether the next plan ends at its limit (see [`end_next_plan_at_the_limit`]).
static END_AT_LIMIT: OneShot<()> = OneShot::new();

/// Lets the next plan stop at its time limit right after its first layouts (a rough with a mesh
/// and a limit above 0).
pub fn end_next_plan_at_the_limit() -> ArmedFault {
    END_AT_LIMIT.arm((), "the plan that ends at its time limit")
}

/// Consumes the fault armed by [`end_next_plan_at_the_limit`].
pub fn take_plan_limit_fault() -> bool {
    END_AT_LIMIT.take_if(|()| true).is_some()
}

/// Whether the rows of the next plan cannot be formatted (see [`fail_next_plan_format`]).
static FORMAT_FAILS: OneShot<()> = OneShot::new();

/// Makes the rows of the next plan fail to format.
pub fn fail_next_plan_format() -> ArmedFault {
    FORMAT_FAILS.arm((), "the plan whose rows cannot be formatted")
}

/// Consumes the fault armed by [`fail_next_plan_format`].
pub fn take_plan_format_fault() -> bool {
    FORMAT_FAILS.take_if(|()| true).is_some()
}
