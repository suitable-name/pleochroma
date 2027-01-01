//! Disjoint outcomes for the attempted design population of each validation report.

use std::{collections::BTreeMap, fmt::Write as _};

use pleochroma::observation::{ObservationReason, ObservationStatus};

use crate::types::DesignResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    ParseFailed,
    Panicked,
    Invalid(ObservationReason),
    Cancelled(ObservationReason),
    NoRequestedTiers,
    Unavailable(ObservationReason),
    Estimated(ObservationReason),
    FullySolved,
}

fn outcome(result: &DesignResult) -> Outcome {
    if result.panicked {
        return Outcome::Panicked;
    }
    if !result.parse_ok {
        return Outcome::ParseFailed;
    }
    let score = result.worst_err;
    if score.value.is_some_and(|value| !value.is_finite()) {
        return Outcome::Invalid(ObservationReason::NonFinite);
    }
    match score.coverage.status {
        ObservationStatus::Measured if score.measured_value().is_some() => Outcome::FullySolved,
        ObservationStatus::Measured | ObservationStatus::Estimated(_) if score.value.is_none() => {
            Outcome::Invalid(ObservationReason::InvalidInput)
        }
        ObservationStatus::Failed(reason) => Outcome::Invalid(reason),
        ObservationStatus::Cancelled(reason) => Outcome::Cancelled(reason),
        ObservationStatus::Unavailable(ObservationReason::NoGeometry) => {
            Outcome::Invalid(ObservationReason::NoGeometry)
        }
        ObservationStatus::Unavailable(_) if score.coverage.expected_samples == 0 => {
            Outcome::NoRequestedTiers
        }
        ObservationStatus::Unavailable(reason) => Outcome::Unavailable(reason),
        ObservationStatus::Estimated(reason) => Outcome::Estimated(reason),
        ObservationStatus::Measured => Outcome::Invalid(ObservationReason::InvalidInput),
    }
}

pub fn is_fully_solved(result: &DesignResult) -> bool {
    outcome(result) == Outcome::FullySolved
}

pub fn design_coverage_report(results: &[DesignResult]) -> String {
    let mut invalid = 0;
    let mut cancelled = 0;
    let mut no_requested = 0;
    let mut unavailable = 0;
    let mut estimated = 0;
    let mut fully_solved = 0;
    let mut reasons = BTreeMap::<String, usize>::new();
    let mut tier_reasons = BTreeMap::<String, usize>::new();
    for result in results {
        for tier in &result.tier_results {
            let status = tier.rel_err.coverage.status;
            if status != ObservationStatus::Measured {
                *tier_reasons.entry(format!("{status:?}")).or_default() += 1;
            }
        }
        let reason = match outcome(result) {
            Outcome::ParseFailed => {
                invalid += 1;
                "invalid (parse failed)".into()
            }
            Outcome::Panicked => {
                invalid += 1;
                "invalid (solver panicked)".into()
            }
            Outcome::Invalid(reason) => {
                invalid += 1;
                format!("invalid ({reason:?})")
            }
            Outcome::Cancelled(reason) => {
                cancelled += 1;
                format!("cancelled ({reason:?})")
            }
            Outcome::NoRequestedTiers => {
                no_requested += 1;
                continue;
            }
            Outcome::Unavailable(reason) => {
                unavailable += 1;
                format!("unavailable ({reason:?})")
            }
            Outcome::Estimated(reason) => {
                estimated += 1;
                format!("estimated ({reason:?})")
            }
            Outcome::FullySolved => {
                fully_solved += 1;
                continue;
            }
        };
        *reasons.entry(reason).or_default() += 1;
    }
    let attempted = results.len();
    let classified = invalid + cancelled + no_requested + unavailable + estimated + fully_solved;
    let mut report = format!(
        "  attempted: {attempted}, classified: {classified}\n  invalid: {invalid}, cancelled: {cancelled}, \
         no requested tiers: {no_requested}, unavailable: {unavailable}, \
         estimated: {estimated}, fully solved: {fully_solved}\n"
    );
    for (reason, count) in reasons {
        writeln!(report, "    {reason}: {count}").expect("writing to a string cannot fail");
    }
    if !tier_reasons.is_empty() {
        writeln!(report, "  Tier observation reasons:").expect("writing to a string cannot fail");
        for (reason, count) in tier_reasons {
            writeln!(report, "    {reason}: {count}").expect("writing to a string cannot fail");
        }
    }
    report
}
