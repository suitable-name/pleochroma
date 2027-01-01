//! Per-candidate evaluation: free-tier selection, the gates a candidate passes before it is
//! scored, and the `+step`/`-step` pair of a free tier.
//!
//! The parent module's "Never proposes geometry that fails to close", "Manufacturability must
//! not regress" and "Where the compute runs" sections explain these gates and the parallel
//! shape.

use super::{
    guard::ShapeGuard,
    look::{LookBaseline, LookGuard},
    objective::{
        ObjectiveComponents, ObjectiveFidelity, ObjectiveWeights, evaluate_objective_finished,
        evaluate_objective_with_observed_tone_finished_threaded,
        evaluate_objective_with_tone_finished_cancellable,
    },
    options::{OptimizeOptions, PatternTerm, ShapeTarget},
    space::SearchSpace,
};
use crate::{
    design::{AlignedMasts, Design},
    manufacturability::{
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability_flat_with_schedule,
    },
    meet_preservation::telemetry::PhaseSlot,
};
use glam::DVec3;
use pleochroma::{
    color::metrics::{FaceUpTone, FinishedStone, WorkerSpawnError},
    geometry::{
        meet_solver::SolvedTier,
        stone_metrics::{
            SolidMesh, SolidMetrics, SolidStatus, StoneProportions, build_solid_mesh,
            build_solid_mesh_and_measure, measure_solid,
        },
    },
    observation::Observation,
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};
use pleochroma_formats::asc::AscSchedule;
use std::borrow::Cow;

pub(super) use super::{pattern_term::pattern_penalty, scored_stone::ScoredStone};

mod warnings;
use warnings::quick_measure_within_tone;
pub(super) use warnings::{BaselineWarningCounts, manufacturability_regressed};

/// A candidate's yield loss, `0.0` to `100.0` (LOWER is better).
///
/// It is `100.0` minus [`crate::yield_metrics::volumetric_yield`]'s percentage, and `0.0`
/// when no solid was measured or the preform does not measure. A measured finished solid
/// whose volume is not positive and finite gives NaN, whether or not the preform measures,
/// and every scoring path refuses it (a non-finite score is a rejection). A candidate that
/// does not close is rejected before this runs.
///
/// Takes the finished solid already measured (`measure_solid` of the finished planes), so a
/// caller that also needs the stone's shape figures measures once.
pub(super) fn yield_loss_pct(design: &Design, finished: Option<&SolidMetrics>) -> f32 {
    yield_loss_pct_with_preform(preform_volume(design), finished)
}

/// The volume of `design`'s preform, `None` when it does not measure.
///
/// A pure function of `design.preform`, which the optimiser never writes (it moves only
/// `angle_deg` and `constraint`), so [`super::optimize_design`] measures it once per run
/// and carries it in the [`SearchContext`] instead of once per candidate.
pub(super) fn preform_volume(design: &Design) -> Option<f64> {
    measure_solid(&design.preform.planes()).map(|metrics| metrics.volume)
}

/// [`yield_loss_pct`] with the preform's volume ([`preform_volume`]) already measured.
pub(super) fn yield_loss_pct_with_preform(
    preform_volume: Option<f64>,
    finished: Option<&SolidMetrics>,
) -> f32 {
    let yield_fraction = match (finished, preform_volume) {
        (Some(f), _) if !(f.volume.is_finite() && f.volume > 0.0) => return f32::NAN,
        (Some(f), Some(p)) => crate::yield_metrics::volumetric_yield(f.volume, p),
        _ => None,
    };
    yield_fraction.map_or(0.0, |y| {
        pleochroma::cast::f64_to_f32(100.0_f64.mul_add(-y, 100.0))
    })
}

