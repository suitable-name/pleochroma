//! The cancellation source of the guide prepass.
//!
//! The public entry points take an `&AtomicBool`; the row workers poll it through this
//! trait so a test can inject a source that raises itself after a fixed number of polls
//! (a mid-run cancel without threads or timing).

use std::sync::atomic::{AtomicBool, Ordering};

/// Something the row workers poll, once per row, to learn whether the run was abandoned.
pub(super) trait CancelSource: Sync {
    /// `true` once the run must stop and its output be discarded.
    fn is_cancelled(&self) -> bool;
}

impl CancelSource for AtomicBool {
    fn is_cancelled(&self) -> bool {
        self.load(Ordering::Relaxed)
    }
}
