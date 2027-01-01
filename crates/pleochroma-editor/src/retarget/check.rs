//! The part of a retarget that needs a solved stone: re-anchoring, refitting, the validity
//! gate and the optical numbers.
//!
//! [`run_check`] runs on a caller-owned worker thread: it takes everything by reference, reads
//! a `should_stop` flag between its steps so a newer request can abandon an older one, and
//! lets the caller keep the analysis of the ORIGINAL stone between requests (it depends on the
//! design, not on the plan). The flag is latched: once a read sees it set, every later read
//! sees it set too, and a check a stop interrupted returns `None` without handing an analysis
//! back for caching.
//!
//! # What it does
//!
//! 1. Analyses the original stone once (solve, mesh, girdle and table figures, which facets
//!    are alive, the girdle corners of every flat crown or pavilion tier) and captures its
//!    meet network ([`MeetPreservationBaseline`]).
//! 2. Seeds the candidate with every moving, pinned tier re-anchored to its edge
//!    ([`super::anchors::anchored_candidate_for`]), PROJECTS that seed against the original network (the
//!    masts and angles are adjusted until every original junction is met again, within the
//!    Retarget policy), restores the original meet points for tiers whose depths may
//!    move ([`super::keep_meets`]) and judges that stone with [`judge`]. A failed projection
//!    blocks Apply. The gate measures its turn allowance on the anchored seed before
//!    projection makes any repairs ([`Attempt::requested`]). A tier with a target
//!    turns by angle only and its target sets the depth again.
//! 3. If the original had a table or culet of its own whose size changed and that is not cut
//!    to a meet point, builds a second candidate with their heights refitted
//!    ([`super::refit::refit_flats`]), projects it the same way (judged by the same request, not by the
//!    projected state it is built on), and prefers it when it is valid.
//! 4. Reports the silhouette figures next to the verdict. Only [`MetricsRequest::Measure`]
//!    adds optical columns under the grading tray. A missing or unmeasurable stone leaves
//!    its columns empty.
//!
//! [`MeetPreservationBaseline`]: pleochroma_cut_core::meet_preservation::MeetPreservationBaseline
//!
//! Whether the meets were kept is measured on the stone that is kept
//! ([`super::keep_meets::meets_kept_in`]); a valid verdict of a stone that lost a meet point
//! carries [`super::keep_meets::MEETS_NOT_KEPT`] as a warning.
//!
//! If the ORIGINAL design cannot be analysed or its meet network cannot be captured, nothing
//! can be compared: the check reports [`ValidityStatus::Unchecked`] with no anchors,
//! and Apply remains blocked until a valid candidate is available.

use super::{
    anchors::{AnchorChange, mast_differences, scale_reference_mast, turns_side},
    keep_meets::keep_meets_with_targets,
    metrics::{OriginalColumns, RetargetMetrics, measure_material_column},
    plan::RetargetPlan,
    validity::{
        AnalysisStop, InvalidReason, RetargetStrategy, RetargetValidity, StoneAnalysis, judge,
    },
};
use crate::material_lookup::StoneMaterial;
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveControl};
use pleochroma_cut_core::{
    Design, MastChange, OptimizeOptions, TierTarget, design::RelationError,
    meet_preservation::PreservationViolation, optimize::project_preserved_design_controlled,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod attempts;
mod stop;

#[cfg(test)]
pub(super) use attempts::floor_shortfalls;
pub(super) use attempts::{best_attempt, shift_attempt};

/// What analysing the original stone gave: the analysis, or why there is none.
pub type AnalysisResult = Result<StoneAnalysis, InvalidReason>;

/// How far a retarget may thicken the girdle band to keep its corners: thickness only, in two
/// steps tried only after a girdle-type failure.
///
/// Thickening translates the crown half up and the pavilion half down by half the change each,
/// so the plan view, the table and culet size and the crown-to-pavilion ratio are kept exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GirdleAllowance {
    /// The largest thickening, as a fraction of the original band thickness (0.10 = +10 %).
    pub max_fraction: f64,
}

impl GirdleAllowance {
    /// The dialog's allowance: up to +10 %.
    pub const DEFAULT_MAX_FRACTION: f64 = 0.10;