/// A stone's table percent and crown-height-to-pavilion-depth ratio, the two figures a
/// [`ShapeTarget`] holds a search to. The ratio is `None` unless both heights are known
/// and the depth is positive.
pub(super) fn shape_figures(
    metrics: &SolidMetrics,
    mesh: &SolidMesh,
    planes: &[(DVec3, f64)],
) -> (Option<f64>, Option<f64>) {
    let proportions = StoneProportions::from_solid(metrics, mesh, planes);
    let ratio = match (proportions.crown_height, proportions.pavilion_depth) {
        (Some(crown), Some(depth)) if depth > 0.0 => Some(crown / depth),
        _ => None,
    };
    (proportions.table_percent, ratio)
}

/// The score penalty of a stone whose solid is `metrics` and `mesh`: `0.0` without a
/// target.
pub(super) fn shape_penalty(
    target: Option<ShapeTarget>,
    metrics: Option<&SolidMetrics>,
    mesh: &SolidMesh,
    planes: &[(DVec3, f64)],
) -> f32 {
    match (target, metrics) {
        (Some(target), Some(metrics)) => {
            let (table, ratio) = shape_figures(metrics, mesh, planes);
            target.penalty(table, ratio)
        }
        _ => 0.0,
    }
}

/// [`shape_penalty`] for a caller without the mesh: builds it, and only when there is a
/// target to read it for. `0.0` when the planes do not close.
pub(super) fn shape_penalty_for_planes(
    target: Option<ShapeTarget>,
    metrics: Option<&SolidMetrics>,
    planes: &[(DVec3, f64)],
) -> f32 {
    if target.is_none() {
        return 0.0;
    }
    match build_solid_mesh(planes) {
        SolidStatus::Closed(mesh) => shape_penalty(target, metrics, &mesh, planes),
        _ => 0.0,
    }
}

/// A finished stone measured the way the optimizer reports its results.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FinishedScore {
    /// The optical measurements at the requested fidelity.
    pub after: ObjectiveComponents,
    /// The internal loss, lower is better (shown to a person as [`super::display_score`]):
    /// [`ObjectiveWeights::score_with_tone`] of `after`, the yield loss and the tone loss,
    /// plus the shape penalty when the request has a target.
    pub score: f32,
    /// The stone's yield loss, `0.0` to `100.0`, lower is better.
    pub yield_loss_pct: f32,
    /// The face-up tone at the table-up pose: measured at [`ObjectiveFidelity::Full`], at `Fast`
    /// only when the weights carry a tone term. `None` also where the tone could not be taken
    /// (an unavailable observation); it is then never a black swatch.
    pub tone: Option<FaceUpTone>,
}

/// The objective components of a finished stone and, when wanted, its face-up tone with
/// the tone loss for `weights`' goal (`0.0` when the tone is not measured).
///
/// The tone is measured when `fidelity` is `Full` (always reported) or the weights carry a
/// tone term; without either it costs nothing and the components are exactly
/// [`evaluate_objective_finished`]'s. The components are rated under the standard;
/// `tone_lighting` lights the tone alone.
pub(super) fn measure_with_tone(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    weights: &ObjectiveWeights,
    fidelity: ObjectiveFidelity,
    tone_lighting: LightingPreset,
) -> (ObjectiveComponents, Option<FaceUpTone>, f32) {
    let weighted = weights.tone_weight > 0.0;
    if weighted || fidelity == ObjectiveFidelity::Full {
        let (components, tone) = evaluate_objective_with_observed_tone_finished_threaded(
            stone,
            material,
            fidelity,
            tone_lighting,
            None,
        );
        let (tone, loss) = tone_and_loss(weights, tone);
        (components, tone, loss)
    } else {
        (
            evaluate_objective_finished(stone, material, fidelity),
            None,
            0.0,
        )
    }
}

/// The tone to report and its loss under `weights`' goal. An unavailable tone is reported as
/// `None` and, when the weights carry a tone term, scores the worst loss (100), so a stone whose
/// tone could not be taken never beats one whose tone was measured.
pub(super) fn tone_and_loss(
    weights: &ObjectiveWeights,
    tone: Observation<FaceUpTone>,
) -> (Option<FaceUpTone>, f32) {
    let weighted = weights.tone_weight > 0.0;
    tone.value
        .map_or((None, if weighted { 100.0 } else { 0.0 }), |tone| {
            let loss = if weighted {
                weights.tone_goal.loss_pct(&tone)
            } else {
                0.0
            };
            (Some(tone), loss)
        })
}

