//! Turns a finished [`PipelineResult`] into caller-facing output: per-tier
//! [`SolvedTier`] reports ([`SolveContext::to_solved`]) and the external
//! verification score against printed proportions
//! ([`SolveContext::config_score`]).

use glam::DVec3;

use super::{
    super::{
        ConstructiveCause, SolveControl, SolveError, SolveStrategy, SolvedTier, SolvedTierFacts,
        verify::VerificationScore,
    },
    context::SolveContext,
    pipeline::{MIN_NORMALIZED_MAST, Origin, PipelineResult, SCALE_ROUND_TRIP_REL_TOL},
};
use crate::{
    geometry::stone_metrics::{ExternalProportions, measure_solid},
    observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus},
};

impl SolveContext<'_> {
    /// Maps one pipeline run's raw result to the per-tier [`SolvedTier`] reports.
    pub(in crate::geometry::meet_solver) fn to_solved(
        &self,
        result: &PipelineResult,
    ) -> Vec<SolvedTier> {
        let variant = "file-order";
        let refine_sweeps = result.refine_sweeps;
        let conv = if result.converged {
            "converged"
        } else {
            "sweep cap"
        };
        // `result.mast` is in `run_pipeline`'s normalised (order-1)
        // units (see `SolveContext::scale_norm`'s doc comment); this is the
        // one place that scales every solved mast back to the design's real
        // absolute units before it reaches a caller. A bit-exact no-op when
        // `scale_norm == 1.0`.
        (0..self.tiers.len())
            .map(|i| {
                let Some(mast) = self.physical_mast(result, i) else {
                    return SolvedTier {
                        mast: 0.0,
                        strategy: SolveStrategy::Failed,
                        detail: "mast is outside the representable scale of this design".to_owned(),
                    };
                };
                let pick_str = result.last_pick[i].map_or_else(
                    || "no vertex pick".to_string(),
                    |(li, nl)| format!("level {li} of {nl}"),
                );
                let mut solved = match result.origin[i] {
                    Origin::ConstructivePicked => SolvedTier {
                        mast,
                        strategy: SolveStrategy::DependencyOrder,
                        detail: self.picked_corner_detail(i),
                    },
                    Origin::Anchor => SolvedTier::given(mast),
                    Origin::ConstructiveNamed => SolvedTier {
                        mast,
                        strategy: SolveStrategy::DependencyOrder,
                        detail: format!(
                            "constructive named vertex incidence ({variant} pipeline), then \
                             {pick_str} after {refine_sweeps} refinement sweep(s) ({conv})"
                        ),
                    },
                    Origin::ConstructiveRank1 => SolvedTier {
                        mast,
                        strategy: SolveStrategy::DependencyOrder,
                        detail: {
                            let cause = result.named_cause[i].map_or_else(String::new, |c| {
                                format!(" [named fallback: {}]", c.describe())
                            });
                            format!(
                                "constructive vertex incidence ({variant} pipeline, rank-1 \
                                 prior{cause}), then {pick_str} after {refine_sweeps} refinement \
                                 sweep(s) ({conv})"
                            )
                        },
                    },
                    Origin::Refined => SolvedTier {
                        mast,
                        strategy: SolveStrategy::JointGroup,
                        detail: format!(
                            "mutually-dependent remainder settled by nearest-level refinement \
                            ({variant} pipeline): {pick_str} after {refine_sweeps} sweep(s) ({conv})"
                        ),
                    },
                    Origin::Estimated => SolvedTier {
                        mast,
                        strategy: SolveStrategy::LeastSquaresFallback,
                        detail: "no usable candidate vertex; mast is the per-block \
                                 a*cos(theta)+b*sin(theta) estimate"
                            .to_string(),
                    },
                    Origin::Unset => SolvedTier {
                        mast: 0.0,
                        strategy: SolveStrategy::Failed,
                        detail: "no usable vertex or supported mast estimate".to_string(),
                    },
                };
                if result.origin[i] != Origin::ConstructivePicked
                    && let Some(cause) = result.pick_cause[i]
                {
                    solved.detail.push_str(" (picked corner not usable: ");
                    solved.detail.push_str(cause);
                    solved.detail.push(')');
                }
                solved
            })
            .collect()
    }

    pub(super) fn physical_mast(&self, result: &PipelineResult, i: usize) -> Option<f64> {
        if let Some(anchor) = result.anchors[i] {
            return anchor.is_finite().then_some(anchor);
        }
        let normalized = result.mast[i];
        let mast = normalized * self.scale_norm;
        let round_trip = mast / self.scale_norm;
        let relative_error =
            (round_trip - normalized).abs() / normalized.abs().max(MIN_NORMALIZED_MAST);
        (!result.invalid_anchor_scale
            && mast.is_finite()
            && (mast != 0.0 || normalized == 0.0)
            && relative_error <= SCALE_ROUND_TRIP_REL_TOL)
            .then_some(mast)
    }

    /// Reports the phase-one decision and geometric incidence of the selected result.
    pub(in crate::geometry::meet_solver) fn finish(
        &self,
        result: &PipelineResult,
        control: &SolveControl<'_>,
    ) -> Result<(Vec<SolvedTier>, Vec<SolvedTierFacts>), SolveError> {
        if control.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let incidence = self.final_named_incidence(result, control)?;
        let mut solved = self.to_solved(result);
        let facts = incidence
            .into_iter()
            .enumerate()
            .map(|(i, final_incident_named)| {
                let constructive = result.constructive[i].clone();
                let resolved_named = self.resolved_named[i].clone();
                let unknown_named = self.unknown_named[i].clone();
                let missing_named = resolved_named
                    .iter()
                    .copied()
                    .filter(|tier| !constructive.available_named.contains(tier))
                    .collect();
                let all_names_known = unknown_named.is_empty() && !resolved_named.is_empty();
                let facts = SolvedTierFacts {
                    used_named: all_names_known && constructive.enforced_named == resolved_named,
                    named_fallback: result.named_cause[i],
                    final_named_complete: all_names_known && final_incident_named == resolved_named,
                    resolved_named,
                    unknown_named,
                    missing_named,
                    constructive,
                    final_incident_named,
                };
                append_constraint_detail(&mut solved[i].detail, &facts);
                facts
            })
            .collect();
        Ok((solved, facts))
    }

    /// The report text of tier `i` solved to its picked corner, e.g.
    /// `picked corner (P1@12, P2@18, G1@12)`.
    fn picked_corner_detail(&self, i: usize) -> String {
        let Some(pick) = &self.tiers[i].pick else {
            return "picked corner".to_string();
        };
        let facets: Vec<String> = pick
            .planes
            .iter()
            .map(|plane| {
                let tier = &self.tiers[plane.tier];
                let name = tier
                    .names
                    .first()
                    .map_or_else(|| format!("tier {}", plane.tier + 1), Clone::clone);
                if tier.indices.is_empty() {
                    name
                } else if plane.index.fract() == 0.0 {
                    format!("{name}@{:.0}", plane.index)
                } else {
                    format!("{name}@{}", plane.index)
                }
            })
            .collect();
        format!("picked corner ({})", facets.join(", "))
    }

    /// Scores the geometry against every requested printed figure.
    pub(in crate::geometry::meet_solver) fn config_score(
        &self,
        configuration: &PipelineResult,
        targets: &ExternalProportions,
    ) -> VerificationScore {
        let expected = targets.expected_score_samples();
        let representable = |i| self.physical_mast(configuration, i).is_some();
        let masts = mast_coverage(&configuration.origin, representable);
        let proportions = if expected == 0 {
            Observation::unavailable(ObservationReason::MissingReference, 0)
        } else if configuration.invalid_anchor_scale
            || (0..configuration.origin.len()).any(|i| !representable(i))
        {
            Observation::new(
                None,
                ObservationCoverage::new(
                    ObservationStatus::Failed(ObservationReason::NonFinite),
                    0,
                    expected,
                ),
            )
        } else if configuration.origin.contains(&Origin::Unset) {
            Observation::new(
                None,
                ObservationCoverage::new(
                    ObservationStatus::Failed(ObservationReason::SolverFailed),
                    0,
                    expected,
                ),
            )
        } else {
            self.measure_configuration(configuration, targets)
        };
        VerificationScore { proportions, masts }
    }

    fn measure_configuration(
        &self,
        configuration: &PipelineResult,
        targets: &ExternalProportions,
    ) -> Observation<f64> {
        let planes: Vec<(DVec3, f64)> = self
            .normals
            .iter()
            .zip(&configuration.mast)
            .flat_map(|(ns, &m)| ns.iter().map(move |&n| (n, m)))
            .collect();
        measure_solid(&planes).map_or_else(
            || {
                Observation::unavailable(
                    ObservationReason::NoGeometry,
                    targets.expected_score_samples(),
                )
            },
            |metrics| targets.combined_deviation_observed(&metrics),
        )
    }
}

