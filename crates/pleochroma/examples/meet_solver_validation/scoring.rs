//! Scoring and name-resolution classification shared by both solving strategies
//! (real-mast bootstrap and ratio-anchored): scores a solved design's meet-derived
//! tiers against the schedule's own recorded masts, and classifies each tier's
//! named-meet resolution via the solver's own resolver.

use pleochroma::{
    geometry::{
        meet_solver::{
            MeetTierInput, NamedFallback, SolveControl, SolveError, SolveStrategy, SolvedTier,
            SolvedTierFacts, VerifiedSolveReport, solve_meet_points_verified_with_facts,
            solve_meet_points_with_facts,
        },
        stone_metrics::ExternalProportions,
    },
    observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus},
};
use pleochroma_formats::asc;

use crate::types::{ConstraintKind, DesignResult, TierResult};

pub type SolvedWithFacts = (Vec<SolvedTier>, Vec<SolvedTierFacts>);

/// Solves once and returns each solved tier's facts or the original refusal.
pub fn solve_plain(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
) -> Result<SolvedWithFacts, SolveError> {
    solve_meet_points_with_facts(gear_teeth_abs, tiers, &SolveControl::default())
}

/// Solves with external verification, keeping any refusal distinct from a result.
pub fn solve_verified(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
    targets: &ExternalProportions,
    adjustable_anchors: &[usize],
) -> Result<(SolvedWithFacts, VerifiedSolveReport), SolveError> {
    solve_meet_points_verified_with_facts(
        gear_teeth_abs,
        tiers,
        targets,
        adjustable_anchors,
        &SolveControl::default(),
    )
    .map(|(solved, facts, report)| ((solved, facts), report))
}

/// The one-letter code the fallback-cause table prints for `fallback`: `u` for references that
/// had not settled, `n` for no incident level, a space for no fallback.
const fn fallback_code(fallback: Option<NamedFallback>) -> char {
    match fallback {
        Some(NamedFallback::RefsNotSettled) => 'u',
        Some(NamedFallback::NoIncidentLevel) => 'n',
        None => ' ',
    }
}

fn relative_error(
    tier: Option<&SolvedTier>,
    real: f64,
    refused: Option<SolveError>,
) -> Observation<f64> {
    let absent = |status| Observation::new(None, ObservationCoverage::new(status, 0, 1));
    let Some(tier) = tier else {
        return absent(match refused {
            Some(SolveError::Cancelled) => {
                ObservationStatus::Cancelled(ObservationReason::CallerStopped)
            }
            Some(SolveError::NonFiniteInput { .. }) => {
                ObservationStatus::Failed(ObservationReason::NonFinite)
            }
            Some(SolveError::TooManyPlanes { .. }) => {
                ObservationStatus::Failed(ObservationReason::SolverFailed)
            }
            Some(SolveError::InvalidGear { .. }) => {
                ObservationStatus::Failed(ObservationReason::InvalidInput)
            }
            None => ObservationStatus::Unavailable(ObservationReason::NoSamples),
        });
    };
    let mast = tier.mast_observation();
    let Some(value) = mast.value else {
        return absent(mast.coverage.status);
    };
    if !real.is_finite() {
        return absent(ObservationStatus::Failed(ObservationReason::NonFinite));
    }
    if real < 1e-6 {
        return Observation::unavailable(ObservationReason::MissingReference, 1);
    }
    let error = (value - real).abs() / real;
    if !error.is_finite() {
        return absent(ObservationStatus::Failed(ObservationReason::NonFinite));
    }
    Observation::new(Some(error), mast.coverage)
}

const fn absence_priority(status: ObservationStatus) -> (u8, u8) {
    match status {
        ObservationStatus::Measured => (0, 0),
        ObservationStatus::Unavailable(reason) => (1, reason as u8),
        ObservationStatus::Estimated(reason) => (2, reason as u8),
        ObservationStatus::Cancelled(reason) => (3, reason as u8),
        ObservationStatus::Failed(reason) => (4, reason as u8),
    }
}