/// [`measure_with_tone`] that stops when `cancel` is set.
///
/// It returns `Ok(None)` when the `Full` sweep was cut short, and its partial work is dropped.
/// With no flag it is [`measure_with_tone`] bit for bit. `Fast` is one pose and never stops.
///
/// # Errors
///
/// [`WorkerSpawnError`] when a pose worker thread could not be started: no pose ran.
pub(super) fn measure_with_tone_cancellable(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    weights: &ObjectiveWeights,
    fidelity: ObjectiveFidelity,
    tone_lighting: LightingPreset,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Option<(ObjectiveComponents, Option<FaceUpTone>, f32)>, WorkerSpawnError> {
    // Without a flag nothing can stop the sweep: the plain, ungated path.
    let Some(flag) = cancel else {
        return Ok(Some(measure_with_tone(
            stone,
            material,
            weights,
            fidelity,
            tone_lighting,
        )));
    };
    let weighted = weights.tone_weight > 0.0;
    if weighted || fidelity == ObjectiveFidelity::Full {
        let Some((components, tone)) = evaluate_objective_with_tone_finished_cancellable(
            stone,
            material,
            fidelity,
            tone_lighting,
            None,
            &|| flag.load(std::sync::atomic::Ordering::Relaxed),
        )?
        else {
            return Ok(None);
        };
        let (tone, loss) = tone_and_loss(weights, tone);
        Ok(Some((components, tone, loss)))
    } else {
        Ok(Some((
            evaluate_objective_finished(stone, material, fidelity),
            None,
            0.0,
        )))
    }
}

/// How [`score_finished_design`] measures and weighs a stone: the three inputs that choose
/// the figures, and that a caller keeps fixed across the designs it scores.
#[derive(Debug, Clone, Copy)]
pub struct ScoringSetup<'a> {
    /// The objective weights; the ones the search ran with, so the score is comparable with
    /// the search's.
    pub weights: &'a ObjectiveWeights,
    /// How thorough the optical measurement is ([`ObjectiveFidelity::Full`] for the end
    /// points the optimizer reports).
    pub fidelity: ObjectiveFidelity,
    /// The lighting the run toned under. The rating is always under the standard.
    pub lighting: LightingPreset,
}

/// Scores a design whose planes the caller already has, as the optimizer scores the end
/// points it reports (`setup.fidelity` [`ObjectiveFidelity::Full`] for those).
///
/// For a caller that changes a design after the search (for example by re-anchoring tiers
/// that follow a relation) and needs the figures of the design it delivers. `planes` are
/// [`Design::planes_from_solved`] of `solved`. Concave tools are cut out of them
/// ([`Design::tools_for_scoring`]), and frosted facets and girdle scatter light
/// ([`Design::facet_finishes_from_solved`]). `setup.weights` must be the search's, so the
/// score is comparable. With a `shape_target` the score carries the same penalty for drifting
/// from the target's table size and crown-to-pavilion ratio.
#[must_use]
pub fn score_finished_design(
    design: &Design,
    solved: &[SolvedTier],
    planes: &[(DVec3, f64)],
    material: &GemMaterial,
    setup: ScoringSetup<'_>,
    shape_target: Option<ShapeTarget>,
) -> FinishedScore {
    let ScoringSetup {
        weights,
        fidelity,
        lighting,
    } = setup;
    let stone = ScoredStone::of(design, solved, planes);
    let (after, tone, tone_loss) =
        measure_with_tone(stone.finished(), material, weights, fidelity, lighting);
    let metrics = measure_solid(planes);
    let loss = yield_loss_pct(
        design,
        stone.yield_metrics(planes, metrics.as_ref()).as_ref(),
    );
    let mut score = weights.score_with_tone(&after, loss, tone_loss);
    if shape_target.is_some() {
        score += shape_penalty_for_planes(shape_target, metrics.as_ref(), planes);
    }
    FinishedScore {
        after,
        score,
        yield_loss_pct: loss,
        tone,
    }
}

