//! The runs behind the compare window's metrics strip.
//!
//! The figures, the state of a tilt run and of a pattern rating and the text the strip shows
//! are the editor crate's (`compare_view::strip::SessionMetrics`). The desktop measures the
//! table-up figures on the solve's worker thread, right after the session is built
//! (`super::host`), and runs the two long traces on threads of their own: the tilt average
//! ([`tilt_run`]) and "Rate the Pattern" ([`pattern_run`]). Both start by themselves as soon as
//! the strip is shown, both end with the session, and `super::host` takes their answers on the
//! UI thread.

mod pattern_run;
mod tilt_run;

// What `super::host` names: the two runs and the progress the tilt run posts.
pub(super) use pattern_run::run_pattern;
pub(super) use tilt_run::{TiltReport, run_tilt};

#[cfg(test)]
mod tests;
