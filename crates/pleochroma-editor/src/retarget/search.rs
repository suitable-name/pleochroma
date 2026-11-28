//! Meet-preserving material Retarget.
//!
//! Shift is a projected preference; all search
//! starts and candidates retain the immutable operation-original network. Optical
//! scoring follows the real authored solve, and no follower/table correction runs
//! after scoring. Results form a bounded shape/optics frontier under hard limits.

use super::{
    anchors::{angle_differences, fold_relations, mast_differences},
    check::{AnalysisResult, Attempt, GirdleAllowance, best_attempt, shift_attempt},
    look::{LOOK_GUARD, look_baseline, look_report},
    metrics::{MetricColumn, RetargetMetrics, measure_analysis_column},
    plan::RetargetPlan,
    retarget_scope,
    validity::{
        InvalidReason, KNIFE_EDGE_PERCENT, MIN_GIRDLE_FRACTION, RetargetStrategy, RetargetValidity,
        StoneAnalysis, analyze, judge,
    },
};
use pleochroma::{
    geometry::meet_solver::{Block, MeetConstraint},
    optics::{LightingPreset, materials::GemMaterial},
};
use pleochroma_cut_core::{
    Design, LookBaseline, ObjectivePreset, OptimizeCandidate, OptimizeConfig, OptimizeOptions,
    OptimizeResult, SearchHooks, ShapeTarget,
    design::hinge::{TierHinge, tier_hinges},
    free_tier_indices_with,
    optics_hints::{
        MAX_RETARGET_ANGLE_DEG, MIN_RETARGET_ANGLE_DEG, critical_angle_deg, tier_margin_deg,
    },
    optimize::{
        ObjectiveFidelity, ScoringSetup, SearchStage, inclusive_max_evaluations_for,
        score_finished_design,
    },
    optimize_design_with,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

mod probe;
mod report;
mod selection;

pub use probe::probe_evaluation;
pub use report::{
    CandidateKind, CandidateNumbers, CandidateRole, SearchCandidate, SearchError, SearchReport,
    StartPoint,
};

/// The angle ranges the dialog offers, in degrees either side of each start angle.
pub const RANGE_CHOICES_DEG: [f64; 4] = [3.0, 6.0, 10.0, 15.0];

/// The range chosen when the dialog opens (an index into [`RANGE_CHOICES_DEG`]): 6 degrees.
pub const DEFAULT_RANGE_INDEX: usize = 1;

/// The search budgets the dialog offers, in evaluations of one candidate stone. The polish
/// stage adds a few more (see [`SearchSettings::total_steps`]).
pub const EFFORT_CHOICES: [usize; 3] = [100, 300, 800];

/// The budget chosen when the dialog opens (an index into [`EFFORT_CHOICES`]): 300.
pub const DEFAULT_EFFORT_INDEX: usize = 1;

/// How many ranked alternatives the search keeps.
pub const CANDIDATES_KEPT: usize = 3;

/// The weight of the shape penalty "Keep the design's look" adds to every score (see
/// [`ShapeTarget`]): 10 % of drift in the table size or the ratio costs 5 score points.
pub const KEEP_LOOK_WEIGHT: f32 = 0.5;

/// The most margin over the target's critical angle a pavilion floor asks for, in degrees.
///
/// The floor keeps the design's own margin, but never more than this much of it. It is the
/// margin from which a facet reads Safe (`pleochroma_cut_core::optics_hints::SAFE_MARGIN_DEG`).
pub const PAVILION_MARGIN_CAP_DEG: f64 = 2.0;

/// The seed of the search. A constant, so the same inputs give the same candidates.
const SEARCH_SEED: u64 = 0;

/// The steepest angle a search may use: half a degree under the retarget's own limit.
const SEARCH_CEILING_DEG: f64 = MAX_RETARGET_ANGLE_DEG - 0.5;

/// How many times the Shift change is halved while looking for the largest valid part of it.
const PARTIAL_STEPS: usize = 5;

/// The smallest mast a re-anchored follower may get.
#[cfg(test)]
const MIN_FOLLOWER_MAST: f64 = 1e-6;

/// What the cutter chose in the dialog.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchSettings {
    /// What the search favours.
    pub preset: ObjectivePreset,
    /// How far each angle may move either side of its start angle, in degrees.
    pub range_deg: f64,
    /// The evaluation budget of the coordinate stage.
    pub evaluations: usize,
    /// The seed of the search.
    pub seed: u64,
    /// How many ranked alternatives to keep.
    pub keep: usize,
    /// Keep the design's look. On by default.
    ///
    /// The search then only accepts stones in which every facet row keeps its share of its
    /// zone within a fifth and the rows keep their order of steepness, read against the live
    /// design ([`super::look`]), and every option is penalised for drifting from the design's
    /// table size and crown-to-pavilion ratio ([`KEEP_LOOK_WEIGHT`]). When it finds none from a
    /// start that changes the look, it tries again from the largest part of the Shift change
    /// that keeps the look ([`SearchReport::look_start`]); when no valid option keeps the look
    /// even then, it runs without the first rule and the report says so
    /// ([`SearchReport::look_fallback`]).
    pub keep_look: bool,
    /// May the girdle band thicken (up to +10 %) when its corners would otherwise pinch? On by
    /// default. `None` keeps the band as it is.
    pub girdle: Option<GirdleAllowance>,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self::from_choices(0, DEFAULT_RANGE_INDEX, DEFAULT_EFFORT_INDEX)
    }
}