    /// The allowance the dialog offers, switched on.
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            max_fraction: Self::DEFAULT_MAX_FRACTION,
        }
    }

    /// The ladder after rung 0 (no change): half the maximum, then the maximum.
    #[must_use]
    pub fn rungs(self) -> [f64; 2] {
        let max = self.max_fraction.max(0.0);
        [0.5 * max, max]
    }
}

/// Whether to trace optical columns during a Retarget check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricsRequest {
    /// Measure every available column under the grading tray.
    Measure,
    /// Check geometry only. All three columns stay empty.
    Skip,
}

/// What a check needs to know.
#[derive(Debug, Clone, Copy)]
pub struct CheckInputs<'a> {
    /// The girdle allowance, or `None` to keep the band as it is.
    pub girdle: Option<GirdleAllowance>,
    /// The live design.
    pub design: &'a Design,
    /// The plan to check.
    pub plan: &'a RetargetPlan,
    /// The current selection resolved once against the catalog. Its column is
    /// absent when unavailable. The check sizes it on the original stone.
    pub current_gem: Option<&'a StoneMaterial>,
    /// Geometry and eligibility for Apply are independent of this choice.
    pub metrics: MetricsRequest,
}

/// The result of one check.
#[derive(Debug, Clone, PartialEq)]
pub struct RetargetCheck {
    /// The checked state: the projected and re-anchored stone Apply commits, or, when the
    /// projection refused the seed, the anchored seed itself (shown in the preview; the verdict
    /// then carries the refusal and Apply is blocked). `None` when the relations cannot be
    /// satisfied or the original could not be analysed.
    pub candidate: Option<Design>,
    /// The operation-start network and source identity.
    pub baseline: Option<Arc<pleochroma_cut_core::meet_preservation::MeetPreservationBaseline>>,
    /// The verdict and its reasons.
    pub validity: RetargetValidity,
    /// The `ScaleReference` masts the retarget changes (re-anchored, put back on their meet
    /// points by [`super::keep_meets`], and refitted). Apply them with the angles, in one undo step.
    ///
    /// The table and the culet are listed when their height is refitted to keep its size
    /// ([`super::refit::refit_flats`]) or put back on its meet point ([`super::keep_meets`]). A flat tier is never
    /// a hinge anchor and its angle never changes.
    pub anchors: Vec<AnchorChange>,
    /// The optical comparison, empty for a geometry-only check.
    pub metrics: RetargetMetrics,
}

impl RetargetCheck {
    /// Revalidate the exact delivered state and return its atomic History edit.
    ///
    /// # Errors
    ///
    /// A message when no baseline or candidate is available, the design changed, the
    /// verdict forbids Apply, or the geometry gate refuses the candidate.
    pub fn validated_edit(&self, original: &Design) -> Result<pleochroma_cut_core::Edit, String> {
        let baseline = self
            .baseline
            .as_ref()
            .ok_or_else(|| InvalidReason::MissingBaseline.message())?;
        if baseline.original() != original || !baseline.original().tier_ids_eq(original) {
            return Err("The design is not the one this change was checked against.".into());
        }
        let candidate = self
            .candidate
            .as_ref()
            .ok_or("No validated geometry is available.")?;
        if !self.allows_apply() {
            return Err(self.validity.headline());
        }
        // This path builds the batch directly. Check the actual stored pins,
        // including target placeholders that are absent from the anchor list.
        for (index, (before, after)) in original.tiers.iter().zip(&candidate.tiers).enumerate() {
            if let MeetConstraint::ScaleReference(from_mast) = before.constraint
                && let MeetConstraint::ScaleReference(to_mast) = after.constraint
                && from_mast.to_bits() != to_mast.to_bits()
            {
                let change = MastChange {
                    index,
                    from_mast,
                    to_mast,
                };
                if !change.is_valid_for(original) {
                    return Err(PreservationViolation::StaleCandidate.to_string());
                }
            }
        }
        crate::session::check_delivered_relations(candidate)
            .map_err(|error| crate::edit_error_text::materialize_error_text(candidate, &error))?;
        baseline
            .validate(
                candidate,
                pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
            )
            .map_err(|e| e.to_string())?;
        Ok(pleochroma_cut_core::Edit::Batch(
            candidate
                .tiers
                .iter()
                .zip(&original.tiers)
                .enumerate()
                .filter(|(_, (after, before))| after != before)
                .map(|(index, (tier, _))| pleochroma_cut_core::Edit::ModifyTier {
                    index,
                    tier: tier.clone(),
                })
                .collect(),
        ))
    }