/// How many masts of `origins` are supplied or vertex derived.
///
/// An unrepresentable mast fails the whole observation, and a failed observation has no
/// valid samples (the contract of [`ObservationCoverage`], which its serialization checks).
fn mast_coverage(origins: &[Origin], representable: impl Fn(usize) -> bool) -> ObservationCoverage {
    let expected = origins.len();
    let valid = origins
        .iter()
        .enumerate()
        .filter(|&(i, origin)| {
            representable(i) && !matches!(origin, Origin::Estimated | Origin::Unset)
        })
        .count();
    let status = match (valid, expected) {
        (_, 0) => return ObservationCoverage::unavailable(ObservationReason::NoSamples, 0),
        _ if valid == expected => ObservationStatus::Measured,
        _ if (0..expected).any(|i| !representable(i)) => {
            let failed = ObservationStatus::Failed(ObservationReason::NonFinite);
            return ObservationCoverage::new(failed, 0, expected);
        }
        _ if !origins.contains(&Origin::Unset) => {
            ObservationStatus::Estimated(ObservationReason::FitFallback)
        }
        (0, _) => ObservationStatus::Failed(ObservationReason::SolverFailed),
        _ => ObservationStatus::Estimated(ObservationReason::SolverFailed),
    };
    ObservationCoverage::new(status, valid, expected)
}

fn append_constraint_detail(detail: &mut String, facts: &SolvedTierFacts) {
    use std::fmt::Write as _;

    if facts.constructive.released {
        detail.push_str(" [released from dependency waiting]");
    }
    if facts.constructive.cause == ConstructiveCause::RepairOverride {
        detail.push_str(" [repair level override]");
    }
    if facts.resolved_named.is_empty() && facts.unknown_named.is_empty() {
        return;
    }
    let one_based = |tiers: &[usize]| tiers.iter().map(|tier| tier + 1).collect::<Vec<_>>();
    write!(
        detail,
        " [named tiers: resolved {:?}, available {:?}, enforced {:?}, waiting {:?}, unknown {:?}; final corner {:?}]",
        one_based(&facts.resolved_named),
        one_based(&facts.constructive.available_named),
        one_based(&facts.constructive.enforced_named),
        one_based(&facts.missing_named),
        facts.unknown_named,
        one_based(&facts.final_incident_named),
    ).expect("writing to a String is infallible");
}

#[cfg(test)]
mod strategy_tests;
#[cfg(test)]
mod tests;
