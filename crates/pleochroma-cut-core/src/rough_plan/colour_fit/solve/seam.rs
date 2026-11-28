//! Test-only seams of the final fit of `fit_colour` (the CM-13 measurement, `tests::timing_cm13p`).
//!
//! Everything here is read and written on the thread that calls `fit_colour`: the final fit, the
//! warm start decision and the cold check of `fit_records_with` run on that thread (only the
//! starts of a multi-start and the pixel passes fan out to workers, and none of them reads these
//! cells), so thread-local cells reach every place that needs them. A non-test build has no
//! such module.

use std::{cell::Cell, time::Duration};

thread_local! {
    /// Whether the final fit of `fit_colour` ignores the warm start (the behavior before CM-13).
    static COLD_FINAL_FIT: Cell<bool> = const { Cell::new(false) };
    /// The warm fits that were followed by a cold fit (not converged, or failed).
    static FALLBACKS: Cell<usize> = const { Cell::new(0) };
    /// The time spent in `fit_from_start` (every model of the final fit, with a cold check).
    static FIT_TIME: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    /// The time spent in the final `fit_records_with` call of `fit_colour`.
    static STAGE_TIME: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// What the cells hold, read and cleared by [`take_counters`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Counters {
    /// The warm fits that fell back to a cold check.
    pub fallbacks: usize,
    /// The time of the model fits of `fit_records_with` (all models, with the cold checks).
    pub fit_time: Duration,
    /// The time of the whole final `fit_records_with` call of `fit_colour`.
    pub stage_time: Duration,
}

/// Makes the final fit of `fit_colour` on this thread start cold (`true`) or as built (`false`).
pub(super) fn set_cold_final_fit(cold: bool) {
    COLD_FINAL_FIT.with(|flag| flag.set(cold));
}

/// Whether the final fit of `fit_colour` on this thread must start cold.
pub(super) fn cold_final_fit() -> bool {
    COLD_FINAL_FIT.with(Cell::get)
}

/// Counts one warm fit that was followed by a cold fit.
pub(super) fn count_fallback() {
    FALLBACKS.with(|count| count.set(count.get() + 1));
}

/// Adds the time of one `fit_from_start` call.
pub(super) fn add_fit_time(elapsed: Duration) {
    FIT_TIME.with(|time| time.set(time.get() + elapsed));
}

/// Adds the time of the final `fit_records_with` call of `fit_colour`.
pub(super) fn add_stage_time(elapsed: Duration) {
    STAGE_TIME.with(|time| time.set(time.get() + elapsed));
}

/// Reads the counters of this thread and sets them back to zero.
pub(super) fn take_counters() -> Counters {
    Counters {
        fallbacks: FALLBACKS.with(|count| count.replace(0)),
        fit_time: FIT_TIME.with(|time| time.replace(Duration::ZERO)),
        stage_time: STAGE_TIME.with(|time| time.replace(Duration::ZERO)),
    }
}