impl SearchSettings {
    /// The settings for the dialog's three combo boxes (a range or effort index past the end
    /// of its list takes the last entry; an objective index past the end takes Balanced).
    #[must_use]
    pub fn from_choices(objective_index: usize, range_index: usize, effort_index: usize) -> Self {
        Self {
            preset: ObjectivePreset::from_index(objective_index),
            range_deg: RANGE_CHOICES_DEG[range_index.min(RANGE_CHOICES_DEG.len() - 1)],
            evaluations: EFFORT_CHOICES[effort_index.min(EFFORT_CHOICES.len() - 1)],
            seed: SEARCH_SEED,
            keep: CANDIDATES_KEPT,
            keep_look: true,
            girdle: Some(GirdleAllowance::standard()),
        }
    }

    /// The optimizer's configuration for these settings, scored under `lighting`.
    #[must_use]
    pub fn config(&self, lighting: LightingPreset) -> OptimizeConfig {
        OptimizeConfig {
            weights: self.preset.weights(),
            seed: self.seed,
            max_evaluations: self.evaluations,
            lighting,
            ..OptimizeConfig::default()
        }
    }

    /// The most evaluations a search with `free_tiers` free angles may spend: the budget
    /// plus the polish stage's own.
    #[must_use]
    pub fn total_steps(&self, free_tiers: usize) -> usize {
        let config = OptimizeConfig {
            max_evaluations: self.evaluations,
            ..OptimizeConfig::default()
        };
        inclusive_max_evaluations_for(
            &config,
            OptimizeOptions::default().keep_candidates,
            free_tiers,
        )
    }
}

/// One sentence on how long a search of `total_steps` evaluations takes, given the measured
/// cost of one (`step_ms`, milliseconds; `None` before it is known).
///
/// A step is one projected proposal (the projection's solves plus one fast optical
/// measurement), which is what [`probe_evaluation`] times; the sentence is a guide, not a
/// bound, because the number of solves a projection needs depends on the proposal.
#[must_use]
pub fn estimate_text(total_steps: usize, step_ms: Option<f64>) -> String {
    step_ms
        .filter(|ms| ms.is_finite() && *ms > 0.0)
        .map_or_else(
            || {
                format!(
                    "Up to {total_steps} steps. The time per step is measured once the change has been checked."
                )
            },
            |ms| {
                let seconds = total_steps as f64 * ms / 1000.0;
                let time = if seconds < 1.0 {
                    "under a second".to_string()
                } else if seconds < 90.0 {
                    format!("about {seconds:.0} s")
                } else {
                    format!("about {:.0} min", seconds / 60.0)
                };
                format!(
                    "Up to {total_steps} steps, {time} at {ms:.0} ms a step, plus a few seconds to score the results."
                )
            },
        )
}

/// Everything a search needs.
#[derive(Debug, Clone, Copy)]
pub struct SearchInputs<'a> {
    /// The live design.
    pub design: &'a Design,
    /// The Shift plan: the target material, the crown policy and the angles the start uses.
    pub plan: &'a RetargetPlan,
    /// The design's current material, if it names one (the first metrics column needs it).
    pub current_gem: Option<&'a GemMaterial>,
    /// The lighting everything is scored under. The desktop dialog always passes
    /// `CANONICAL_LIGHTING_PRESET` (the grading tray), never the viewport's preset.
    pub lighting: LightingPreset,
    /// What the cutter chose.
    pub settings: &'a SearchSettings,
}