    /// `true` when Apply may go ahead.
    #[must_use]
    pub fn allows_apply(&self) -> bool {
        self.candidate.is_some() && self.validity.allows_apply()
    }
}

/// One candidate and what the gate says about it.
#[derive(Clone)]
pub(super) struct Attempt {
    /// The candidate design: the new angles and masts, relations followed.
    pub(super) design: Design,
    /// The anchored candidate before any projection: the retarget's REQUEST, whose facet
    /// turn the gate measures its allowance by (`PreservationPolicy::bounds_follow_turn`).
    /// A refit inherits it from the attempt it is built on, so the first projection's repair
    /// cannot enlarge the allowance the second is judged by (`OptimizeOptions::turn_request`).
    pub(super) requested: Design,
    /// The masts that differ from the live design.
    pub(super) anchors: Vec<AnchorChange>,
    /// How this attempt was constructed. The verdict compares the final designs.
    pub(super) strategy: RetargetStrategy,
    /// The candidate's own analysis (or why it has none).
    pub(super) analysis: AnalysisResult,
    /// Every reason the gate refuses it (empty means valid).
    pub(super) reasons: Vec<InvalidReason>,
    /// The fraction of the girdle band the candidate thickened it by (`None`: not thickened).
    pub(super) girdle_step: Option<f64>,
    /// Whether every tier that met a point of the original still meets one on the stone cut so
    /// far ([`super::keep_meets::KeptMeets::kept`]); `true` for a candidate with no stone.
    pub(super) meets_kept: bool,
}

/// What an [`Attempt`] is built from.
pub(super) struct Proposal {
    /// The candidate to project.
    pub(super) design: Design,
    /// The masts that differ from the live design.
    pub(super) anchors: Vec<AnchorChange>,
    /// How this attempt was constructed. The verdict compares the final designs.
    pub(super) strategy: RetargetStrategy,
    /// The request the candidate is judged by (see [`Attempt::requested`]): the candidate
    /// itself for an anchored seed, the base attempt's request for a refit.
    pub(super) requested: Design,
}

/// The seed can carry depth changes without independent angle changes, e.g.
/// a displaced hinge, a relation follower or a translated girdle band. A flat
/// can also follow turns on its own side. Use the same set for flat refits.
fn movable_depths(live: &Design, original: &StoneAnalysis, requested: &Design) -> BTreeSet<usize> {
    let mut depths: BTreeSet<_> = mast_differences(live, requested)
        .into_iter()
        .map(|change| change.tier_index)
        .collect();
    for flat in &original.flats {
        if scale_reference_mast(live, flat.tier_index).is_some()
            && scale_reference_mast(requested, flat.tier_index).is_some()
            && turns_side(live, requested, flat.side)
        {
            depths.insert(flat.tier_index);
        }
    }
    depths
}

/// The options a Retarget attempt projects its anchored seed with.
///
/// Shared with the CLI census so the two cannot drift. `requested` is the anchored candidate
/// before projection. Only a bitwise angle change in `moves` grants angle freedom.
#[must_use]
pub fn retarget_projection_options(
    original_design: &Design,
    original: &StoneAnalysis,
    requested: &Design,
    moves: &[(usize, f64)],
) -> pleochroma_cut_core::OptimizeOptions {
    // A fixed angle bound alone still lets the solver change the mast, even
    // for a horizontal tier. Limit both the selection and its angle ranges.
    let mut selected = movable_depths(original_design, original, requested);
    let mut angle_bounds = BTreeMap::new();
    for (index, tier) in original_design.tiers.iter().enumerate() {
        // As in the anchored seed, the last entry for a tier wins.
        let turns = moves
            .iter()
            .rfind(|&&(i, _)| i == index)
            .is_some_and(|&(_, angle)| angle.to_bits() != tier.angle_deg.to_bits());
        if turns {
            selected.insert(index);
        } else {
            angle_bounds.insert(index, (tier.angle_deg, tier.angle_deg));
        }
    }
    pleochroma_cut_core::OptimizeOptions {
        preservation_baseline: original.preservation.clone(),
        preservation_policy: pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
        vary_anchored: true,
        anchor_hinges: selected
            .iter()
            .filter(|&&i| original_design.tier_target(i).is_none())
            .filter_map(|&i| original.hinges.get(&i).map(|hinge| (i, hinge.point)))
            .collect(),
        only_tiers: Some(selected),
        angle_bounds,
        // The turn allowance comes from the REQUEST (the anchored candidate before projection),
        // also for the refit projected after it, so neither is judged by angles a repair
        // turned further.
        turn_request: Some(
            pleochroma_cut_core::meet_preservation::tangent_changes(original_design, requested)
                .into(),
        ),
        ..Default::default()
    }
}

