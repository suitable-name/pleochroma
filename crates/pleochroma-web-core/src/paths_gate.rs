//! When the browser's Design Paths view may start a job.
//!
//! A Paths run adds and removes tiers, so it asks for no free angle: it needs an open design
//! and an analysis Worker that no other job holds. Whether the design solves is answered by the
//! run itself.

use crate::jobs::{self, JobKey};

pub use pleochroma_editor::trials::NO_DESIGN_TEXT;

/// Why a Design Paths job may not start now; empty when it may.
///
/// `own_run`: Paths itself is looking or running (its buttons show that themselves). `holder`: the job that
/// holds the analysis Worker. `can_rate`: a design with at least one flat tier is open. Whether the design
/// solves is not asked here: the run answers that.
#[must_use]
pub fn explore_refusal(own_run: bool, holder: Option<JobKey>, can_rate: bool) -> String {
    if own_run {
        return String::new();
    }
    if let Some(holder) = holder.filter(|holder| *holder != JobKey::Paths) {
        let sentence = jobs::refusal(holder);
        if !sentence.is_empty() {
            return sentence;
        }
    }
    if can_rate {
        String::new()
    } else {
        NO_DESIGN_TEXT.to_owned()
    }
}

/// Whether a design with `flat_tiers` flat tiers can be rated.
///
/// `None` means that the page's state is held at this moment, and then the run answers.
#[must_use]
pub const fn can_rate(flat_tiers: Option<usize>) -> bool {
    !matches!(flat_tiers, Some(0))
}

#[cfg(test)]
mod tests {
    use super::{can_rate, explore_refusal};
    use crate::jobs::JobKey;

    /// One row of the table of [`explore_refusal`].
    struct Row {
        own_run: bool,
        holder: Option<JobKey>,
        can_rate: bool,
        text: &'static str,
    }

    const fn row(
        own_run: bool,
        holder: Option<JobKey>,
        can_rate: bool,
        text: &'static str,
    ) -> Row {
        Row {
            own_run,
            holder,
            can_rate,
            text,
        }
    }

    #[test]
    fn paths_can_start_unless_a_job_holds_the_worker_or_no_design_is_open() {
        const NONE: &str = "Open or create a design first.";
        const SWEEP: &str = "Disabled while Angle Sweep is running.";
        for Row {
            own_run,
            holder,
            can_rate,
            text,
        } in [
            row(false, None, true, ""),
            row(false, None, false, NONE),
            row(false, Some(JobKey::AngleSweep), true, SWEEP),
            row(false, Some(JobKey::AngleSweep), false, SWEEP),
            row(false, Some(JobKey::Paths), true, ""),
            row(false, Some(JobKey::Pattern), true, ""),
            row(true, Some(JobKey::AngleSweep), false, ""),
        ] {
            assert_eq!(
                explore_refusal(own_run, holder, can_rate),
                text,
                "{own_run} {holder:?} {can_rate}"
            );
        }
        assert!(can_rate(None));
        assert!(!can_rate(Some(0)));
        assert!(can_rate(Some(1)));
    }
}
