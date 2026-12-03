//! The last step of [`optimize_design_with`](super::optimize_design_with).
//!
//! It measures the ending point(s) at full fidelity and turns them into ranked candidates
//! ([`build_result`]). Every scored state is re-validated against the captured meet network
//! first (`score_state`), and `provenance::stamp_result_since` stamps the candidates with the
//! facts of that validation when the state it rebuilds from a candidate is the state that was
//! scored, and validates the rebuilt state itself when it is not.

use super::{AngleChange, Baseline, OptimizeOutcome, SearchHooks, SearchRunSummary, SearchStage};
use crate::{
    design::Design,
    meet_preservation::{
        MeetPreservationBaseline, PreservationFacts, PreservationPolicy, SolvedGeometry,
        telemetry::PhaseSlot,
    },
    optimize::{
        candidate::{
            CandidateOutcome, ScoredStone, SearchContext, build_free_angle_candidate,
            evaluate_in_context, measure_with_tone_cancellable, pattern_penalty, shape_penalty,
            yield_loss_pct,
        },
        look::{LookGuard, LookReport},
        objective::{ObjectiveComponents, ObjectiveFidelity, ToneGoal},
        options::{MastChange, OptimizeCandidate, OptimizeResult},
    },
};
use pleochroma::{color::metrics::FaceUpTone, geometry::meet_solver::MeetConstraint};

#[cfg(test)]
use crate::optimize::tests::trace;

#[cfg(doc)]
use super::{OptimizeOptions, baseline_report, optimize_design, optimize_design_with};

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

/// A state that passed the `Full` gate: the candidate it becomes, the design as it was scored
/// and the facts its validation gave.
struct Passed {
    candidate: OptimizeCandidate,
    state: Design,
    facts: PreservationFacts,
}