/// Project the authored design directly. Older numeric targets can use a nonzero
/// pin as a search seed, so verify their saved solve before allowing a turn.
fn project_retarget(
    live: &Design,
    original: &StoneAnalysis,
    proposed: &Design,
    options: &OptimizeOptions,
    control: &SolveControl<'_>,
) -> Result<Design, PreservationViolation> {
    let verify_seed = options.only_tiers.iter().flatten().any(|&index| {
        options.may_vary(live, index)
            && live.tier_target(index).is_some_and(|target| target != TierTarget::CenterPoint)
            && matches!(live.tiers[index].constraint, MeetConstraint::ScaleReference(mast) if mast != 0.0)
    });
    if verify_seed {
        let refusal = |reason| PreservationViolation::ProjectionFailed {
            stage: "target resolution".into(),
            reason: Box::new(reason),
        };
        let solved = live.solve_with(control).map_err(|error| match error {
            error if error.is_cancelled() => PreservationViolation::Cancelled,
            pleochroma_cut_core::DesignSolveError::Solve(solve) => {
                refusal(PreservationViolation::BaselineSolve(solve))
            }
            other => refusal(PreservationViolation::TargetResolution(other.to_string())),
        })?;
        if solved.len() != original.solved.len()
            || solved.iter().zip(&original.solved).any(|(now, was)| {
                now.strategy != was.strategy || now.mast.to_bits() != was.mast.to_bits()
            })
        {
            return Err(refusal(PreservationViolation::TargetResolution(
                "The saved target resolves to different depths. Re-enter the target and check again."
                    .into(),
            )));
        }
    }
    project_preserved_design_controlled(live, proposed, options, control)
}

impl Attempt {
    fn new(
        original_design: &Design,
        original: &StoneAnalysis,
        proposal: Proposal,
        moves: &[(usize, f64)],
        should_stop: &dyn Fn() -> bool,
    ) -> Option<Self> {
        let Proposal {
            mut design,
            mut anchors,
            strategy,
            requested,
        } = proposal;
        let options = retarget_projection_options(original_design, original, &requested, moves);
        let control = SolveControl::with_stop(should_stop);
        let projected = project_retarget(original_design, original, &design, &options, &control);
        let (analysis, reasons, meets_kept) = match projected {
            Ok(preserved) => {
                // The repair must respect the projection's depth selection. Still
                // judge the final stone against every original meet, locked or free.
                let targets: Vec<_> = original
                    .meet_targets
                    .iter()
                    .filter(|target| {
                        options
                            .only_tiers
                            .as_ref()
                            .is_none_or(|set| set.contains(&target.tier))
                    })
                    .cloned()
                    .collect();
                let settled = keep_meets_with_targets(
                    original_design,
                    original,
                    preserved,
                    &targets,
                    &control,
                )?;
                design = settled.design;
                anchors = mast_differences(original_design, &design);
                (settled.analysis, settled.reasons, settled.kept)
            }
            Err(PreservationViolation::Cancelled) => return None,
            Err(error) => {
                let analysis = Err(InvalidReason::ProjectionFailed(error));
                let reasons = judge(original_design, original, &analysis);
                (analysis, reasons, true)
            }
        };
        Some(Self {
            design,
            requested,
            anchors,
            strategy,
            analysis,
            reasons,
            girdle_step: None,
            meets_kept,
        })
    }

    /// The live design itself as an attempt that changes nothing (valid by definition).
    pub(super) fn unchanged(design: &Design, original: &StoneAnalysis) -> Self {
        Self {
            design: design.clone(),
            requested: design.clone(),
            anchors: Vec::new(),
            strategy: RetargetStrategy::Unchanged,
            analysis: Ok(original.clone()),
            reasons: Vec::new(),
            girdle_step: None,
            meets_kept: true,
        }
    }
}