/// Every tier index this optimizer may move under the default [`OptimizeOptions`].
///
/// By default only independent meet-derived angles are free. See
/// [`free_tier_indices_with`] for requests that also vary anchored tiers.
///
/// **Horizontal tiers** (the table at `+0.0`, the culet at `-0.0`) are never free: a
/// horizontal facet has no angle to optimize, and a step off zero would move the
/// facet to a side of the girdle it was not authored on.
///
/// **Vertical tiers** (at or beyond [`MAX_SAFE_CANDIDATE_ANGLE_DEG`], such as a girdle
/// facet at `-90.0`) are never free: [`candidate_angle_is_safe`] rejects every angle for
/// them. [`build_free_angle_candidate`] is all-or-nothing, so one such tier in `free` would
/// make every polish point fail. A vertical facet is the girdle, so there is nothing to
/// optimize there.
#[must_use]
pub fn free_tier_indices(design: &Design) -> Vec<usize> {
    free_tier_indices_with(design, &OptimizeOptions::default())
}

/// [`free_tier_indices`] for a request that may also vary anchored tiers.
///
/// With [`OptimizeOptions::vary_anchored`] on, a pinned mast needs a finite hinge.
/// A tier with a target can turn by angle alone. The solver resolves its depth
/// from the target and leaves its stored mast untouched. [`OptimizeOptions::may_vary`]
/// also checks the selection, safe angles and fixed bounds.
///
/// A tier whose angle follows a relation ([`Design::is_tier_driven`]) is never free,
/// whatever its constraint: its angle is the result of other tiers' angles, so the search
/// moves the tiers it reads and the relation moves it.
#[must_use]
pub fn free_tier_indices_with(design: &Design, options: &OptimizeOptions) -> Vec<usize> {
    (0..design.tiers.len())
        .filter(|&index| options.may_vary(design, index))
        .collect()
}

/// Facet angles at or beyond this magnitude are too close to vertical to be safe.
///
/// `classify_blocks` reads the girdle class from `|angle_deg.cos()|`, so a candidate this
/// close to vertical risks losing its crown or pavilion anchor. `89.5` leaves a
/// half-degree margin.
pub const MAX_SAFE_CANDIDATE_ANGLE_DEG: f64 = 89.5;

/// Angles closer to zero than this are horizontal (the table, the culet): never free. The
/// threshold of [`crate::design::is_horizontal_angle`].
#[cfg(test)]
pub(super) const MIN_VARIABLE_ANGLE_DEG: f64 = 1e-9;

/// Whether a tier authored at `angle_deg` may be moved at all: neither horizontal
/// ([`crate::design::is_horizontal_angle`]) nor vertical (`|angle| >= 89.5`). A non-finite
/// angle may not.
///
/// Public so a front end can list the tiers a run could move (an angle-range table)
/// without repeating the rule.
#[must_use]
pub fn angle_is_variable(angle_deg: f64) -> bool {
    !crate::design::is_horizontal_angle(angle_deg) && angle_deg.abs() < MAX_SAFE_CANDIDATE_ANGLE_DEG
}

