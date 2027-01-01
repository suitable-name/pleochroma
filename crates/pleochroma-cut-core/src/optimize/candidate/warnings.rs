//! The "manufacturability must not regress" gate: the baseline's warning counts and the
//! comparison every state passes. Re-exported by [`super`].
//!
//! Two layers use it. The candidate path of the search (many hundreds of states a run) runs the
//! flat checks only, which count vanishing and undersized facets. The final `Full` gate that
//! every returned state passes (`search::result`) adds the concave tool checks, which cost many
//! mesh builds and so are paid by the few states that can be returned, not by every candidate.
//! A state is refused when it has more of any counted warning than the starting design, or
//! when the start's carve closed and its own does not
//! ([`BaselineWarningCounts::carve_regressed`]).
//!
//! The same record holds the start's face-up tone for a run with a tone goal: a state whose
//! tone moved against the goal is refused too ([`BaselineWarningCounts::tone_regressed`]).

use super::{
    super::objective::{ObjectiveComponents, ObjectiveFidelity, ObjectiveWeights, ToneGoal},
    Scoring, measure_with_tone,
};
use crate::manufacturability::ManufacturabilityWarning;
use pleochroma::color::metrics::{FaceUpTone, FinishedStone};

/// The quick components and tone loss of a candidate's `stone`, or `None` when its tone moved
/// against the run's tone goal ([`BaselineWarningCounts::tone_regressed`]). Every state the
/// search accepts is measured here, so no stage can walk into states the final gate refuses
/// for their tone.
pub(super) fn quick_measure_within_tone(
    stone: FinishedStone<'_>,
    scoring: &Scoring<'_>,
) -> Option<(ObjectiveComponents, f32)> {
    let (components, tone, tone_loss) = measure_with_tone(
        stone,
        scoring.material,
        scoring.weights,
        ObjectiveFidelity::Fast,
        scoring.lighting,
    );
    (!scoring.baseline_warnings.tone_regressed(tone)).then_some((components, tone_loss))
}

/// How many concave tool warning variants are counted: a tool that misses the stone, breaks
/// through, removes a meet, overlaps another, leaves a sliver, removes a hull vertex or is
/// enclosed.
const TOOL_KINDS: usize = 7;

/// Running counts of the [`ManufacturabilityWarning`] variants a state can regress on: the two
/// mesh-dependent variants an angle-only edit changes, each concave tool variant, and whether
/// the starting design's concave carve closes. `FractionalIndex`/`OutOfOrderMeet`/
/// `MeetNameNotAscSafe` are excluded: they depend on `indices`/`constraint`, which
/// this module never touches (it only ever rewrites a free tier's `angle_deg`, and
/// an anchored tier's mast), so their counts are invariant across every candidate by
/// construction. So is `ConcaveTiersOmittedFromExport`, a fact of the design's tiers.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(in crate::optimize) struct BaselineWarningCounts {
    vanishing: usize,
    undersized: usize,
    /// One count per concave tool variant, in the order of [`tool_kind`].
    tools: [usize; TOOL_KINDS],
    /// Whether the starting design's carved stone closes. `false` (the default) when it
    /// does not, or when nothing was measured: no candidate is then rejected for its carve.
    carve_closed: bool,
    /// The geometry checks could not complete, so its counts cannot be compared.
    incomplete_geometry: bool,
    /// The run's tone goal and the starting design's tone, measured as a candidate's is (the
    /// table-up pose of the quick scoring). `None` without a tone goal, or when the start's
    /// tone could not be taken.
    tone_floor: Option<(ToneGoal, FaceUpTone)>,
}

/// The slot of a concave tool warning in [`BaselineWarningCounts::tools`], `None` for every
/// other variant.
const fn tool_kind(warning: &ManufacturabilityWarning) -> Option<usize> {
    match warning {
        ManufacturabilityWarning::ToolMissesStone { .. } => Some(0),
        ManufacturabilityWarning::ToolBreaksThrough { .. } => Some(1),
        ManufacturabilityWarning::ToolRemovesMeet { .. } => Some(2),
        ManufacturabilityWarning::ToolsOverlap { .. } => Some(3),
        ManufacturabilityWarning::ConcaveSliver { .. } => Some(4),
        ManufacturabilityWarning::ToolRemovesHullVertex { .. } => Some(5),
        ManufacturabilityWarning::ToolEnclosed { .. } => Some(6),
        ManufacturabilityWarning::VanishingFacet { .. }
        | ManufacturabilityWarning::UndersizedFacet { .. }
        | ManufacturabilityWarning::FractionalIndex { .. }
        | ManufacturabilityWarning::OutOfOrderMeet { .. }
        | ManufacturabilityWarning::MeetNameNotAscSafe { .. }
        | ManufacturabilityWarning::ConcaveTiersOmittedFromExport { .. }
        | ManufacturabilityWarning::GeometryIncomplete { .. } => None,
    }
}

