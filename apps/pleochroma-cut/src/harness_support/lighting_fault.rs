//! A fault the UI harness arms for the next write of a design's own lighting: the write fails
//! once, so the harness can see what the tab does afterwards.

use super::fault_guard::{ArmedFault, OneShot};

/// The armed failure of a lighting write.
static LIGHTING_WRITE: OneShot<()> = OneShot::new();

/// Makes the next write (or removal) of a design's lighting fail once.
pub fn fail_next_design_lighting_write() -> ArmedFault {
    LIGHTING_WRITE.arm((), "the failed write of a design's lighting")
}

/// Consumes the fault armed by [`fail_next_design_lighting_write`].
pub fn take_design_lighting_write_fault() -> bool {
    LIGHTING_WRITE.take_if(|()| true).is_some()
}