/// Whether a tier's candidate angle is safe to attempt, given its `original_deg`.
///
/// Unsafe when the candidate is not finite or its magnitude reaches
/// [`MAX_SAFE_CANDIDATE_ANGLE_DEG`] (the same bound [`angle_is_variable`] uses, so a tier
/// is never stepped onto an angle that freezes it), when it lands on the girdle plane (`0.0`,
/// either sign), or when its sign differs from the original's.
///
/// The sign bit of `angle_deg` picks a tier's crown or pavilion side. Crossing or landing
/// on zero can therefore remove a block's scale anchor or move a facet to the other block.
/// This holds for every tier: a table at `+0.0` stays on the crown side and a culet at
/// `-0.0` on the pavilion side. Horizontal tiers are never free ([`free_tier_indices`]).
#[must_use]
pub(super) fn candidate_angle_is_safe(original_deg: f64, candidate_deg: f64) -> bool {
    if !candidate_deg.is_finite() || candidate_deg.abs() >= MAX_SAFE_CANDIDATE_ANGLE_DEG {
        return false;
    }
    candidate_deg != 0.0 && candidate_deg.is_sign_negative() == original_deg.is_sign_negative()
}

/// One candidate's fully-evaluated outcome: either rejected outright (unsolvable,
/// non-closed, a manufacturability regression, or a lost girdle), or accepted with
/// its [`ObjectiveFidelity::Fast`] score and exact accepted authored state.
pub(super) enum CandidateOutcome {
    Rejected,
    Accepted { score: f32, design: Box<Design> },
}

/// Scores `design` at [`ObjectiveFidelity::Fast`] if it passes every gate.
///
/// It solves `design`, checks closure, the shape guard and manufacturability against
/// `baseline_warnings`, scores under the standard and tones under `lighting`. Tests use this
/// form; the search goes through [`evaluate_in_context`].
///
/// The plane list, mesh and solid measurement are built once and shared by the guard, the
/// manufacturability gate, the score and the shape penalty. `preform_volume` is
/// [`preform_volume`] of `design`, measured once per run by the caller.
#[cfg(any(test, doc))]
pub(super) fn evaluate_candidate(design: &Design, scoring: &Scoring<'_>) -> CandidateOutcome {
    evaluate_candidate_controlled(Cow::Borrowed(design), None, scoring)
}

/// The fixed settings of one candidate evaluation: what the search takes from its
/// [`SearchContext`] and the tests set by hand.
pub(super) struct Scoring<'a> {
    pub(super) material: &'a GemMaterial,
    pub(super) weights: &'a ObjectiveWeights,
    pub(super) baseline_warnings: &'a BaselineWarningCounts,
    pub(super) lighting: LightingPreset,
    pub(super) guard: Option<&'a ShapeGuard>,
    pub(super) look: Option<LookGate<'a>>,
    pub(super) shape_target: Option<ShapeTarget>,
    pub(super) pattern_term: Option<PatternTerm>,
    pub(super) preform_volume: Option<f64>,
    pub(super) cancel: Option<&'a std::sync::atomic::AtomicBool>,
    pub(super) telemetry: Option<&'a crate::meet_preservation::telemetry::Telemetry>,
}

#[cfg(any(test, doc))]
impl<'a> Scoring<'a> {
    /// The settings a test gives [`evaluate_candidate`]: no look gate, pattern term,
    /// cancellation or telemetry.
    pub(super) const fn for_test(
        material: &'a GemMaterial,
        weights: &'a ObjectiveWeights,
        baseline_warnings: &'a BaselineWarningCounts,
        lighting: LightingPreset,
        guard: Option<&'a ShapeGuard>,
        shape_target: Option<ShapeTarget>,
        preform_volume: Option<f64>,
    ) -> Self {
        Self {
            material,
            weights,
            baseline_warnings,
            lighting,
            guard,
            look: None,
            shape_target,
            pattern_term: None,
            preform_volume,
            cancel: None,
            telemetry: None,
        }
    }
}

/// The planes, closed mesh and metrics of one arrangement walk of a design, as the gate
/// that certified it measured them, with the geometry schedule the planes were built from.
pub(super) struct CertifiedMesh {
    pub(super) planes: Vec<(DVec3, f64)>,
    pub(super) mesh: SolidMesh,
    pub(super) metrics: SolidMetrics,
    /// The schedule the gate's planes were built from: the flat checks read it instead of
    /// building the same schedule again.
    pub(super) schedule: AscSchedule,
}