impl BaselineWarningCounts {
    /// These counts with the starting design's carve closure recorded.
    pub(in crate::optimize) const fn with_carve_closed(mut self, closed: bool) -> Self {
        self.carve_closed = closed;
        self
    }

    /// These counts with the starting design's tone recorded as what a candidate must keep
    /// under the goal of `weights`. Without a tone term or without a tone nothing is held.
    pub(in crate::optimize) fn with_tone_floor(
        mut self,
        weights: &ObjectiveWeights,
        start: Option<FaceUpTone>,
    ) -> Self {
        let goal = (weights.tone_weight > 0.0).then_some(weights.tone_goal);
        self.tone_floor = goal.zip(start);
        self
    }

    /// Whether a candidate's `tone` moved against the run's tone goal from the start's
    /// ([`ToneGoal::not_worse`]). An unmeasured tone passes here; its score carries the worst
    /// tone loss.
    pub(in crate::optimize) fn tone_regressed(&self, tone: Option<FaceUpTone>) -> bool {
        matches!(
            (self.tone_floor, tone),
            (Some((goal, start)), Some(tone)) if !goal.not_worse(&start, &tone)
        )
    }

    /// Whether a candidate whose carved stone closes (`carve_closes`) or not has lost what
    /// the starting design had: a carve that closed must keep closing.
    pub(in crate::optimize) const fn carve_regressed(&self, carve_closes: bool) -> bool {
        self.carve_closed && !carve_closes
    }

    pub(in crate::optimize) fn count(warnings: &[ManufacturabilityWarning]) -> Self {
        let mut counts = Self::default();
        for warning in warnings {
            match warning {
                ManufacturabilityWarning::VanishingFacet { .. } => counts.vanishing += 1,
                ManufacturabilityWarning::UndersizedFacet { .. } => counts.undersized += 1,
                ManufacturabilityWarning::GeometryIncomplete { .. } => {
                    counts.incomplete_geometry = true;
                }
                other => {
                    if let Some(slot) = tool_kind(other) {
                        counts.tools[slot] += 1;
                    }
                }
            }
        }
        counts
    }

    /// Whether any counted warning of `self` outnumbers the same one of `baseline`.
    fn exceeds(&self, baseline: &Self) -> bool {
        self.vanishing > baseline.vanishing
            || self.undersized > baseline.undersized
            || self
                .tools
                .iter()
                .zip(&baseline.tools)
                .any(|(candidate, start)| candidate > start)
    }
}