fn worst_tier(tiers: &[TierResult]) -> Observation<f64> {
    let mut valid = 0;
    let mut worst = None;
    let mut missing = None;
    for tier in tiers {
        let status = if tier.rel_err.value.is_some_and(|error| !error.is_finite()) {
            ObservationStatus::Failed(ObservationReason::NonFinite)
        } else {
            tier.rel_err.coverage.status
        };
        if let Some(error) = tier.rel_err.measured_value() {
            worst = Some(worst.map_or(error, |held: f64| held.max(error)));
            valid += 1;
        } else if matches!(status, ObservationStatus::Estimated(_))
            && let Some(error) = tier.rel_err.value
        {
            worst = Some(worst.map_or(error, |held: f64| held.max(error)));
        }
        if status != ObservationStatus::Measured
            && missing.is_none_or(|current| absence_priority(current) < absence_priority(status))
        {
            missing = Some(status);
        }
    }
    let missing = missing.unwrap_or(ObservationStatus::Unavailable(ObservationReason::NoSamples));
    let status = if valid > 0 && valid == tiers.len() {
        ObservationStatus::Measured
    } else if worst.is_some() {
        let reason = match missing {
            ObservationStatus::Estimated(reason) if valid == 0 => reason,
            _ => ObservationReason::PartialCoverage,
        };
        ObservationStatus::Estimated(reason)
    } else {
        missing
    };
    Observation::new(worst, ObservationCoverage::new(status, valid, tiers.len()))
}

/// Scores requested meet-derived tiers against recorded masts, keeping unavailable
/// comparisons in the denominator. Given anchors are outside that population.
pub fn score_solved_tiers(
    schedule: &asc::AscSchedule,
    (solved, facts): (&[SolvedTier], &[SolvedTierFacts]),
    original_kinds: &[ConstraintKind],
    named_resolution: &[Option<bool>],
    is_given: impl Fn(usize) -> bool,
    out: &mut DesignResult,
) {
    for (i, tier) in schedule.tiers.iter().enumerate() {
        if is_given(i) {
            continue;
        }
        let solved = solved.get(i);
        let facts = facts.get(i);
        out.tier_results.push(TierResult {
            strategy: solved.map_or(SolveStrategy::Failed, |tier| tier.strategy),
            rel_err: relative_error(solved, tier.mast.abs(), out.solve_error),
            kind: original_kinds[i],
            named_resolved: named_resolution[i],
            used_named: facts.is_some_and(|facts| facts.used_named),
            fallback_cause: fallback_code(facts.and_then(|facts| facts.named_fallback)),
        });
    }
    out.worst_err = worst_tier(&out.tier_results);
}

