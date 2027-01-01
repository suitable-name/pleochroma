//! A fault for the next exclusion write, before it changes the list of marks.

use super::fault_guard::{ArmedFault, OneShot};

/// Whether the next exclusion write fails (see [`fail_next_exclusion_write`]).
static FAIL_NEXT_WRITE: OneShot<()> = OneShot::new();

/// Makes the next write of planner exclusion marks fail, before it changes any mark.
///
/// The guard disarms a fault that no write reached and reports it.
pub fn fail_next_exclusion_write() -> ArmedFault {
    FAIL_NEXT_WRITE.arm((), "the failed write of the exclusion marks")
}

/// Consumes the fault armed by [`fail_next_exclusion_write`].
pub fn take_exclusion_write_fault() -> bool {
    FAIL_NEXT_WRITE.take_if(|()| true).is_some()
}