/// Refuses a candidate if either set of geometry checks was incomplete, or if the candidate
/// has more vanishing facets, undersized facets or warnings of a concave tool variant.
///
/// [`super::evaluate_candidate_controlled`] applies this gate to every candidate (flat
/// warnings only, so the tool counts there are zero) and the final `Full` gate applies it
/// again with the tool warnings. Matching the starting design is not a regression.
pub(in crate::optimize) fn manufacturability_regressed(
    baseline: &BaselineWarningCounts,
    candidate_warnings: &[ManufacturabilityWarning],
) -> bool {
    let candidate = BaselineWarningCounts::count(candidate_warnings);
    baseline.incomplete_geometry || candidate.incomplete_geometry || candidate.exceeds(baseline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::TierId;
    use pleochroma::geometry::stone_metrics::SolidIncompleteReason;

    /// Fails when a state that is paler than the start passes under a Deeper goal, or when a
    /// run without a goal holds any tone.
    #[test]
    fn a_tone_against_the_goal_is_a_regression() {
        let tone = |l_star, chroma| FaceUpTone {
            l_star,
            chroma,
            ..FaceUpTone::NONE
        };
        let start = tone(50.0, 40.0);
        let aim = |tone_weight, tone_goal| ObjectiveWeights {
            tone_weight,
            tone_goal,
            ..ObjectiveWeights::default()
        };
        let deeper = BaselineWarningCounts::default()
            .with_tone_floor(&aim(3.0, ToneGoal::Deeper), Some(start));
        assert!(deeper.tone_regressed(Some(tone(80.0, 39.0))), "paler");
        assert!(!deeper.tone_regressed(Some(start)), "the start itself");
        assert!(!deeper.tone_regressed(Some(tone(20.0, 45.0))), "deeper");
        assert!(!deeper.tone_regressed(None), "unmeasured");
        let lighter = BaselineWarningCounts::default()
            .with_tone_floor(&aim(3.0, ToneGoal::Lighter), Some(start));
        assert!(lighter.tone_regressed(Some(tone(49.0, 40.0))), "darker");
        assert!(!lighter.tone_regressed(Some(tone(51.0, 1.0))), "lighter");
        let none = BaselineWarningCounts::default()
            .with_tone_floor(&aim(0.0, ToneGoal::Deeper), Some(start));
        assert!(!none.tone_regressed(Some(tone(0.0, 0.0))), "no goal");
    }

    #[test]
    fn incomplete_geometry_cannot_pass_either_side_of_the_warning_comparison() {
        let incomplete = [ManufacturabilityWarning::GeometryIncomplete {
            reason: SolidIncompleteReason::ResourceLimit,
        }];
        let unmeasured = BaselineWarningCounts::count(&incomplete);
        let measured = BaselineWarningCounts::count(&[]);

        assert!(!manufacturability_regressed(&measured, &[]));
        assert!(manufacturability_regressed(&measured, &incomplete));
        assert!(manufacturability_regressed(&unmeasured, &[]));
        assert!(manufacturability_regressed(&unmeasured, &incomplete));
    }

    fn vanishing() -> ManufacturabilityWarning {
        ManufacturabilityWarning::VanishingFacet {
            tier_index: 0,
            tier_id: TierId(0),
            tier_name: "C".into(),
            vanished: 1,
            total: 1,
        }
    }

    fn undersized() -> ManufacturabilityWarning {
        ManufacturabilityWarning::UndersizedFacet {
            tier_index: 0,
            tier_id: TierId(0),
            tier_name: "C".into(),
            facet_plane_index: 0,
            area: 1e-6,
            threshold: 1e-3,
            width_axis: 1.0,
        }
    }

    /// With the total held at two, one kind rising is a regression although another
    /// fell by as much. Fails when only totals are compared.
    #[test]
    fn a_kind_that_rises_is_refused_although_the_total_is_unchanged() {
        let overlap = ManufacturabilityWarning::ToolsOverlap { a: 0, b: 1 };
        let kinds = [vanishing(), undersized(), overlap];
        let mut ran = 0;
        for (rising, risen) in kinds.iter().enumerate() {
            for (falling, fallen) in kinds.iter().enumerate() {
                if rising == falling {
                    continue;
                }
                let start = BaselineWarningCounts::count(&[risen.clone(), fallen.clone()]);
                let candidate = [risen.clone(), risen.clone()];
                assert!(
                    manufacturability_regressed(&start, &candidate),
                    "{risen:?} rose, {fallen:?} fell"
                );
                assert!(
                    !manufacturability_regressed(&start, &[fallen.clone(), risen.clone()]),
                    "the same counts in another order are not a regression"
                );
                ran += 1;
            }
        }
        assert_eq!(ran, 6);
    }

    /// The warnings an angle edit cannot change are not counted.
    #[test]
    fn warnings_outside_the_gate_do_not_refuse_a_candidate() {
        let uncounted = [
            ManufacturabilityWarning::FractionalIndex {
                tier_index: 0,
                tier_id: TierId(0),
                tier_name: "C".into(),
                requested: 1.5,
                achievable: 2.0,
                azimuth_error_deg: 1.875,
            },
            ManufacturabilityWarning::OutOfOrderMeet {
                tier_index: 0,
                tier_id: TierId(0),
                tier_name: "C".into(),
                target_tier_index: 1,
                target_tier_name: "P".into(),
            },
        ];
        let clean = BaselineWarningCounts::default();
        assert!(!manufacturability_regressed(&clean, &uncounted));
        assert!(manufacturability_regressed(&clean, &[vanishing()]));
    }

    /// The four pairs of closure at the start and in the candidate: only a carve that
    /// closed and no longer does is a regression.
    #[test]
    fn only_a_newly_opened_carve_counts_as_regressed() {
        let table = [
            (false, false, false),
            (false, true, false),
            (true, false, true),
            (true, true, false),
        ];
        for (closed_at_start, closes, regressed) in table {
            let counts = BaselineWarningCounts::default().with_carve_closed(closed_at_start);
            assert_eq!(
                counts.carve_regressed(closes),
                regressed,
                "start {closed_at_start}, candidate {closes}"
            );
        }
    }
}
