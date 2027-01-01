//! The last step of [`optimize_design_with`](super::optimize_design_with).
//!
//! It measures the ending point(s) at full fidelity and turns them into ranked candidates
//! ([`build_result`]). Every scored state is re-validated against the captured meet network
//! first (`score_state`), and `provenance::stamp_result_since` stamps the candidates with the
//! facts of that validation when the state it rebuilds from a candidate is the state that was
//! scored, and validates the rebuilt state itself when it is not.
//!
//! A screening score decides nothing against the start here: the start and every state that can
//! become a candidate are rated at `Full`, and the gate compares those ratings alone (`gate`).
//! A run whose end point passes and is all the request keeps makes two such ratings, the start's
//! and the end point's. At most it makes `keep + 10`: the start, the end point, `keep + 5`
//! states of the pool and three back-off steps, and for a concave design sixteen reverted states
//! more.

use super::{AngleChange, Baseline, OptimizeOutcome, SearchHooks, SearchRunSummary, SearchStage};
use crate::{
    design::Design,
    meet_preservation::{
        MeetPreservationBaseline, PreservationFacts, PreservationPolicy, SolvedGeometry,
        telemetry::PhaseSlot,
    },
    optimize::{
        candidate::{
            ScoredStone, SearchContext, measure_with_tone_cancellable, pattern_penalty,
            shape_penalty, yield_loss_pct,
        },
        look::{LookGuard, LookReport},
        objective::{ObjectiveComponents, ObjectiveFidelity, ToneGoal},
        options::{MastChange, OptimizeCandidate, OptimizeResult},
    },
};
use pleochroma::{
    color::metrics::{FaceUpTone, WorkerSpawnError},
    geometry::meet_solver::MeetConstraint,
};
use std::{cell::Cell, sync::atomic::AtomicBool};

#[cfg(test)]
use crate::optimize::tests::trace;

#[cfg(doc)]
use super::{OptimizeOptions, baseline_report, optimize_design, optimize_design_with};

/// The candidates of a search in rank order: the state as scored, the facts of its validation
/// and the start it was seen on.
type RankedCandidates = Vec<(Design, PreservationFacts, usize)>;

/// One design measured at [`ObjectiveFidelity::Full`].
struct ScoredState {
    after: ObjectiveComponents,
    score: f32,
    yield_loss_pct: f32,
    tone: Option<FaceUpTone>,
    /// The look report of this state against the starting design, measured only for a
    /// free run that asked for look badges.
    look: Option<LookReport>,
    /// The facts of the gate that validated this state against the meet network.
    facts: PreservationFacts,
}

/// A state of the search's pool other than its end point, with the start it was seen on
/// (numbered like [`OptimizeResult::best_start`]).
pub(super) struct Rival {
    pub(super) design: Design,
    pub(super) start: usize,
    /// Its screening score, which orders the pool and settles a tie at `Full`.
    pub(super) screen_score: f32,
}

/// Solves `state` once (the gate that validates it hands the solve back), scores it at
/// [`ObjectiveFidelity::Full`] and blends the yield in -- the measurement [`build_result`]
/// gates every candidate on. `None` if `state` does not solve or fails the gate, or when
/// [`SearchHooks::cancel`] stopped the validating solve or the `Full` sweep (the partial work
/// is dropped, never scored). The end point of the run is no exception: a cancel stops its
/// scoring too, and the run then proposes nothing (see [`build_result`]).
///
/// Reports [`SearchStage::FinalFull`] through `hooks` before the scoring, with
/// `evaluations` unchanged (see [`baseline_report`]). The scoring is as expensive as the
/// baseline's, and the report keeps a progress display from sitting on the last search
/// stage while it runs.
///
/// # Errors
///
/// [`WorkerSpawnError`] when a pose worker thread of the `Full` sweep could not be started: no
/// pose ran, which is not a cancel and not a refusal of the state.
fn score_state(
    state: &Design,
    ctx: &SearchContext,
    hooks: &SearchHooks<'_>,
    evaluations: usize,
) -> Result<Option<ScoredState>, WorkerSpawnError> {
    let failure = Cell::new(None);
    let scored = score_state_noting(state, ctx, hooks, evaluations, &failure);
    failure.take().map_or(Ok(scored), Err)
}