/// Solves `state` once (the gate that validates it hands the solve back), scores it at
/// [`ObjectiveFidelity::Full`] and blends the yield in -- the measurement [`build_result`]
/// gates every candidate on. `None` if `state` does not solve or fails the gate, or, with
/// `allow_cancel`, when [`SearchHooks::cancel`] stopped the `Full` sweep (the partial sweep
/// is dropped, never scored). The accepted incumbent passes `allow_cancel: false`: it is
/// finished even after a cancellation.
///
/// Reports [`SearchStage::FinalFull`] through `hooks` before the scoring, with
/// `evaluations` unchanged (see [`baseline_report`]). The scoring is as expensive as the
/// baseline's, and the report keeps a progress display from sitting on the last search
/// stage while it runs.
fn score_state(
    state: &Design,
    ctx: &SearchContext,
    hooks: &SearchHooks<'_>,
    evaluations: usize,
    allow_cancel: bool,
) -> Option<ScoredState> {
    hooks.report(evaluations, SearchStage::FinalFull);
    let feasible = ctx.space.feasible.as_ref()?;
    // The accepted incumbent is finished even after a cancellation; the caller skips the
    // remaining rivals then.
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
    } = certified_geometry(state, ctx, &feasible.baseline, feasible.policy)?;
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
    let measured = measure_with_tone_cancellable(
        stone.finished(),
        ctx.material,
        ctx.weights,
        ObjectiveFidelity::Full,
        ctx.lighting,
        if allow_cancel { hooks.cancel } else { None },
    );
    #[cfg(test)]
    if measured.is_none() {
        trace::refusal("the Full sweep returned nothing", &"cancelled");
    }
    let (after, tone, tone_loss) = measured?;
    drop(optics);
    let loss = yield_loss_pct(state, yield_metrics.as_ref());
    let mut score = ctx.weights.score_with_tone(&after, loss, tone_loss);
    if ctx.shape_target.is_some() {
        score += shape_penalty(ctx.shape_target, metrics.as_ref(), &mesh, &planes);
    }
    if ctx.pattern_term.is_some() {
        // The accepted incumbent is finished even after a cancellation, like its Full sweep.
        let cancel = if allow_cancel { hooks.cancel } else { None };
        score += pattern_penalty(
            ctx.pattern_term,
            stone.finished(),
            ctx.material,
            ctx.lighting,
            cancel,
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
            &planes,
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
    baseline: &MeetPreservationBaseline,
    policy: PreservationPolicy,
) -> Option<SolvedGeometry> {
    let validated = baseline.validate_and_solve_with_geometry(state, policy, None);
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
    let warnings = crate::manufacturability::check_manufacturability_flat_with_geometry(
        state,
        &geometry.solved,
        Some(&geometry.mesh),
        Some(&geometry.metrics),
        crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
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
#[expect(
    clippy::float_cmp,
    reason = "exact comparison of an unedited copy of the same stored angle"
)]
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
fn changes_something(original: &Design, state: &Design) -> bool {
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
/// candidate), and the accepted end point is finished even after a cancellation: that scoring
/// cannot be stopped, so a cancel that arrives during it takes effect after it. The `rivals`
/// (the pool's other states, best fast score first) are
/// scored one by one only while fewer than `keep` candidates have passed the gate, so a
/// run whose states pass pays exactly `keep` scorings and a run whose end point fails
/// tries the pool's fallbacks (see [`OptimizeOptions::pool_capacity`]) before it gives
/// up. No rival is scored once the search was cancelled; a cancel that arrives between
/// two scorings drops the rest and marks the outcome cancelled. Candidates are ranked by
/// their `Full` score (ties keep the end point first), and the outcome describes the
/// best one. When every scored state reads worse than the start, the one nearest to passing
/// is taken back toward the start and tried again ([`back_off`]). When no state qualifies
/// after that either, the outcome proposes no change: the design is reported as it is, with
/// the evaluations that were spent.
///
/// Beside the result it returns, for each candidate in rank order, the state as it was scored
/// and the facts of its validation: what the stamping reuses instead of validating the state
/// again.
///
/// The `Fast` and `Full` figures can disagree outright, not just in detail: `Fast` is
/// the table-up pose alone and `Full` the mean over the tilt sweep, so a pavilion turned
/// past the critical angle can halve the face-up windowing while the sweep's mean, which
/// the extreme tilts dominate, barely moves or rises. The fallbacks are what keeps such a
/// run honest without making the search itself pay for `Full` scorings.
#[expect(
    clippy::too_many_arguments,
    reason = "the finish of one search: its inputs are the search's own pieces, bundled already"
)]
pub(super) fn build_result(
    design: &Design,
    current: &Design,
    rivals: &[Design],
    keep: usize,
    ctx: &SearchContext,
    baseline: &Baseline,
    hooks: &SearchHooks<'_>,
    summary: &SearchRunSummary,
) -> (OptimizeResult, Vec<(Design, PreservationFacts)>) {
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
    let mut misses: Vec<(f32, &Design)> = Vec::new();
    // An end point that changes nothing is the start itself: it can never become a
    // candidate, so it is not scored (a validating solve, a tilt sweep and a tone trace).
    let mut end_point_score = None;
    if changes_something(design, current)
        && let Some(end_point) = score_state(current, ctx, hooks, summary.evaluations, false)
    {
        if gate.clears(&end_point) {
            if let Some(entry) = gate.passed(current, &end_point) {
                end_point_score = Some(entry.candidate.score);
                passed.push(entry);
            }
        } else if gate.misses_on_score(&end_point) {
            misses.push((end_point.score, current));
        }
    }
    let mut cancelled = summary.cancelled;
    if !cancelled {
        for rival in rivals {
            if passed.len() >= keep {
                #[cfg(test)]
                trace::note("build_result: enough candidates, the remaining rivals are not scored");
                break;
            }
            if hooks.is_cancelled() {
                cancelled = true;
                break;
            }
            let Some(state) = score_state(rival, ctx, hooks, summary.evaluations, true) else {
                // A rival whose `Full` sweep was stopped scores nothing. The cancel flag is
                // never cleared, so a `None` with the flag set is a cancelled scoring.
                if hooks.is_cancelled() {
                    cancelled = true;
                    break;
                }
                continue;
            };
            if gate.clears(&state) {
                passed.extend(gate.passed(rival, &state));
            } else if gate.misses_on_score(&state) {
                misses.push((state.score, rival));
            }
        }
    }
    if passed.is_empty() && !cancelled {
        passed.extend(back_off(&gate, &misses, hooks, summary.evaluations));
        cancelled = hooks.is_cancelled();
    }
    passed.sort_by(|a, b| a.candidate.score.total_cmp(&b.candidate.score));
    // The candidates in rank order, and for each the state and facts the stamping may reuse.
    let (candidates, evidence): (Vec<OptimizeCandidate>, Vec<(Design, PreservationFacts)>) = passed
        .into_iter()
        .map(|entry| (entry.candidate, (entry.state, entry.facts)))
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
    };
    (ranked_result(candidates, &finished), evidence)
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
        best_start: summary.best_start,
        keep_look: ctx.look_gate.is_some(),
    }
}

/// The `Full` gate of one run: the start it compares every scored state with.
struct Gate<'a, 'b> {
    /// The starting design.
    design: &'a Design,
    ctx: &'a SearchContext<'b>,
    baseline: &'a Baseline,
    /// The tone goal of a tone-preset run.
    tone_goal: Option<ToneGoal>,
}

impl Gate<'_, '_> {
    /// Whether `state` passes: its `Full` score is no worse than the start's and its tone did
    /// not move against the goal.
    fn clears(&self, state: &ScoredState) -> bool {
        #[cfg(test)]
        trace::note(&gate_line(state, self.baseline, self.tone_goal));
        state.score <= self.baseline.before_score
            && tone_gate_passes(self.tone_goal, self.baseline.tone_before, state.tone)
    }

    /// Whether the gate refuses `state` for its score alone: its tone is acceptable, so a
    /// smaller step in the same direction may pass.
    fn misses_on_score(&self, state: &ScoredState) -> bool {
        state.score > self.baseline.before_score
            && tone_gate_passes(self.tone_goal, self.baseline.tone_before, state.tone)
    }