/// The angle range one tier may be searched in: `range_deg` either side of `angle_deg`.
///
/// The range is signed like the angle, never closer to the horizontal than the retarget's own
/// minimum and never steeper than [`SEARCH_CEILING_DEG`]. The start angle itself is always
/// inside.
#[must_use]
pub fn angle_bounds(angle_deg: f64, range_deg: f64) -> (f64, f64) {
    let magnitude = angle_deg.abs();
    let low = (magnitude - range_deg).max(MIN_RETARGET_ANGLE_DEG);
    let low = low.min(magnitude);
    let high = (magnitude + range_deg).min(SEARCH_CEILING_DEG);
    let high = high.max(magnitude);
    if angle_deg.is_sign_negative() {
        (-high, -low)
    } else {
        (low, high)
    }
}

/// The least girdle thickness a search result may have, as a fraction of the START stone's:
/// half of the live design's, measured against the start. The gate checks the same half
/// against the live design afterwards.
fn girdle_fraction(original: &StoneAnalysis, start: &StoneAnalysis) -> f64 {
    match (original.girdle_percent, start.girdle_percent) {
        (Some(was), Some(now)) if now > 0.0 => (MIN_GIRDLE_FRACTION * was / now).min(1.0),
        _ => MIN_GIRDLE_FRACTION,
    }
}

/// [`girdle_fraction`] for the girdle's THINNEST point: half of the live design's thinnest
/// point, measured against the start's. A start that is thinner at its corners than the live
/// design (a part of the Shift change) makes the floor a larger share of the start's own
/// figure; one that is thicker, a smaller share.
fn thinnest_fraction(original: &StoneAnalysis, start: &StoneAnalysis) -> f64 {
    match (
        original.girdle_thinnest_percent,
        start.girdle_thinnest_percent,
    ) {
        (Some(was), Some(now)) if now > KNIFE_EDGE_PERCENT => {
            (MIN_GIRDLE_FRACTION * was / now).min(1.0)
        }
        _ => MIN_GIRDLE_FRACTION,
    }
}

/// The two floors the optimizer's guard takes, each applied to its own figure: the overall
/// girdle ([`girdle_fraction`]) and its thinnest point ([`thinnest_fraction`]). The gate holds
/// each to half of the live design's figure, so a result under either would be refused
/// afterwards.
fn guard_fractions(original: &StoneAnalysis, start: &StoneAnalysis) -> GuardFractions {
    GuardFractions {
        overall: girdle_fraction(original, start),
        thinnest: thinnest_fraction(original, start),
    }
}

/// What [`guard_fractions`] found: the share of the start's figure a result must keep.
#[derive(Debug, Clone, Copy, PartialEq)]
struct GuardFractions {
    /// For the overall girdle thickness.
    overall: f64,
    /// For the girdle band's thinnest point.
    thinnest: f64,
}

/// The tiers a search may vary: every crown and pavilion tier with a slope, except the ones
/// that follow a relation.
fn free_candidates(design: &Design) -> Vec<usize> {
    retarget_scope(design)
        .0
        .into_iter()
        .filter(|&index| !design.is_tier_driven(index))
        .collect()
}

/// The least magnitude a pavilion angle may take in the target material.
///
/// Its critical angle plus the margin the live angle has over the critical angle of the
/// current material, at most [`PAVILION_MARGIN_CAP_DEG`] of it. A pavilion that was safe
/// stays as safe as that in the target, so a search cannot trade a window for brilliance.
/// The Shift moves the pavilion only as far as this floor asks
/// ([`super::plan::shift_part`]), so its stone lies on the edge of what a search may try.
#[must_use]
pub fn pavilion_floor_deg(live_angle_deg: f64, n_from: f64, n_to: f64) -> f64 {
    critical_angle_deg(n_to) + tier_margin_deg(live_angle_deg, n_from).min(PAVILION_MARGIN_CAP_DEG)
}

/// `bounds` (signed like the angle `start_deg`) with the low magnitude raised to `floor_deg`,
/// never above the start angle itself, so the start stays inside. A floor that is not finite
/// changes nothing.
fn raise_floor(bounds: (f64, f64), start_deg: f64, floor_deg: f64) -> (f64, f64) {
    if !floor_deg.is_finite() {
        return bounds;
    }
    let floor = floor_deg.min(start_deg.abs());
    if start_deg.is_sign_negative() {
        (bounds.0, bounds.1.min(-floor))
    } else {
        (bounds.0.max(floor), bounds.1)
    }
}

/// The shape target of "Keep the design's look": the live design's table percent and
/// crown-to-pavilion ratio, or `None` when the setting is off.
fn shape_target(settings: &SearchSettings, original: &StoneAnalysis) -> Option<ShapeTarget> {
    settings.keep_look.then_some(ShapeTarget {
        table_percent: original.table_percent,
        crown_to_pavilion: original.crown_to_pavilion,
        weight: KEEP_LOOK_WEIGHT,
    })
}