/// Both successful checks and relation failures stop here before preparing or
/// tracing optics. Only the original shares columns across requests.
fn measure(
    inputs: &CheckInputs<'_>,
    original: &StoneAnalysis,
    candidate: &AnalysisResult,
    should_stop: &dyn Fn() -> bool,
) -> Option<RetargetMetrics> {
    if should_stop() {
        return None;
    }
    if inputs.metrics == MetricsRequest::Skip {
        return Some(RetargetMetrics::default());
    }
    let Some(target) = inputs.plan.target.material() else {
        // An unnamed template has only a schedule index for computing angles.
        return Some(RetargetMetrics::default());
    };
    let Ok(stone) = original.prepare_rating(inputs.design) else {
        return Some(RetargetMetrics::default());
    };
    if should_stop() {
        return None;
    }
    // Never call the worker's stop closure while holding the shared memo.
    let on_original = |columns: &mut OriginalColumns| {
        columns.measure(stone.finished(), inputs.design, inputs.current_gem, target)
    };
    let mut metrics = original.columns.as_ref().map_or_else(
        || on_original(&mut OriginalColumns::default()),
        |columns| {
            let mut guard = columns
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            on_original(&mut guard)
        },
    );
    if should_stop() {
        return None;
    }
    if let Ok(analysis) = candidate
        && let Some(design) = analysis.authored()
        && let Ok(prepared) = analysis.prepare_rating(design)
    {
        if should_stop() {
            return None;
        }
        metrics.retargeted_in_target = measure_material_column(prepared.finished(), design, target);
    }
    Some(metrics)
}

/// What a check hands over to an Optimize search: the analysis of the original stone and the
/// stone the Shift gate chose, with the plan and the girdle allowance they belong to.
///
/// A search handed it ([`super::search::SearchInputs::checked`]) reuses them only when they
/// were made for its own design, plan and girdle allowance; otherwise it computes them itself.
#[derive(Clone)]
pub struct CheckedShift {
    plan: RetargetPlan,
    girdle: Option<GirdleAllowance>,
    original: Arc<AnalysisResult>,
    shift: Arc<Result<Option<Attempt>, RelationError>>,
}

impl CheckedShift {
    /// The analysis of the original stone the check made.
    #[must_use]
    pub const fn original(&self) -> &Arc<AnalysisResult> {
        &self.original
    }

    /// Whether this handover was made for `design` with `plan` and `girdle`.
    pub(crate) fn matches(
        &self,
        design: &Design,
        plan: &RetargetPlan,
        girdle: Option<GirdleAllowance>,
    ) -> bool {
        self.original
            .as_ref()
            .as_ref()
            .is_ok_and(|analysis| analysis.reusable_for(design))
            && self.plan == *plan
            && self.girdle == girdle
    }

    /// The stone the Shift gate chose: the valid attempt, the relation failure, or `None` when
    /// no Shift was checked.
    pub(super) fn shift(&self) -> &Result<Option<Attempt>, RelationError> {
        &self.shift
    }
}

impl std::fmt::Debug for CheckedShift {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckedShift")
            .field("plan", &self.plan)
            .field("girdle", &self.girdle)
            .field("original_ok", &self.original.as_ref().is_ok())
            .field("shift_ok", &self.shift.is_ok())
            .finish_non_exhaustive()
    }
}

/// The check and the Shift attempt it chose, kept for [`CheckedShift`].
fn check_against_with_shift(
    inputs: &CheckInputs<'_>,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Option<(RetargetCheck, Result<Option<Attempt>, RelationError>)> {
    let shift = shift_attempt(
        inputs.design,
        inputs.plan,
        original,
        inputs.girdle,
        should_stop,
    );
    let best = match &shift {
        Ok(Some(best)) => best,
        Ok(None) => return None,
        Err(error) => {
            let check = relation_failure(
                inputs,
                original,
                crate::session::relation_message(error),
                should_stop,
            )?;
            return Some((check, shift));
        }
    };
    if should_stop() {
        return None;
    }
    if let Err(error) = crate::session::check_delivered_relations(&best.design) {
        let check = relation_failure(
            inputs,
            original,
            crate::edit_error_text::materialize_error_text(&best.design, &error),
            should_stop,
        )?;
        return Some((check, shift));
    }
    let validity = RetargetValidity::judged(
        original,
        &best.analysis,
        best.reasons.clone(),
        best.strategy,
    )
    .with_girdle_thickened(best.girdle_step)
    .with_meets_kept(best.meets_kept);
    let check = RetargetCheck {
        candidate: Some(best.design.clone()),
        baseline: original.preservation.clone(),
        validity,
        anchors: best.anchors.clone(),
        metrics: measure(inputs, original, &best.analysis, should_stop)?,
    };
    Some((check, shift))
}

