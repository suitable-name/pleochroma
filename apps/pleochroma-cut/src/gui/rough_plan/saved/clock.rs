//! The desktop's clock for saved plans: Unix seconds from the system time.
//!
//! The saved-plan format in `pleochroma_cut_core::rough_plan::saved` never reads the clock;
//! every date, stamp and default name takes its time from the caller. This is the desktop's
//! source for those seconds.

use std::time::{SystemTime, UNIX_EPOCH};

/// The current time as Unix seconds (0 if the clock is before the epoch).
#[must_use]
pub fn current_unix_time() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0))
}