/// What to give the optimizer, resolved against the start design.
fn search_options(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    start: &Design,
    free: &[usize],
    hinges: &BTreeMap<usize, TierHinge>,
    fractions: GuardFractions,
) -> OptimizeOptions {
    let settings = inputs.settings;
    let mut options = OptimizeOptions {
        vary_anchored: true,
        min_girdle_fraction: Some(fractions.overall),
        min_girdle_thinnest_fraction: Some(fractions.thinnest),
        keep_candidates: settings.keep,
        shape_target: shape_target(settings, original),
        ..OptimizeOptions::default()
    };
    options.anchor_hinges = hinges.iter().map(|(&i, h)| (i, h.point)).collect();
    let blocks = retarget_scope(start).1;
    for &index in free {
        let start_deg = start.tiers[index].angle_deg;
        let mut bounds = angle_bounds(start_deg, settings.range_deg);
        if blocks.get(index) == Some(&Block::Pavilion)
            && let Some(live) = inputs.design.tiers.get(index)
        {
            let floor = pavilion_floor_deg(live.angle_deg, inputs.plan.n_from, inputs.plan.n_to);
            bounds = raise_floor(bounds, start_deg, floor);
        }
        options.angle_bounds.insert(index, bounds);
        if let Some(hinge) = hinges.get(&index) {
            options.anchor_hinges.insert(index, hinge.point);
        }
    }
    options
}

/// The two optical columns that do not depend on the candidate.
struct Columns {
    current_in_current: Option<MetricColumn>,
    current_in_target: Option<MetricColumn>,
}

impl Columns {
    fn measure(inputs: &SearchInputs<'_>, original: &StoneAnalysis) -> Self {
        // Every column measures the stone with its concave tools, as the Compare window does.
        Self {
            current_in_current: inputs
                .current_gem
                .map(|gem| measure_analysis_column(original, gem, inputs.lighting)),
            current_in_target: Some(measure_analysis_column(
                original,
                &inputs.plan.target.gem,
                inputs.lighting,
            )),
        }
    }

    fn metrics(&self, inputs: &SearchInputs<'_>, candidate: &AnalysisResult) -> RetargetMetrics {
        RetargetMetrics {
            current_in_current: self.current_in_current,
            current_in_target: self.current_in_target,
            retargeted_in_target: candidate.as_ref().ok().map(|analysis| {
                measure_analysis_column(analysis, &inputs.plan.target.gem, inputs.lighting)
            }),
        }
    }
}

/// A stone a search starts from.
struct Start {
    /// The stone and what the gate says about it.
    attempt: Attempt,
    /// Where on the Shift change it lies.
    point: StartPoint,
    /// How much of the Shift change it is: `1.0` is the Shift result, `0.0` the design as it is.
    fraction: f64,
}

impl Start {
    /// The full Shift result.
    const fn shift(attempt: Attempt) -> Self {
        Self {
            attempt,
            point: StartPoint::Shift,
            fraction: 1.0,
        }
    }

    /// `fraction` of the Shift change, or the design as it is when no part was found.
    fn part(
        inputs: &SearchInputs<'_>,
        original: &StoneAnalysis,
        found: Option<(f64, Attempt)>,
    ) -> Self {
        match found {
            Some((fraction, attempt)) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "fraction is a bisection point within 0..=1, so the percentage is within 0..=100"
                )]
                let percent = (fraction * 100.0).round() as u32;
                Self {
                    attempt,
                    // A part too small to round to a percent is still a part, not nothing.
                    point: StartPoint::Partial {
                        percent: percent.max(1),
                    },
                    fraction,
                }
            }
            None => Self {
                attempt: Attempt::unchanged(inputs.design, original),
                point: StartPoint::Unchanged,
                fraction: 0.0,
            },
        }
    }

    /// How the stone compares with the look `look`, when it has a look that can be read.
    fn keeps_look(&self, look: &LookBaseline) -> Option<bool> {
        keeps_look(look, &self.attempt)
    }
}

/// Whether the stone of `attempt` keeps the look `look`: every facet row its share of its zone,
/// the rows their order. `None` when the stone has no look that can be read.
fn keeps_look(look: &LookBaseline, attempt: &Attempt) -> Option<bool> {
    let analysis = attempt.analysis.as_ref().ok()?;
    look_report(look, analysis)
        .as_ref()
        .map(pleochroma_cut_core::LookReport::shares_and_order_kept)
}