/// [`score_state`]'s body: a spawn failure of the sweep is left in `failure`, with `None`.
fn score_state_noting(
    state: &Design,
    ctx: &SearchContext,
    hooks: &SearchHooks<'_>,
    evaluations: usize,
    failure: &Cell<Option<WorkerSpawnError>>,
) -> Option<ScoredState> {
    hooks.report(evaluations, SearchStage::FinalFull);
    let feasible = ctx.space.feasible.as_ref()?;
    let final_check = feasible
        .baseline
        .telemetry
        .phase_slot(PhaseSlot::FinalChecks);
    // The validating solve is the only solve and arrangement: its tiers, planes, mesh and
    // metrics are those of `state` as passed.
    let SolvedGeometry {
        facts,
        solved,
        planes,
        mesh,
        metrics,
    } = certified_geometry(
        state,
        ctx,
        hooks.cancel,
        &feasible.baseline,
        feasible.policy,
    )?;
    let metrics = Some(metrics);
    let stone = ScoredStone::of(state, &solved, &planes);
    let (yield_metrics, carve_closes) = stone.yield_metrics_checked(&planes, metrics.as_ref());
    if ctx.baseline_warnings.carve_regressed(carve_closes) {
        #[cfg(test)]
        trace::refusal("the concave carve regressed", &carve_closes);
        return None;
    }
    drop(final_check);
    let optics = feasible
        .baseline
        .telemetry
        .phase_slot(PhaseSlot::FullOptics);
    #[cfg(test)]
    let fault = record::start_full_fault(hooks);
    let measured = measure_with_tone_cancellable(
        stone.finished(),
        ctx.material,
        ctx.weights,
        ObjectiveFidelity::Full,
        ctx.lighting,
        hooks.cancel,
    );
    #[cfg(test)]
    let measured = record::end_full_fault(fault, hooks, measured);
    let measured = match measured {
        Ok(measured) => measured,
        Err(error) => {
            failure.set(Some(error));
            None
        }
    };
    #[cfg(test)]
    if measured.is_none() {
        trace::refusal("the Full sweep returned nothing", &"cancelled");
    }
    let (after, tone, tone_loss) = measured?;
    drop(optics);
    let loss = yield_loss_pct(state, yield_metrics.as_ref());
    let mut score =
        ctx.weights
            .loss_beside_pattern(ctx.pattern_term.is_some(), &after, loss, tone_loss);
    if ctx.shape_target.is_some() {
        score += shape_penalty(ctx.shape_target, metrics.as_ref(), &mesh, &planes);
    }
    if ctx.pattern_term.is_some() {
        score += pattern_penalty(
            ctx.pattern_term,
            stone.finished(),
            ctx.material,
            hooks.cancel,
        )?;
    }
    if !score.is_finite() {
        #[cfg(test)]
        trace::refusal("the Full score is not finite", &score);
        return None;
    }
    let look = ctx.look_badges.map(|base| {
        base.report(
            &LookGuard::DEFAULT,
            state,
            &solved,
            None,
            &mesh,
            Some(&facts),
        )
    });
    #[cfg(test)]
    trace::scored(score, loss, &tone, &after);
    Some(ScoredState {
        after,
        score,
        yield_loss_pct: loss,
        tone,
        look,
        facts,
    })
}