    /// `state`, scored as `scored`, as a passed entry; `None` when it changes nothing.
    fn passed(&self, state: &Design, scored: &ScoredState) -> Option<Passed> {
        let candidate = candidate_from(self.design, state, scored, self.ctx)?;
        Some(Passed {
            candidate,
            state: state.clone(),
            facts: scored.facts,
        })
    }
}

/// How many states [`back_off`] tries between the start and the nearest miss: a half, a
/// quarter and an eighth of the way. Each costs one projection, one quick scoring and one
/// `Full` scoring, and only a run that would otherwise propose no change pays them.
const BACK_OFF_STEPS: usize = 3;

/// The last fallback of a run whose every scored state reads worse than the start at `Full`.
///
/// The search descends on the quick (table-up) score and the gate reads the `Full` (tilt
/// sweep) one. Where the two disagree, the search can walk past the point the `Full` score
/// still accepts, and every state it kept then fails the gate by a little. So the miss with
/// the best `Full` score (`misses` holds each refused state with its score) is taken back
/// toward the starting design: each changed angle to a half, a quarter and an eighth of its
/// change. Every such state is built and projected as the search builds a proposal
/// ([`build_free_angle_candidate`], [`evaluate_in_context`]), scored at `Full` and gated like
/// any other state. The first that passes is the candidate.
///
/// `None` when no state was refused for its score, when the nearest miss changes no angle
/// (a run whose variables are all depths), when no step passes, or once the search is
/// cancelled. The steps are not counted in the run's evaluations, like the `Full` scorings.
fn back_off(
    gate: &Gate<'_, '_>,
    misses: &[(f32, &Design)],
    hooks: &SearchHooks<'_>,
    evaluations: usize,
) -> Option<Passed> {
    let (_, nearest) = misses.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let changes = angle_changes(gate.design, nearest);
    if changes.is_empty() {
        return None;
    }
    let free: Vec<usize> = changes.iter().map(|change| change.index).collect();
    let start: Vec<f64> = changes.iter().map(|change| change.from_deg).collect();
    let mut share = 0.5_f64;
    for _ in 0..BACK_OFF_STEPS {
        if hooks.is_cancelled() {
            return None;
        }
        let angles: Vec<f64> = changes
            .iter()
            .map(|change| share.mul_add(change.to_deg - change.from_deg, change.from_deg))
            .collect();
        #[cfg(test)]
        trace::note(&format!(
            "back_off: {share} of the way to the nearest miss, tiers {free:?} at {angles:?}"
        ));
        share *= 0.5;
        let Some(proposal) =
            build_free_angle_candidate(gate.design, &free, &start, &angles, gate.ctx.space)
        else {
            #[cfg(test)]
            trace::note("back_off: the step has no usable mast or leaves the angle ranges");
            continue;
        };
        let CandidateOutcome::Accepted { design: state, .. } =
            evaluate_in_context(&proposal, gate.ctx)
        else {
            #[cfg(test)]
            trace::note("back_off: the step was refused before the Full scoring");
            continue;
        };
        if let Some(scored) = score_state(&state, gate.ctx, hooks, evaluations, true)
            && gate.clears(&scored)
            && let Some(entry) = gate.passed(&state, &scored)
        {
            return Some(entry);
        }
    }
    None
}

/// The opening lines of the test record: what the end of the search starts from.
#[cfg(test)]
fn trace_start(
    design: &Design,
    current: &Design,
    rivals: &[Design],
    keep: usize,
    baseline: &Baseline,
    tone_gate: Option<ToneGoal>,
) {
    trace::note(&format!(
        "build_result: keep {keep}; baseline Full score {:.9}, tone before {:?}, tone gate \
         {tone_gate:?}; {} rival(s); the end point changes {:?}",
        baseline.before_score,
        baseline.tone_before,
        rivals.len(),
        angle_changes(design, current)
    ));
    for (position, rival) in rivals.iter().enumerate() {
        trace::note(&format!(
            "build_result: rival {position} changes {:?}",
            angle_changes(design, rival)
        ));
    }
}

/// One line of the test record for a state measured at `Full`: its score against the
/// baseline's and the tone gate, the two halves of the gate.
#[cfg(test)]
fn gate_line(state: &ScoredState, baseline: &Baseline, tone_gate: Option<ToneGoal>) -> String {
    let tone_ok = tone_gate_passes(tone_gate, baseline.tone_before, state.tone);
    format!(
        "build_result gate: Full score {:.9} against baseline {:.9} (difference {:+.9}, score \
         clears {}); tone before {:?}, after {:?}, tone clears {tone_ok}",
        state.score,
        baseline.before_score,
        state.score - baseline.before_score,
        state.score <= baseline.before_score,
        baseline.tone_before,
        state.tone
    )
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

#[cfg(test)]
#[path = "result_tests.rs"]
mod tests;