/// The largest part of the Shift change, at most `upper` of it, whose stone passes the gate and
/// `accepts`, found by halving. `None` when not even a small part does.
fn largest_part(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    upper: f64,
    accepts: &dyn Fn(&Attempt) -> bool,
    should_stop: &dyn Fn() -> bool,
) -> Result<Option<(f64, Attempt)>, SearchError> {
    let (mut low, mut high) = (0.0_f64, upper);
    let mut best: Option<(f64, Attempt)> = None;
    for _ in 0..PARTIAL_STEPS {
        if should_stop() {
            return Err(SearchError::Cancelled);
        }
        let middle = f64::midpoint(low, high);
        let moves = inputs.plan.moving_angles_at(middle);
        match best_attempt(
            inputs.design,
            &moves,
            original,
            inputs.settings.girdle,
            should_stop,
        ) {
            Ok(None) => return Err(SearchError::Cancelled),
            Ok(Some(attempt)) if attempt.reasons.is_empty() && accepts(&attempt) => {
                low = middle;
                best = Some((middle, attempt));
            }
            Ok(Some(_)) | Err(_) => high = middle,
        }
    }
    Ok(best)
}

/// The largest part of the Shift change that passes the gate, found by halving, or the design
/// as it is when not even a small part does.
fn partial_start(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Result<Start, SearchError> {
    let found = largest_part(inputs, original, 1.0, &|_| true, should_stop)?;
    Ok(Start::part(inputs, original, found))
}

/// A second start for a search that keeps the design's look, when `start` itself changes it.
///
/// A search only accepts stones which keep the look `look` and beat its start, so from a start
/// that has left the look already it often finds nothing. The second start is the largest part
/// of the Shift change, up to `start`, that passes the gate and keeps the look, or the design as
/// it is when not even a small part does. `None` when `start` keeps the look, or has none that
/// can be read: there is no other start to try.
fn look_keeping_start(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    look: &LookBaseline,
    start: &Start,
    should_stop: &dyn Fn() -> bool,
) -> Result<Option<Start>, SearchError> {
    if start.keeps_look(look) != Some(false) {
        return Ok(None);
    }
    let keeps = |attempt: &Attempt| keeps_look(look, attempt) == Some(true);
    let found = largest_part(inputs, original, start.fraction, &keeps, should_stop)?;
    Ok(Some(Start::part(inputs, original, found)))
}

/// Picks the start stone: the full Shift result when it is valid, else the largest valid part
/// of it. A Shift that changes no angle starts the search from the design as it is. Also
/// returns the verdict on the full Shift result.
fn choose_start(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Result<(Start, RetargetValidity), SearchError> {
    // The same stone the Shift's own check gives, the floor held (`check::shift_attempt`).
    let shift_verdict = match shift_attempt(
        inputs.design,
        inputs.plan,
        original,
        inputs.settings.girdle,
        should_stop,
    ) {
        Ok(None) => return Err(SearchError::Cancelled),
        Ok(Some(attempt)) => {
            let verdict = RetargetValidity::judged(
                original,
                &attempt.analysis,
                attempt.reasons.clone(),
                attempt.strategy,
            )
            .with_girdle_thickened(attempt.girdle_step);
            if attempt.reasons.is_empty() {
                // A Shift that changes no angle is the design as it is: that is where the
                // search starts, and no option stands for it.
                let start = if inputs.plan.changes_nothing() {
                    Start::part(inputs, original, None)
                } else {
                    Start::shift(attempt)
                };
                return Ok((start, verdict));
            }
            verdict
        }
        Err(error) => {
            let reason = InvalidReason::RelationFails(error.to_string());
            let none: AnalysisResult = Err(reason.clone());
            RetargetValidity::judged(original, &none, vec![reason], RetargetStrategy::AnglesOnly)
        }
    };
    let start = partial_start(inputs, original, should_stop)?;
    Ok((start, shift_verdict))
}

/// Gives every tier that follows a relation, and whose angle moved away from `start`'s, the
/// mast that keeps it on its hinge. `true` when at least one follower got a different mast
/// than the optimizer scored the stone with.
///
/// Test-only reference for the difference between the stone the optimizer scores and one
/// that is corrected afterwards. PRODUCTION DOES NOT CALL IT: the search delivers exactly the
/// authored state the optimizer accepted and validated (`finish_candidate`), and no
/// follower or table correction runs after scoring.
#[cfg(test)]
fn reanchor_followers(
    design: &mut Design,
    start: &Design,
    hinges: &BTreeMap<usize, TierHinge>,
) -> bool {
    use pleochroma_cut_core::design::hinge::mast_through;
    let mut changed = false;
    for index in 0..design.tiers.len() {
        let moved =
            design.tiers[index].angle_deg.to_bits() != start.tiers[index].angle_deg.to_bits();
        if !moved || !design.is_tier_driven(index) {
            continue;
        }
        let Some(hinge) = hinges.get(&index) else {
            continue;
        };
        let MeetConstraint::ScaleReference(before) = design.tiers[index].constraint else {
            continue;
        };
        let mast = mast_through(
            design.tiers[index].angle_deg,
            hinge.azimuth_rad,
            hinge.side,
            hinge.point,
        );
        if mast.is_finite() && mast >= MIN_FOLLOWER_MAST {
            changed |= mast.to_bits() != before.to_bits();
            design.tiers[index].constraint = MeetConstraint::ScaleReference(mast);
        }
    }
    changed
}

/// The numbers of the stone that is delivered: `design` scored the way the optimizer reports
/// its results (full tilt scan, yield blended in, the shape penalty of "Keep the design's
/// look" when it is on), under the settings the search ran with.
fn delivered_numbers(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    design: &Design,
    stone: &StoneAnalysis,
) -> CandidateNumbers {
    let weights = inputs.settings.config(inputs.lighting).weights;
    let scored = score_finished_design(
        design,
        &stone.solved,
        &stone.planes,
        &inputs.plan.target.gem,
        ScoringSetup {
            weights: &weights,
            fidelity: ObjectiveFidelity::Full,
            lighting: inputs.lighting,
        },
        shape_target(inputs.settings, original),
    );
    CandidateNumbers::new(scored.after, scored.score, scored.yield_loss_pct)
}

/// One result of the optimizer as a candidate, or the reasons the gate refused it.
fn finish_candidate(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    start: &Design,
    found: &OptimizeCandidate,
    columns: &Columns,
    girdle_step: Option<f64>,
) -> Result<SearchCandidate, Vec<InvalidReason>> {
    let mut design = start.clone();
    for change in &found.changes {
        if let Some(tier) = design.tiers.get_mut(change.index) {
            tier.angle_deg = change.to_deg;
        }
    }
    for change in &found.mast_changes {
        if let Some(tier) = design.tiers.get_mut(change.index) {
            tier.constraint = MeetConstraint::ScaleReference(change.to_mast);
        }
    }
    fold_relations(&mut design)
        .map_err(|error| vec![InvalidReason::RelationFails(error.to_string())])?;

    let analysis = analyze(&design, false);
    let reasons = judge(inputs.design, original, &analysis);
    if !reasons.is_empty() {
        return Err(reasons);
    }
    // Relations were part of the accepted authored state; no post-search geometry edits.
    let numbers = CandidateNumbers::new(found.after, found.score, found.yield_loss_pct);
    Ok(SearchCandidate {
        preservation: None,
        kind: CandidateKind::Optimized,
        role: None,
        angles: angle_differences(inputs.design, &design),
        anchors: mast_differences(inputs.design, &design),
        validity: RetargetValidity::judged(
            original,
            &analysis,
            Vec::new(),
            RetargetStrategy::Optimized,
        )
        .with_girdle_thickened(girdle_step),
        metrics: columns.metrics(inputs, &analysis),
        numbers,
        design,
    })
}

/// The candidate that stands for a start stone (Shift or a partial Shift), or `None` for the
/// unchanged design. `numbers` are the stone's own.
fn start_candidate(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    start: &Start,
    columns: &Columns,
    numbers: CandidateNumbers,
) -> Option<SearchCandidate> {
    let kind = match start.point {
        StartPoint::Shift => CandidateKind::Shift,
        StartPoint::Partial { percent } => CandidateKind::Partial { percent },
        StartPoint::Unchanged => return None,
    };
    let start = &start.attempt;
    Some(SearchCandidate {
        preservation: None,
        kind,
        role: None,
        angles: angle_differences(inputs.design, &start.design),
        anchors: mast_differences(inputs.design, &start.design),
        validity: RetargetValidity::judged(original, &start.analysis, Vec::new(), start.strategy)
            .with_girdle_thickened(start.girdle_step),
        metrics: columns.metrics(inputs, &start.analysis),
        numbers,
        design: start.design.clone(),
    })
}

/// The live design as a stone, solved with `cancel` wired into the solver.
///
/// A raised flag aborts the solve itself and the solver reports that as a failed solve; the
/// caller asked to stop, so the answer is then `Cancelled`, not "the design is unusable".
fn analyze_original(
    inputs: &SearchInputs<'_>,
    cancel: &AtomicBool,
    should_stop: &dyn Fn() -> bool,
) -> Result<StoneAnalysis, SearchError> {
    let original = super::validity::analyze_controlled(
        inputs.design,
        true,
        &pleochroma::geometry::meet_solver::SolveControl::with_cancel(cancel),
    )
    .map_err(|reason| {
        if should_stop() {
            SearchError::Cancelled
        } else {
            SearchError::Unusable(reason)
        }
    })?;
    if should_stop() {
        return Err(SearchError::Cancelled);
    }
    Ok(original)
}

/// The search's candidates after [`selection::select`], and the reasons for every optimizer
/// result the gate refused.
///
/// The candidates are the start stone's own (when the search did not start from the unchanged
/// design), every optimizer result in `results` that passes the gate, and the stone of `also`
/// when there is one: the start the search left for one that keeps the design's look
/// ([`look_keeping_start`]). It is a valid stone and is offered as it is, with the figures of
/// its own design.
fn ranked_candidates(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    start: &Start,
    start_numbers: CandidateNumbers,
    also: Option<&Start>,
    results: &[OptimizeCandidate],
) -> (Vec<SearchCandidate>, Vec<Vec<InvalidReason>>) {
    let columns = Columns::measure(inputs, original);
    let mut candidates = Vec::new();
    candidates.extend(start_candidate(
        inputs,
        original,
        start,
        &columns,
        start_numbers,
    ));
    if let Some(also) = also
        && let Ok(stone) = &also.attempt.analysis
    {
        let numbers = delivered_numbers(inputs, original, &also.attempt.design, stone);
        candidates.extend(start_candidate(inputs, original, also, &columns, numbers));
    }
    let mut dropped = Vec::new();
    for found in results {
        match finish_candidate(
            inputs,
            original,
            &start.attempt.design,
            found,
            &columns,
            start.attempt.girdle_step,
        ) {
            Ok(candidate) => candidates.push(candidate),
            Err(reasons) => dropped.push(reasons),
        }
    }
    let fair_baseline = delivered_numbers(inputs, original, inputs.design, original);
    let ranked = original
        .preservation
        .as_ref()
        .map_or_else(Vec::new, |baseline| {
            selection::select(
                candidates,
                baseline,
                fair_baseline.score,
                inputs.settings.keep,
                inputs.settings.keep_look,
            )
        });
    (ranked, dropped)
}

/// One run of the optimizer from the start stone, with `on_progress` hearing its counts.
fn run_optimizer(
    inputs: &SearchInputs<'_>,
    start: &Design,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(usize, SearchStage),
) -> Result<OptimizeResult, SearchError> {
    let hooks = SearchHooks {
        cancel: Some(cancel),
        on_progress: Some(on_progress),
        on_start: None,
    };
    let result = optimize_design_with(start, &inputs.plan.target.gem, config, options, &hooks);
    // A run that was cancelled may end in an error of its own; either way it was cancelled.
    if cancel.load(Ordering::Relaxed) {
        return Err(SearchError::Cancelled);
    }
    result.map_err(|error| SearchError::Solve(error.to_string()))
}

/// What one optimizer run found, as the report gives it.
struct Ran {
    /// The numbers of the stone the run started from.
    start_numbers: CandidateNumbers,
    /// The valid options, in the report's order.
    candidates: Vec<SearchCandidate>,
    /// The reasons of every result the gate refused.
    dropped: Vec<Vec<InvalidReason>>,
    /// The evaluations the run spent.
    evaluations: usize,
    /// How many angles the run could vary.
    free_tiers: usize,
}

impl Ran {
    /// Whether at least one of the options keeps the design's look.
    fn keeps_the_look(&self) -> bool {
        self.candidates
            .iter()
            .any(|candidate| candidate.validity.keeps_look() == Some(true))
    }
}

/// One optimizer run from `start` and its ranked options.
///
/// With a `look` the run only accepts stones that keep it. `also` is a start the search left
/// for `start`; its stone is offered among the options ([`ranked_candidates`]).
fn search_from(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    start: &Start,
    look: Option<&Arc<LookBaseline>>,
    also: Option<&Start>,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(usize, SearchStage),
) -> Result<Ran, SearchError> {
    let stone = &start.attempt;
    let start_analysis = stone
        .analysis
        .as_ref()
        .map_err(|reason| SearchError::Unusable(reason.clone()))?;
    let hinges = tier_hinges(&stone.design, &start_analysis.solved);
    let free = free_candidates(&stone.design);
    let mut options = search_options(
        inputs,
        original,
        &stone.design,
        &free,
        &hinges,
        guard_fractions(original, start_analysis),
    );
    options
        .preservation_baseline
        .clone_from(&original.preservation);
    options.preservation_policy =
        pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET;
    let free_tiers = free_tier_indices_with(&stone.design, &options).len();
    // "Keep the design's look": the look to hold to is the live design's, not the start
    // stone's, which the Shift has changed already.
    if let Some(look) = look {
        options.look_guard = Some(LOOK_GUARD);
        options.look_baseline = Some(Arc::clone(look));
    }
    let config = inputs.settings.config(inputs.lighting);
    let result = run_optimizer(
        inputs,
        &stone.design,
        &config,
        &options,
        cancel,
        on_progress,
    )?;
    let start_numbers = CandidateNumbers::new(
        result.outcome.before,
        result.outcome.before_score,
        result.outcome.before_yield_loss_pct,
    );
    let (candidates, dropped) = ranked_candidates(
        inputs,
        original,
        start,
        start_numbers,
        also,
        &result.candidates,
    );
    Ok(Ran {
        start_numbers,
        candidates,
        dropped,
        evaluations: result.outcome.evaluations,
        free_tiers,
    })
}

/// Runs the whole search.
///
/// With "Keep the design's look" ([`SearchSettings::keep_look`]) the optimizer only accepts
/// stones that keep the look of the live design. When it finds none, and the stone it started
/// from (the Shift result, or its largest valid part) had left the look already, it tries again
/// from the largest part of the Shift change that keeps the look
/// ([`SearchReport::look_start`]) and offers the stone it left among the options. When no valid
/// option keeps the look after that, the optimizer runs without that gate, from the first
/// start: a stone that changes the look, and says so, is better than none
/// ([`SearchReport::look_fallback`]). Every run is a run of its own for `on_progress`, which
/// hears its counts from zero again; [`SearchReport::evaluations`] is their sum. So a search
/// runs once when its first run finds a stone that keeps the look, and at most three times.
///
/// `cancel` is read between steps (and handed to the optimizer, which reads it once per tier
/// decision); `on_progress` hears the running evaluation count and the stage. Both are
/// called on the calling thread. The optimizer may use threads of its own (a short-lived pair
/// per tier decision, and one lane per start in a multi-start run), and a projected proposal
/// is several authoring solves, so this call is meant for a worker thread. Cancellation is read
/// between solves, not inside one.
///
/// # Errors
///
/// [`SearchError::Unusable`] when the live design does not solve and close,
/// [`SearchError::Solve`] when the start stone does not solve, [`SearchError::Cancelled`] when
/// `cancel` was raised.
pub fn run_search(
    inputs: &SearchInputs<'_>,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(usize, SearchStage),
) -> Result<SearchReport, SearchError> {
    let should_stop = || cancel.load(Ordering::Relaxed);
    let original = analyze_original(inputs, cancel, &should_stop)?;

    let (start, shift_validity) = choose_start(inputs, &original, &should_stop)?;
    let look = inputs
        .settings
        .keep_look
        .then(|| look_baseline(&original))
        .flatten()
        .map(Arc::new);
    let first = search_from(
        inputs,
        &original,
        &start,
        look.as_ref(),
        None,
        cancel,
        on_progress,
    )?;
    let mut evaluations = first.evaluations;
    let found_none = look.is_some() && !first.keeps_the_look();
    // The search found no stone that keeps the look. When its start had left the look already,
    // that says little: it tries again from the largest part of the Shift change that keeps it.
    let look_start = match &look {
        Some(look) if found_none => {
            look_keeping_start(inputs, &original, look, &start, &should_stop)?
        }
        _ => None,
    };
    let second = match &look_start {
        Some(part) => {
            let ran = search_from(
                inputs,
                &original,
                part,
                look.as_ref(),
                Some(&start),
                cancel,
                on_progress,
            )?;
            evaluations += ran.evaluations;
            ran.keeps_the_look().then_some(ran)
        }
        None => None,
    };
    // Without a facet to vary, a run without the gate would find what the first run did.
    let look_fallback = found_none && second.is_none() && first.free_tiers > 0;
    let look_started = second.is_some();
    let (ran, started) = match second {
        Some(ran) => (ran, look_start.as_ref().unwrap_or(&start)),
        None if look_fallback => {
            let ran = search_from(inputs, &original, &start, None, None, cancel, on_progress)?;
            evaluations += ran.evaluations;
            (ran, &start)
        }
        None => (first, &start),
    };

    Ok(SearchReport {
        start: started.point,
        look_start: look_started,
        shift_validity,
        start_numbers: ran.start_numbers,
        candidates: ran.candidates,
        dropped: ran.dropped,
        evaluations,
        free_tiers: ran.free_tiers,
        keep_look: inputs.settings.keep_look,
        look_fallback,
        baseline: original.preservation,
    })
}

#[cfg(test)]
mod tests;