/// The check for a plan whose relations cannot be satisfied: not valid, nothing to apply.
fn relation_failure(
    inputs: &CheckInputs<'_>,
    original: &StoneAnalysis,
    error: String,
    should_stop: &dyn Fn() -> bool,
) -> Option<RetargetCheck> {
    let reason = InvalidReason::RelationFails(error);
    let none: AnalysisResult = Err(reason.clone());
    Some(RetargetCheck {
        candidate: None,
        baseline: None,
        validity: RetargetValidity::judged(original, &none, vec![reason], RetargetStrategy::Failed),
        anchors: Vec::new(),
        metrics: measure(inputs, original, &none, should_stop)?,
    })
}

/// The check for a design whose original stone could not be analysed.
fn unchecked(reason: &InvalidReason) -> RetargetCheck {
    RetargetCheck {
        candidate: None,
        baseline: None,
        validity: RetargetValidity::unchecked(reason),
        anchors: Vec::new(),
        metrics: RetargetMetrics::default(),
    }
}

/// Runs the whole check and hands over the analysis of the original stone and the Shift stone
/// it chose ([`CheckedShift`]) for an Optimize search of the same design, plan and girdle
/// allowance.
///
/// `cached` is the analysis of the original stone from an earlier call for the SAME design
/// (pass `None` the first time); it is reused only when it was made for `inputs.design` (same
/// design and tier ids). Stale or failed analyses are recomputed. A measured
/// check retains the original's columns for the current and target materials
/// on that analysis. Geometry-only checks leave the memo untouched.
///
/// `should_stop` is latched: once it reads `true`, the check is abandoned and `None` comes
/// back. An analysis or a check that a stop interrupted is never returned or handed back for
/// caching.
#[must_use]
pub fn run_check_handing_over(
    inputs: &CheckInputs<'_>,
    cached: Option<Arc<AnalysisResult>>,
    should_stop: &dyn Fn() -> bool,
) -> Option<(RetargetCheck, CheckedShift)> {
    let latch = stop::LatchedStop::new(should_stop);
    let should_stop: &dyn Fn() -> bool = &|| latch.stopped();
    if should_stop() {
        return None;
    }
    let cached = cached.filter(|value| {
        value
            .as_ref()
            .as_ref()
            .is_ok_and(|analysis| analysis.reusable_for(inputs.design))
    });
    let original = if let Some(cached) = cached {
        cached
    } else {
        let control = SolveControl::with_stop(should_stop);
        Arc::new(
            match super::validity::analyze_controlled(inputs.design, true, &control) {
                Ok(stone) => Ok(stone),
                Err(AnalysisStop::Invalid(reason)) => Err(reason),
                Err(AnalysisStop::Cancelled) => return None,
            },
        )
    };
    if should_stop() {
        return None;
    }
    let (check, shift) = match original.as_ref() {
        Ok(analysis) => check_against_with_shift(inputs, analysis, should_stop)?,
        Err(reason) => (unchecked(reason), Ok(None)),
    };
    let handover = CheckedShift {
        plan: inputs.plan.clone(),
        girdle: inputs.girdle,
        original,
        shift: Arc::new(shift),
    };
    Some((check, handover))
}

/// Runs the whole check and returns the analysis of the original stone next to its result.
///
/// `cached` and `should_stop` are as in [`run_check_handing_over`], which this calls; the
/// caller can keep the returned analysis for the next check.
#[must_use]
pub fn run_check(
    inputs: &CheckInputs<'_>,
    cached: Option<Arc<AnalysisResult>>,
    should_stop: &dyn Fn() -> bool,
) -> Option<(Arc<AnalysisResult>, RetargetCheck)> {
    let (check, handover) = run_check_handing_over(inputs, cached, should_stop)?;
    Some((Arc::clone(handover.original()), check))
}

/// [`run_check`] with no cache and no stop flag -- the whole check in one call.
#[must_use]
pub fn check_retarget(inputs: &CheckInputs<'_>) -> RetargetCheck {
    match run_check(inputs, None, &|| false) {
        Some((_, check)) => check,
        None => unreachable!("a synchronous check cannot be cancelled"),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod refit_projection_tests;