/// The gates of [`score_state`] that judge the state's own geometry: the meet network, the
/// shape guard, the look gate and manufacturability.
///
/// The geometry of the validating solve, or `None` when a gate refused the state.
fn certified_geometry(
    state: &Design,
    ctx: &SearchContext,
    cancel: Option<&AtomicBool>,
    baseline: &MeetPreservationBaseline,
    policy: PreservationPolicy,
) -> Option<SolvedGeometry> {
    let validated = baseline.validate_and_solve_with_geometry(state, policy, cancel);
    #[cfg(test)]
    if let Err(error) = &validated {
        trace::refusal("the meet-network gate", &(policy, error));
    }
    let geometry = validated.ok()?;
    if ctx.guard.is_some_and(|guard| {
        !guard.admits(
            state,
            &geometry.solved,
            &geometry.planes,
            &geometry.mesh,
            Some(&geometry.metrics),
        )
    }) {
        #[cfg(test)]
        trace::refusal("the shape guard", &"girdle band or table facet");
        return None;
    }
    if let Some(gate) = ctx.look_gate
        && !gate.baseline.kept_fast(
            gate.guard,
            state,
            &geometry.solved,
            &geometry.planes,
            &geometry.mesh,
        )
    {
        #[cfg(test)]
        trace::refusal("the look gate", &"kept_fast");
        return None;
    }
    let mut warnings = crate::manufacturability::check_manufacturability_flat_with_geometry(
        state,
        &geometry.solved,
        Some(&geometry.mesh),
        Some(&geometry.metrics),
        crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    // Only the few states that can be returned pay for the concave tool checks (empty for a
    // flat design): a tool that newly breaks through, removes a meet or leaves a sliver is a
    // regression like a vanishing facet.
    warnings.extend(crate::manufacturability::check_concave_tools(
        state,
        &geometry.solved,
        crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    if crate::optimize::candidate::manufacturability_regressed(ctx.baseline_warnings, &warnings) {
        #[cfg(test)]
        trace::refusal(
            "manufacturability regressed (baseline counts, warnings of the state)",
            &(ctx.baseline_warnings, &warnings),
        );
        return None;
    }
    Some(geometry)
}

/// Whether a tier's angle was edited. Both values come from the same stored `f64`, so an
/// untouched tier compares bit-equal and any difference is a real edit.
const fn angle_differs(before: f64, after: f64) -> bool {
    before != after
}

/// Every tier whose angle differs between `original` and `state`, except the tiers that
/// follow a relation: their angle is the result of the tiers they read, so applying the
/// change of those moves them, and listing them too would ask for a direct change of an
/// angle the relation owns.
fn angle_changes(original: &Design, state: &Design) -> Vec<AngleChange> {
    original
        .tiers
        .iter()
        .zip(&state.tiers)
        .enumerate()
        .filter_map(|(index, (before_tier, after_tier))| {
            (angle_differs(before_tier.angle_deg, after_tier.angle_deg)
                && !original.is_tier_driven(index))
            .then_some(AngleChange {
                index,
                from_deg: before_tier.angle_deg,
                to_deg: after_tier.angle_deg,
            })
        })
        .collect()
}

/// Every `ScaleReference` tier whose mast differs between `original` and `state`.
fn mast_changes(original: &Design, state: &Design) -> Vec<MastChange> {
    original
        .tiers
        .iter()
        .zip(&state.tiers)
        .enumerate()
        .filter_map(|(index, (before_tier, after_tier))| {
            match (&before_tier.constraint, &after_tier.constraint) {
                (MeetConstraint::ScaleReference(from), MeetConstraint::ScaleReference(to))
                    if from.to_bits() != to.to_bits() =>
                {
                    Some(MastChange {
                        index,
                        from_mast: *from,
                        to_mast: *to,
                    })
                }
                _ => None,
            }
        })
        .collect()
}

/// `state` as a ranked alternative to `original`, or `None` when it changes nothing.
fn candidate_from(
    original: &Design,
    state: &Design,
    scored: &ScoredState,
    ctx: &SearchContext,
) -> Option<OptimizeCandidate> {
    let changes = angle_changes(original, state);
    let masts = mast_changes(original, state);
    if changes.is_empty() && masts.is_empty() {
        #[cfg(test)]
        trace::note("candidate_from: the state changes no angle and no mast: no candidate");
        return None;
    }
    #[cfg(test)]
    trace::note(&format!(
        "candidate_from: a candidate with angle changes {changes:?}, mast changes {masts:?}"
    ));
    Some(OptimizeCandidate {
        provenance: None,
        preservation_baseline: ctx.space.feasible.as_ref().map(|f| f.baseline.clone()),
        changes,
        mast_changes: masts,
        after: scored.after,
        score: scored.score,
        yield_loss_pct: scored.yield_loss_pct,
        tone: scored.tone,
        look: scored.look.clone(),
    })
}

/// Whether `state` differs from `original` in any angle or mast [`candidate_from`] would
/// list.
pub(super) fn changes_something(original: &Design, state: &Design) -> bool {
    !angle_changes(original, state).is_empty() || !mast_changes(original, state).is_empty()
}

/// The tone guarantee of a tone-preset run: a candidate whose tone moved against the
/// goal versus the start (paler under `Deeper`, darker under `Lighter`) never qualifies,
/// whatever its weighted score. No goal (tone weight 0) or an unmeasured tone passes.
fn tone_gate_passes(
    goal: Option<ToneGoal>,
    before: Option<FaceUpTone>,
    after: Option<FaceUpTone>,
) -> bool {
    match (goal, before, after) {
        (Some(goal), Some(before), Some(after)) => goal.not_worse(&before, &after),
        _ => true,
    }
}

/// [`optimize_design_with`]'s "measure the ending point" half: scores `current` and the
/// `rivals` it needs at [`ObjectiveFidelity::Full`] (see [`score_state`]), and diffs each
/// one's tier angles and masts against `design`'s original ones to build the
/// [`OptimizeCandidate`] list.
///
/// A state becomes a candidate when it changes something and its `Full` score is no
/// worse than the starting design's -- the search accepts candidates on the `Fast`
/// objective and the `Full` measurement here is the gate. The end point `current` is
/// scored whenever it differs from `design` (an unchanged end point is the start and never a
/// candidate), and a cancel stops the end point's scoring like any other: the run then ends
/// cancelled with no candidate and reports the design unchanged. The `rivals`
/// (the pool's other states, best fast score first) are
/// scored one by one only while fewer than `keep` candidates have passed the gate, so a
/// run whose states pass pays exactly `keep` scorings and a run whose end point fails
/// tries the pool's fallbacks (see [`OptimizeOptions::pool_capacity`]) before it gives
/// up. No rival is scored once the search was cancelled, and a cancel during the final
/// ratings publishes nothing partial: the outcome is marked cancelled and proposes no change,
/// also when some states had already passed. Candidates are ranked by
/// their `Full` score (ties keep the end point first), and the outcome describes the
/// best one. When every scored state reads worse than the start, the one nearest to passing
/// is taken back toward the start and tried again ([`back_off`]). When no state qualifies
/// after that either, the outcome proposes no change: the design is reported as it is, with
/// the evaluations that were spent.
///
/// Beside the result it returns, for each candidate in rank order, the state as it was scored
/// the facts of its validation and the start it was seen on: what the stamping reuses
/// instead of validating the state again. [`OptimizeResult::best_start`] is the start of the
/// best candidate, not that of the search's `Fast` best.
///
/// The `Fast` and `Full` figures can disagree outright, not just in detail: `Fast` is
/// the table-up pose alone and `Full` the mean over the tilt sweep, so a pavilion turned
/// past the critical angle can halve the face-up windowing while the sweep's mean, which
/// the extreme tilts dominate, barely moves or rises. The fallbacks are what keeps such a
/// run honest without making the search itself pay for `Full` scorings.
///
/// The inputs are [`ResultInputs`].
pub(super) fn build_result(
    inputs: &ResultInputs<'_, '_, '_>,
) -> Result<(OptimizeResult, RankedCandidates), WorkerSpawnError> {
    let ResultInputs {
        design,
        current,
        rivals,
        keep,
        ctx,
        baseline,
        hooks,
        summary,
    } = *inputs;
    let keep = keep.max(1);
    let tone_gate = (ctx.weights.tone_weight > 0.0).then_some(ctx.weights.tone_goal);
    #[cfg(test)]
    trace_start(design, current, rivals, keep, baseline, tone_gate);
    let gate = Gate {
        design,
        ctx,
        baseline,
        tone_goal: tone_gate,
    };
    // Room for the candidates the request keeps, never more than the states there are to
    // score: a library caller may ask for any `keep`.
    let mut passed: Vec<Passed> = Vec::with_capacity(keep.min(rivals.len().saturating_add(1)));
    // The scored states the gate refused for their score alone, each with that score.
    let mut misses: Vec<Miss<'_>> = Vec::new();
    // An end point that changes nothing is the start itself: it can never become a
    // candidate, so it is not scored (a validating solve, a tilt sweep and a tone trace).
    let mut end_point_score = None;
    let mut cancelled = summary.cancelled;
    let mut end_point = None;
    if changes_something(design, current) {
        end_point = score_state(current, ctx, hooks, summary.evaluations)?;
        // A cancel that stopped the end point's scoring leaves the run with nothing to propose.
        cancelled |= end_point.is_none() && hooks.is_cancelled();
    }
    if let Some(end_point) = end_point {
        if gate.clears(&end_point) {
            if let Some(entry) = gate.passed(current, &end_point, summary.best_start) {
                end_point_score = Some(entry.candidate.score);
                passed.push(entry);
            }
        } else if gate.misses_on_score(&end_point) {
            misses.push(Miss::of(&end_point, current, summary.best_start));
        }
    }
    if !cancelled {
        let evaluations = summary.evaluations;
        cancelled = rate_rivals(
            &gate,
            rivals,
            keep,
            evaluations,
            hooks,
            &mut passed,
            &mut misses,
        )?;
    }
    if passed.is_empty() && !cancelled {
        passed.extend(back_off(&gate, &misses, hooks, summary.evaluations)?);
        cancelled = hooks.is_cancelled();
    }
    if passed.is_empty() && !cancelled && !design.concave_tiers.is_empty() {
        passed.extend(revert_refused(
            &gate, current, rivals, keep, summary, hooks,
        )?);
        cancelled = hooks.is_cancelled();
    }
    // A cancel that arrived during the final ratings publishes none of them.
    cancelled |= hooks.is_cancelled();
    if cancelled {
        passed.clear();
        end_point_score = None;
    }
    passed.sort_by(|a, b| a.candidate.score.total_cmp(&b.candidate.score));
    // The candidates in rank order, and for each the state and facts the stamping may reuse.
    let best_start = passed
        .first()
        .map_or(summary.best_start, |entry| entry.start);
    let (candidates, evidence): (
        Vec<OptimizeCandidate>,
        Vec<(Design, PreservationFacts, usize)>,
    ) = passed
        .into_iter()
        .map(|entry| (entry.candidate, (entry.state, entry.facts, entry.start)))
        .unzip();
    #[cfg(test)]
    trace::note(&format!(
        "build_result: {} candidate(s) passed the gate, cancelled {cancelled}",
        candidates.len()
    ));
    let finished = Finish {
        ctx,
        baseline,
        summary,
        cancelled,
        tone_goal: tone_gate,
        end_point_score,
        best_start,
    };
    Ok((ranked_result(candidates, &finished), evidence))
}

/// The inputs of [`build_result`]: the start and end point, the rival pool and the pieces of
/// the search that scores and ranks them.
pub(super) struct ResultInputs<'a, 'b, 'c> {
    /// The design the search started from.
    pub(super) design: &'a Design,
    /// The end point the search reached.
    pub(super) current: &'a Design,
    /// The candidate pool's other states.
    pub(super) rivals: &'a [Rival],
    /// How many candidates the request keeps.
    pub(super) keep: usize,
    /// The search context every state is scored in.
    pub(super) ctx: &'a SearchContext<'b>,
    /// The baseline the gate compares against.
    pub(super) baseline: &'a Baseline,
    /// The caller's hooks.
    pub(super) hooks: &'a SearchHooks<'c>,
    /// The run's summary so far.
    pub(super) summary: &'a SearchRunSummary,
}

/// What [`ranked_result`] reads besides the candidates: the pieces of the finished search.
struct Finish<'a, 'b> {
    ctx: &'a SearchContext<'b>,
    baseline: &'a Baseline,
    summary: &'a SearchRunSummary,
    cancelled: bool,
    tone_goal: Option<ToneGoal>,
    /// The `Full` score of the end point when it became a candidate.
    end_point_score: Option<f32>,
    /// The start the best candidate was seen on.
    best_start: usize,
}

/// The result of a search whose gated `candidates` are ranked: `outcome` and `mast_changes`
/// describe the first of them, and no candidate at all is the unchanged design.
fn ranked_result(candidates: Vec<OptimizeCandidate>, finished: &Finish<'_, '_>) -> OptimizeResult {
    let Finish {
        ctx,
        baseline,
        summary,
        cancelled,
        tone_goal,
        end_point_score,
        best_start,
    } = *finished;
    let Some(best) = candidates.first() else {
        return unchanged_result(ctx, baseline, summary, cancelled, tone_goal);
    };
    // The polish gain belongs to the search's end point: a best that is a rival pool entry
    // did not come from it. Ties keep the end point first, so equal bits mean the end point.
    let best_is_end_point =
        end_point_score.is_some_and(|score| score.to_bits() == best.score.to_bits());
    let outcome = OptimizeOutcome {
        provenance: None,
        before: baseline.before,
        before_score: baseline.before_score,
        before_yield_loss_pct: baseline.before_yield_loss_pct,
        after: best.after,
        after_score: best.score,
        after_yield_loss_pct: best.yield_loss_pct,
        evaluations: summary.evaluations,
        changes: best.changes.clone(),
        cancelled,
        polish_evaluations: summary.polish_evaluations,
        polish_improvement: if best_is_end_point {
            summary.polish_improvement
        } else {
            0.0
        },
    };
    let best_mast_changes = best.mast_changes.clone();
    OptimizeResult {
        outcome,
        mast_changes: best_mast_changes,
        candidates,
        tone_before: baseline.tone_before,
        tone_goal,
        lighting: ctx.lighting,
        starts_run: summary.starts_run,
        best_start,
        keep_look: ctx.look_gate.is_some(),
    }
}

/// The result of a search that found no candidate: the start, with the run's counts.
const fn unchanged_result(
    ctx: &SearchContext,
    baseline: &Baseline,
    summary: &SearchRunSummary,
    cancelled: bool,
    tone_goal: Option<ToneGoal>,
) -> OptimizeResult {
    let mut unchanged = OptimizeResult::unchanged(
        OptimizeOutcome {
            provenance: None,
            before: baseline.before,
            before_score: baseline.before_score,
            before_yield_loss_pct: baseline.before_yield_loss_pct,
            after: baseline.before,
            after_score: baseline.before_score,
            after_yield_loss_pct: baseline.before_yield_loss_pct,
            evaluations: summary.evaluations,
            changes: Vec::new(),
            cancelled,
            polish_evaluations: summary.polish_evaluations,
            polish_improvement: 0.0,
        },
        ctx.lighting,
        baseline.tone_before,
        tone_goal,
    );
    unchanged.starts_run = summary.starts_run;
    unchanged.best_start = summary.best_start;
    unchanged.keep_look = ctx.look_gate.is_some();
    unchanged
}

mod gate;
#[cfg(test)]
mod record;
mod revert;
#[cfg(test)]
mod tests;

#[cfg(test)]
use gate::BACK_OFF_STEPS;
use gate::{Gate, Miss, Passed, back_off, rate_rivals};
#[cfg(test)]
use record::{gate_line, trace_start};
use revert::revert_refused;