/// What certified a candidate: its solve and, when the gate handed it over, the arrangement
/// of the same solve, so the evaluation neither solves nor arranges it again.
pub(super) struct Certified {
    pub(super) solved: Vec<SolvedTier>,
    pub(super) geometry: Option<CertifiedMesh>,
}

/// [`evaluate_candidate`] with the cancellation flag and telemetry of a running search.
///
/// `presolved` is the solve (and arrangement) of exactly `design` that certified it, as
/// `FeasibleSpace::project_certified` returns them with the projected design; `None` solves
/// `design` here. A `presolved` without geometry arranges the solve here. Pass it only
/// straight from the call that produced it, never across a mutation of `design`.
///
/// An accepted candidate carries the design: an owned `design` moves into the outcome, a
/// borrowed one is cloned there.
///
/// A certified candidate whose gate handed over its geometry is arranged by the gate alone: this
/// function makes one arrangement walk fewer than for the same design without it.
pub(super) fn evaluate_candidate_controlled(
    design: Cow<'_, Design>,
    presolved: Option<Certified>,
    scoring: &Scoring<'_>,
) -> CandidateOutcome {
    let Scoring {
        material,
        weights,
        baseline_warnings,
        lighting: _,
        guard,
        look,
        shape_target,
        pattern_term,
        preform_volume,
        cancel,
        telemetry,
    } = *scoring;
    let solve_timer = telemetry.map(|t| t.phase_slot(PhaseSlot::Solve));
    let (solved, certified_mesh) = if let Some(certified) = presolved {
        (certified.solved, certified.geometry)
    } else {
        let Ok(solved) = design.solve_with(&cancel.map_or_else(
            pleochroma::geometry::meet_solver::SolveControl::default,
            pleochroma::geometry::meet_solver::SolveControl::with_cancel,
        )) else {
            return CandidateOutcome::Rejected;
        };
        (solved, None)
    };
    drop(solve_timer);
    let Some(EvaluatedGeometry {
        planes,
        mesh,
        metrics,
        schedule,
    }) = evaluated_geometry(&design, &solved, certified_mesh)
    else {
        return CandidateOutcome::Rejected;
    };
    if let Some(guard) = guard
        && !guard.admits(&design, &solved, &planes, &mesh, metrics.as_ref())
    {
        return CandidateOutcome::Rejected;
    }
    if let Some(gate) = look
        && !gate
            .baseline
            .kept_fast(gate.guard, &design, &solved, &planes, &mesh)
    {
        return CandidateOutcome::Rejected;
    }
    // The flat checks only: the concave tool checks are outside the gate (see
    // `candidate_warnings`), and every candidate is a new stone, so they would never hit the
    // check cache.
    let warnings = check_manufacturability_flat_with_schedule(
        &design,
        &solved,
        &schedule,
        Some(&mesh),
        metrics.as_ref(),
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    if manufacturability_regressed(baseline_warnings, &warnings) {
        return CandidateOutcome::Rejected;
    }
    // The stone with its concave tools and its facet finishes (none for a flat polished
    // design), as every scoring path measures it.
    let stone = ScoredStone::of(&design, &solved, &planes);
    // A carve that closed at the start must keep closing: the flat figures standing in for a
    // failed carve would read a better yield than the carved start.
    let (yield_metrics, carve_closes) = stone.yield_metrics_checked(&planes, metrics.as_ref());
    if baseline_warnings.carve_regressed(carve_closes) {
        return CandidateOutcome::Rejected;
    }
    let _optics = telemetry.map(|t| t.phase_slot(PhaseSlot::FastOptics));
    let Some((components, tone_loss)) = quick_measure_within_tone(stone.finished(), scoring) else {
        return CandidateOutcome::Rejected;
    };
    let mut score = weights.loss_beside_pattern(
        pattern_term.is_some(),
        &components,
        yield_loss_pct_with_preform(preform_volume, yield_metrics.as_ref()),
        tone_loss,
    );
    if shape_target.is_some() {
        score += shape_penalty(shape_target, metrics.as_ref(), &mesh, &planes);
    }
    if pattern_term.is_some() {
        // A stopped trace is a cancelled search: the candidate is not scored.
        let Some(penalty) = pattern_penalty(pattern_term, stone.finished(), material, cancel)
        else {
            return CandidateOutcome::Rejected;
        };
        score += penalty;
    }
    if !score.is_finite() {
        return CandidateOutcome::Rejected;
    }
    CandidateOutcome::Accepted {
        score,
        design: Box::new(design.into_owned()),
    }
}

/// The arrangement one candidate evaluation reads: the planes, the closed mesh and metrics,
/// and the geometry schedule the planes were built from.
struct EvaluatedGeometry {
    planes: Vec<(DVec3, f64)>,
    mesh: SolidMesh,
    metrics: Option<SolidMetrics>,
    schedule: AscSchedule,
}

/// [`EvaluatedGeometry`] of one candidate evaluation: the gate's arrangement when it handed one
/// over with the solve, else built here from `solved` with one schedule for both the planes
/// and the flat checks' facet boundaries. `None` when `solved` does not fit `design` or
/// the planes do not close.
fn evaluated_geometry(
    design: &Design,
    solved: &[SolvedTier],
    certified: Option<CertifiedMesh>,
) -> Option<EvaluatedGeometry> {
    if let Some(certified) = certified {
        return Some(EvaluatedGeometry {
            planes: certified.planes,
            mesh: certified.mesh,
            metrics: Some(certified.metrics),
            schedule: certified.schedule,
        });
    }
    let masts = AlignedMasts::new(design, solved)?;
    let schedule = design.geometry_schedule_from_solved(masts.as_slice());
    let planes = design.planes_from_schedule(&schedule);
    // One arrangement for the mesh and the measures.
    let (SolidStatus::Closed(mesh), metrics) = build_solid_mesh_and_measure(&planes) else {
        return None;
    };
    Some(EvaluatedGeometry {
        planes,
        mesh,
        metrics,
        schedule,
    })
}

#[cfg(test)]
pub(super) mod context_evaluations;

/// [`evaluate_candidate_controlled`] with every fixed input taken from `ctx`. With a
/// feasible space the design is first projected, and the projection's solve is reused.
pub(super) fn evaluate_in_context(design: &Design, ctx: &SearchContext) -> CandidateOutcome {
    #[cfg(test)]
    context_evaluations::bump();
    let (design, presolved) = if let Some(feasible) = &ctx.space.feasible {
        // The projection's accepting `assess` already solved and arranged this exact design:
        // take its tiers, planes and mesh instead of building them again. The projected
        // design is ours, so an accepted outcome takes it without a copy.
        let Some((candidate, certified)) =
            feasible.project_certified(design, ctx.space, ctx.cancel)
        else {
            return CandidateOutcome::Rejected;
        };
        (Cow::Owned(candidate), Some(certified))
    } else {
        (Cow::Borrowed(design), None)
    };
    let scoring = Scoring {
        material: ctx.material,
        weights: ctx.weights,
        baseline_warnings: ctx.baseline_warnings,
        lighting: ctx.lighting,
        guard: ctx.guard,
        look: ctx.look_gate,
        shape_target: ctx.shape_target,
        pattern_term: ctx.pattern_term,
        preform_volume: ctx.preform_volume,
        cancel: ctx.cancel,
        telemetry: ctx
            .space
            .feasible
            .as_ref()
            .map(|f| f.baseline.telemetry.as_ref()),
    };
    evaluate_candidate_controlled(design, presolved, &scoring)
}

/// Builds a candidate [`Design`] from `base` with every tier index in `free` set to
/// the correspondingly-positioned angle in `angles` (an anchored tier's mast follows
/// its hinge, see [`SearchSpace::write_angle`]). `None` if some tier has no usable
/// mast. No safety or bounds check: the caller vouches for `angles`.
#[must_use]
pub(super) fn apply_free_angles(
    base: &Design,
    free: &[usize],
    angles: &[f64],
    space: &SearchSpace,
) -> Option<Design> {
    let mut candidate = base.clone();
    for (&tier_index, &angle) in free.iter().zip(angles) {
        if candidate.tiers[tier_index].angle_deg.to_bits() == angle.to_bits() {
            continue;
        }
        if !space.write_angle(&mut candidate, tier_index, angle) {
            return None;
        }
    }
    Some(candidate)
}

/// Builds a candidate [`Design`] from `base` with the tiers in `free` set to `angles`.
///
/// `angles` pairs positionally with `free`. The search's descent and polish stages both use
/// this to turn an angle vector into a design to score.
///
/// Each angle is checked against [`candidate_angle_is_safe`] relative to its entry in
/// `reference` (the angle vector the stage started from, not necessarily `base`'s own angle)
/// and against the tier's bounds before `base` is cloned. An unsafe or out-of-bounds point is
/// rejected, never clamped ([`super::OptimizeOptions::angle_bounds`]).
#[must_use]
pub(super) fn build_free_angle_candidate(
    base: &Design,
    free: &[usize],
    reference: &[f64],
    angles: &[f64],
    space: &SearchSpace,
) -> Option<Design> {
    let all_safe = angles.iter().zip(reference).zip(free).all(
        |((&candidate_deg, &reference_deg), &tier_index)| {
            candidate_angle_is_safe(reference_deg, candidate_deg)
                && space.contains(tier_index, candidate_deg)
        },
    );
    if !all_safe {
        return None;
    }
    apply_free_angles(base, free, angles, space)
}

/// Everything [`evaluate_candidate_pair`] needs that stays fixed across the whole
/// search, bundled purely to keep that function's (and [`super::optimize_design`]'s)
/// argument count reasonable.
pub(super) struct SearchContext<'a> {
    pub(super) cancel: Option<&'a std::sync::atomic::AtomicBool>,
    pub(super) material: &'a GemMaterial,
    pub(super) weights: &'a ObjectiveWeights,
    pub(super) baseline_warnings: &'a BaselineWarningCounts,
    /// The lighting the run toned under. Every candidate is scored under the standard.
    pub(super) lighting: LightingPreset,
    /// The angle bounds and hinges of this run.
    pub(super) space: &'a SearchSpace,
    /// The girdle/table guard, when the request asked for one.
    pub(super) guard: Option<&'a ShapeGuard>,
    /// The table size and ratio every score is penalised for drifting from, when the
    /// request asked for it.
    pub(super) shape_target: Option<ShapeTarget>,
    /// The pattern term every score pays, when the request asked for one and its weight is
    /// active ([`OptimizeOptions::active_pattern_term`]).
    pub(super) pattern_term: Option<PatternTerm>,
    /// The starting design's preform volume ([`preform_volume`]), measured once per run: the
    /// search never writes `design.preform`, so every candidate shares it.
    pub(super) preform_volume: Option<f64>,
    /// The look gate of a keep-look run: every candidate must keep the starting design's look.
    pub(super) look_gate: Option<LookGate<'a>>,
    /// The starting look, when the final scoring measures a look report for every candidate
    /// (free mode with [`OptimizeOptions::look_badges`]).
    pub(super) look_badges: Option<&'a LookBaseline>,
}

/// The settings and the starting measurements of a keep-look run's look gate.
#[derive(Clone, Copy)]
pub(super) struct LookGate<'a> {
    pub(super) guard: &'a LookGuard,
    pub(super) baseline: &'a LookBaseline,
}

mod pair;
pub(super) use pair::{SurvivorEvaluation, evaluate_candidate_pair};
#[cfg(test)]
pub(super) use pair::{evaluate_survivors, select_candidate_directions};

#[cfg(test)]
mod scoring_tests;
#[cfg(test)]
mod solve_tests;

#[cfg(test)]
mod gate_tests;
