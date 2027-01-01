//! Wording and coverage for the observations used by Design Paths.

use pleochroma::observation::{ObservationReason, ObservationStatus};
use pleochroma_cut_core::explore::{ExploreResult, FinalistObservationBatch, ScoredOn};
use std::collections::BTreeMap;

/// Whether the run has a complete baseline suitable for displaying figures and paths.
#[must_use]
pub fn has_measured_base(result: &ExploreResult) -> bool {
    result.observations.base == ObservationStatus::Measured
}

/// Whether the run ended because its caller stopped it before the base was measured.
#[must_use]
pub const fn was_cancelled(status: ObservationStatus) -> bool {
    matches!(
        status,
        ObservationStatus::Cancelled(ObservationReason::CallerStopped)
    )
}

/// Describes the observation status and the reason it is incomplete.
#[must_use]
pub fn observation_status_text(status: ObservationStatus) -> String {
    let (label, reason) = match status {
        ObservationStatus::Measured => return "measured".to_owned(),
        ObservationStatus::Estimated(reason) => ("estimated", reason),
        ObservationStatus::Unavailable(reason) => ("unavailable", reason),
        ObservationStatus::Cancelled(reason) => ("cancelled", reason),
        ObservationStatus::Failed(reason) => ("failed", reason),
    };
    let detail = match reason {
        ObservationReason::NoGeometry => "no usable geometry",
        ObservationReason::NoHits => "no samples hit the stone",
        ObservationReason::NotRequested => "measurement was not requested",
        ObservationReason::CallerStopped => "the run was stopped",
        ObservationReason::PartialCoverage => "some required samples were missing",
        ObservationReason::NoSamples => "no valid samples",
        ObservationReason::NonFinite => "a value was non-finite",
        ObservationReason::InvalidInput => "a required observation was invalid",
        ObservationReason::FitFallback => "a geometric fit supplied the value",
        ObservationReason::MissingReference => "a required reference was missing",
        ObservationReason::SolverFailed => "the solver could not produce a usable result",
        ObservationReason::ScorerUnavailable => "the scorer was unavailable",
    };
    format!("{label} ({detail})")
}

/// A sentence explaining a baseline that could not be rated.
#[must_use]
pub fn base_observation_notice(status: ObservationStatus) -> String {
    format!("Base observation {}.", observation_status_text(status))
}

/// Whether at least one finalist scoring attempt had incomplete coverage.
#[must_use]
pub fn has_incomplete_finalists(result: &ExploreResult) -> bool {
    result
        .observations
        .finalist_batches
        .iter()
        .flat_map(|batch| &batch.statuses)
        .any(|&status| status != ObservationStatus::Measured)
}

/// Whether every part of the run was evaluated.
///
/// Only then may the same request be answered with this result again. A run stopped early or
/// with a finalist whose scoring had incomplete coverage is shown, never reused.
#[must_use]
pub fn is_complete_run(result: &ExploreResult) -> bool {
    !result.stopped_early && !has_incomplete_finalists(result)
}

/// Whether an answer tells the lessons the run finished: paths found, none found, or a stop with
/// some found. A stop before any path was found does not.
#[must_use]
pub const fn announces_finished(result: &ExploreResult) -> bool {
    !result.paths.is_empty() || !result.stopped_early
}

/// The measured denominator and counts by reason for one scoring pass, including fallback passes.
#[must_use]
pub fn finalist_coverage_text(batch: &FinalistObservationBatch) -> String {
    let scored_on = match &batch.scored_on {
        ScoredOn::ThisComputer => "this computer".to_owned(),
        ScoredOn::Worker(name) => format!("render server {name}"),
    };
    let mut measured = 0;
    let mut incomplete = BTreeMap::new();
    for &status in &batch.statuses {
        if status == ObservationStatus::Measured {
            measured += 1;
        } else {
            *incomplete
                .entry(observation_status_text(status))
                .or_insert(0) += 1;
        }
    }
    let step = batch.step;
    let expected = batch.statuses.len();
    let mut line =
        format!("Step {step} on {scored_on} measured {measured} of {expected} finalists.");
    for (status, count) in incomplete {
        use std::fmt::Write as _;
        let _ = write!(line, " {count} {status}.");
    }
    line
}