/// Classifies each tier's name resolution via the *same* [`MeetNameResolver`] the
/// solver itself uses at solve time (no mirrored logic to drift out of sync).
/// `tiers` must be in the same state (post scale-reference bootstrap) passed to
/// `solve_meet_points`; `original_names` supplies each tier's stated name list
/// from *before* that bootstrap could have overwritten a `MeetNamed` tier 0's
/// constraint.
///
/// Returns `None` for any tier that wasn't originally `MeetNamed`; `Some(true)`
/// iff the stated list fully resolved (every token resolved to a tier or was a
/// recognized non-facet word, and at least one token actually named a tier --
/// see [`pleochroma::geometry::meet_solver::ResolvedNames::fully`]).
pub fn classify_named_resolution(
    tiers: &[pleochroma::geometry::meet_solver::MeetTierInput],
    original_names: &[Option<Vec<String>>],
) -> Vec<Option<bool>> {
    let resolver = pleochroma::geometry::meet_solver::MeetNameResolver::new(tiers);
    original_names
        .iter()
        .map(|names| {
            names
                .as_ref()
                .map(|names| resolver.resolve_names(names).fully)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cause letters of the fallback-cause table come from the solver's facts.
    #[test]
    fn fallback_code_maps_each_cause_to_its_letter() {
        assert_eq!(fallback_code(Some(NamedFallback::RefsNotSettled)), 'u');
        assert_eq!(fallback_code(Some(NamedFallback::NoIncidentLevel)), 'n');
        assert_eq!(fallback_code(None), ' ');
    }

    /// The scoring reads `used_named` and the fallback cause from the facts, never from
    /// the prose: a `detail` that says nothing about named references changes neither.
    #[test]
    fn scoring_takes_named_use_and_fallback_cause_from_the_facts_not_the_detail() {
        let schedule = asc::parse_asc("g 96 0.0\ny 8 y\nI 1.54\na -90.00 1.0 0\n")
            .expect("one-tier schedule parses");
        let real = schedule.tiers[0].mast.abs();
        assert!(real >= 1e-6, "the fixture tier must be scorable");
        let solved = [SolvedTier {
            mast: real * 1.1,
            strategy: SolveStrategy::LeastSquaresFallback,
            detail: "misleading prose".to_string(),
        }];
        let facts = [SolvedTierFacts {
            used_named: true,
            named_fallback: Some(NamedFallback::RefsNotSettled),
            ..SolvedTierFacts::default()
        }];
        let mut out = DesignResult::default();
        score_solved_tiers(
            &schedule,
            (&solved, &facts),
            &[ConstraintKind::MeetNamed],
            &[Some(true)],
            |_| false,
            &mut out,
        );
        assert_eq!(out.tier_results.len(), 1);
        assert!(out.tier_results[0].used_named);
        assert_eq!(out.tier_results[0].fallback_cause, 'u');
        assert_eq!(
            out.worst_err.coverage,
            ObservationCoverage::new(
                ObservationStatus::Estimated(ObservationReason::FitFallback),
                0,
                1
            ),
        );
        assert!(out.worst_err.measured_value().is_none());
    }

    fn solved_tier(mast: f64) -> SolvedTier {
        SolvedTier {
            mast,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        }
    }

    /// Scores the four-tier fixture with the given solved masts; tier 0 is the given anchor.
    fn score_four(solved_masts: [f64; 4], is_given: impl Fn(usize) -> bool) -> DesignResult {
        let schedule = asc::parse_asc(
            "g 96 0.0\ny 8 y\nI 1.54\na 80.0 1.0 0\na 60.0 2.0 0\na 40.0 0.0 0\na 20.0 4.0 0\n",
        )
        .expect("four-tier schedule parses");
        assert_eq!(schedule.tiers.len(), 4);
        let recorded: Vec<f64> = schedule.tiers.iter().map(|tier| tier.mast.abs()).collect();
        assert_eq!(recorded[0], 1.0);
        assert_eq!(recorded[1], 2.0);
        assert!(recorded[2] < 1e-6);
        assert_eq!(recorded[3], 4.0);
        let solved = solved_masts.map(solved_tier);
        let facts: [SolvedTierFacts; 4] = std::array::from_fn(|_| SolvedTierFacts::default());
        let kinds = [
            ConstraintKind::ScaleReference,
            ConstraintKind::MeetExisting,
            ConstraintKind::MeetExisting,
            ConstraintKind::MeetNamed,
        ];
        let named_resolution = [None, None, None, Some(false)];
        let mut out = DesignResult::default();
        score_solved_tiers(
            &schedule,
            (&solved, &facts),
            &kinds,
            &named_resolution,
            is_given,
            &mut out,
        );
        out
    }

    /// A tier that was given to the solver (an anchor) and a tier with a near-zero
    /// recorded mast are left out of the score; the worst error is the largest relative error of
    /// the scored tiers.
    #[test]
    fn anchors_are_excluded_and_near_zero_reference_counts_as_unavailable() {
        let out = score_four([1.1, 2.5, 7.0, 2.0], |i| i == 0);
        assert_eq!(out.tier_results.len(), 3);
        assert_eq!(
            out.tier_results[1].rel_err,
            Observation::unavailable(ObservationReason::MissingReference, 1)
        );
        assert_eq!(
            out.worst_err.coverage,
            ObservationCoverage::new(
                ObservationStatus::Estimated(ObservationReason::PartialCoverage),
                2,
                3,
            )
        );
        assert!(out.worst_err.measured_value().is_none());
        assert!((out.tier_results[0].rel_err.value.expect("measured error") - 0.25).abs() < 1e-12);
        assert_eq!(out.tier_results[0].kind, ConstraintKind::MeetExisting);
        assert_eq!(out.tier_results[0].named_resolved, None);
        assert_eq!(out.tier_results[0].fallback_cause, ' ');
        assert!((out.tier_results[2].rel_err.value.expect("measured error") - 0.5).abs() < 1e-12);
        assert_eq!(out.tier_results[2].kind, ConstraintKind::MeetNamed);
        assert_eq!(out.tier_results[2].named_resolved, Some(false));
        let worst = out.worst_err.value.expect("two tiers were scored");
        assert!((worst - 0.5).abs() < 1e-12);

        let out = score_four([1.1, 3.0, 7.0, 4.4], |i| i == 0);
        assert!((out.tier_results[0].rel_err.value.expect("measured error") - 0.5).abs() < 1e-12);
        assert!((out.tier_results[2].rel_err.value.expect("measured error") - 0.1).abs() < 1e-12);
        let worst = out.worst_err.value.expect("two tiers were scored");
        assert!((worst - 0.5).abs() < 1e-12);

        let out = score_four([1.1, 2.5, 7.0, 2.0], |_| true);
        assert!(out.tier_results.is_empty());
        assert!(out.worst_err.value.is_none());
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    #[test]
    fn mixed_tier_absences_have_the_same_summary_in_both_orders() {
        let tier = |status, value| TierResult {
            strategy: SolveStrategy::LeastSquaresFallback,
            rel_err: Observation::new(value, ObservationCoverage::new(status, 0, 1)),
            kind: ConstraintKind::MeetExisting,
            named_resolved: None,
            used_named: false,
            fallback_cause: ' ',
        };
        let mut tiers = [
            tier(
                ObservationStatus::Unavailable(ObservationReason::MissingReference),
                None,
            ),
            tier(
                ObservationStatus::Estimated(ObservationReason::FitFallback),
                Some(0.25),
            ),
            tier(
                ObservationStatus::Failed(ObservationReason::NonFinite),
                None,
            ),
        ];
        let wanted = worst_tier(&tiers);
        tiers.reverse();
        assert_eq!(worst_tier(&tiers), wanted);
        assert_eq!(
            wanted.coverage.status,
            ObservationStatus::Estimated(ObservationReason::PartialCoverage)
        );
        assert!(wanted.measured_value().is_none());

        let mut missing = [tiers[0].clone(), tiers[2].clone()];
        let wanted = worst_tier(&missing);
        missing.reverse();
        assert_eq!(worst_tier(&missing), wanted);
        assert_eq!(
            wanted.coverage.status,
            ObservationStatus::Failed(ObservationReason::NonFinite)
        );
    }

    #[test]
    fn score_zero_round_trips_and_failed_or_declined_tiers_never_pass() {
        let exact = SolvedTier {
            mast: 1.0,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        };
        let observed = relative_error(Some(&exact), 1.0, None);
        assert_eq!(
            observed.coverage,
            ObservationCoverage::new(ObservationStatus::Measured, 1, 1)
        );
        assert_eq!(
            observed.measured_value().map(f64::to_bits),
            Some(0.0_f64.to_bits())
        );
        let failed = SolvedTier {
            strategy: SolveStrategy::Failed,
            ..exact.clone()
        };
        let nonfinite = SolvedTier {
            mast: f64::NAN,
            ..exact
        };
        for (observation, status, reason) in [
            (observed, "measured", None),
            (
                relative_error(Some(&failed), 1.0, None),
                "failed",
                Some("solver_failed"),
            ),
            (
                relative_error(Some(&nonfinite), 1.0, None),
                "failed",
                Some("non_finite"),
            ),
            (
                relative_error(None, 1.0, Some(SolveError::Cancelled)),
                "cancelled",
                Some("caller_stopped"),
            ),
            (
                relative_error(None, 1.0, None),
                "unavailable",
                Some("no_samples"),
            ),
        ] {
            let encoded = toml::to_string(&observation).expect("serializes");
            let payload: toml::Value = toml::from_str(&encoded).expect("valid TOML");
            assert_eq!(
                payload.get("status").and_then(toml::Value::as_str),
                Some(status)
            );
            assert_eq!(payload.get("reason").and_then(toml::Value::as_str), reason);
            let decoded: Observation<f64> = toml::from_str(&encoded).expect("decodes");
            assert_eq!(decoded, observation);
            assert_eq!(
                decoded.coverage.valid_samples,
                usize::from(status == "measured")
            );
            assert_eq!(decoded.coverage.expected_samples, 1);
        }
    }
}
