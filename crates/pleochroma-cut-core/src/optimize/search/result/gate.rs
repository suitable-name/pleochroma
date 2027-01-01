//! The `Full` gate of a run: which scored states become candidates.
//!
//! It also holds the walk over the pool's other states ([`rate_rivals`]) and the fallback that
//! takes the nearest miss back toward the start ([`back_off`]).

#[cfg(test)]
use super::gate_line;
use super::{
    Baseline, Design, Rival, ScoredState, SearchHooks, angle_changes, candidate_from, score_state,
    tone_gate_passes,
};
#[cfg(test)]
use crate::optimize::tests::trace;
use crate::{
    meet_preservation::PreservationFacts,
    optimize::{
        candidate::{
            CandidateOutcome, SearchContext, build_free_angle_candidate, evaluate_in_context,
        },
        objective::ToneGoal,
        options::OptimizeCandidate,
    },
};
use pleochroma::color::metrics::WorkerSpawnError;

/// A state that passed the `Full` gate: the candidate it becomes, the design as it was scored,
/// the facts its validation gave and the start it was seen on.
pub(super) struct Passed {
    pub(super) candidate: OptimizeCandidate,
    pub(super) state: Design,
    pub(super) facts: PreservationFacts,
    pub(super) start: usize,
}

/// The `Full` gate of one run: the start it compares every scored state with.
pub(super) struct Gate<'a, 'b> {
    /// The starting design.
    pub(super) design: &'a Design,
    pub(super) ctx: &'a SearchContext<'b>,
    pub(super) baseline: &'a Baseline,
    /// The tone goal of a tone-preset run.
    pub(super) tone_goal: Option<ToneGoal>,
}

impl Gate<'_, '_> {
    /// Whether `state` passes: its `Full` score is no worse than the start's and its tone did
    /// not move against the goal.
    pub(super) fn clears(&self, state: &ScoredState) -> bool {
        #[cfg(test)]
        trace::note(&gate_line(state, self.baseline, self.tone_goal));
        state.score <= self.baseline.before_score
            && tone_gate_passes(self.tone_goal, self.baseline.tone_before, state.tone)
    }

    /// Whether a pool state that [`Self::clears`] is a gain at all: better than the start at
    /// `Full`, or, where the two tie there, better than the start on the screening score.
    ///
    /// The pool keeps states whatever their screening score says against the start's, so that
    /// screening never refuses a state the `Full` score would take. A state that gains on
    /// neither score is no proposal.
    pub(super) fn gains(&self, state: &ScoredState, screen_score: f32) -> bool {
        state.score < self.baseline.before_score || screen_score < self.baseline.before_score_fast
    }

    /// Whether the gate refuses `state` for its score alone: its tone is acceptable, so a
    /// smaller step in the same direction may pass.
    pub(super) fn misses_on_score(&self, state: &ScoredState) -> bool {
        state.score > self.baseline.before_score
            && tone_gate_passes(self.tone_goal, self.baseline.tone_before, state.tone)
    }

    /// `state`, scored as `scored` and seen on start `start`, as a passed entry; `None` when it
    /// changes nothing.
    pub(super) fn passed(
        &self,
        state: &Design,
        scored: &ScoredState,
        start: usize,
    ) -> Option<Passed> {
        let candidate = candidate_from(self.design, state, scored, self.ctx)?;
        Some(Passed {
            candidate,
            state: state.clone(),
            facts: scored.facts,
            start,
        })
    }
}

/// A scored state the gate refused for its score alone.
pub(super) struct Miss<'a> {
    /// Its `Full` score.
    pub(super) score: f32,
    pub(super) state: &'a Design,
    /// The start it was seen on.
    pub(super) start: usize,
}

impl<'a> Miss<'a> {
    /// `state`, seen on start `start`, refused with the score of `scored`.
    pub(super) const fn of(scored: &ScoredState, state: &'a Design, start: usize) -> Self {
        Self {
            score: scored.score,
            state,
            start,
        }
    }
}

/// Rates the pool's other states at `Full`, best screening score first, while fewer than `keep`
/// states have passed. Returns whether a cancel stopped it.
///
/// # Errors
///
/// [`WorkerSpawnError`], as [`score_state`].
pub(super) fn rate_rivals<'a>(
    gate: &Gate<'_, '_>,
    rivals: &'a [Rival],
    keep: usize,
    evaluations: usize,
    hooks: &SearchHooks<'_>,
    passed: &mut Vec<Passed>,
    misses: &mut Vec<Miss<'a>>,
) -> Result<bool, WorkerSpawnError> {
    for rival in rivals {
        if passed.len() >= keep {
            #[cfg(test)]
            trace::note("build_result: enough candidates, the remaining rivals are not scored");
            break;
        }
        if hooks.is_cancelled() {
            return Ok(true);
        }
        let Some(state) = score_state(&rival.design, gate.ctx, hooks, evaluations)? else {
            // A rival whose `Full` sweep was stopped scores nothing. The cancel flag is
            // never cleared, so a `None` with the flag set is a cancelled scoring.
            if hooks.is_cancelled() {
                return Ok(true);
            }
            continue;
        };
        if gate.clears(&state) {
            if gate.gains(&state, rival.screen_score) {
                passed.extend(gate.passed(&rival.design, &state, rival.start));
            }
        } else if gate.misses_on_score(&state) {
            misses.push(Miss::of(&state, &rival.design, rival.start));
        }
    }
    Ok(false)
}

/// How many states [`back_off`] tries between the start and the nearest miss: a half, a
/// quarter and an eighth of the way. Each costs one projection, one quick scoring and one
/// `Full` scoring, and only a run that would otherwise propose no change pays them.
pub(super) const BACK_OFF_STEPS: usize = 3;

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
pub(super) fn back_off(
    gate: &Gate<'_, '_>,
    misses: &[Miss<'_>],
    hooks: &SearchHooks<'_>,
    evaluations: usize,
) -> Result<Option<Passed>, WorkerSpawnError> {
    let Some(nearest) = misses.iter().min_by(|a, b| a.score.total_cmp(&b.score)) else {
        return Ok(None);
    };
    let changes = angle_changes(gate.design, nearest.state);
    if changes.is_empty() {
        return Ok(None);
    }
    let free: Vec<usize> = changes.iter().map(|change| change.index).collect();
    let start: Vec<f64> = changes.iter().map(|change| change.from_deg).collect();
    let mut share = 0.5_f64;
    for _ in 0..BACK_OFF_STEPS {
        if hooks.is_cancelled() {
            return Ok(None);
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
        if let Some(scored) = score_state(&state, gate.ctx, hooks, evaluations)?
            && gate.clears(&scored)
            && let Some(entry) = gate.passed(&state, &scored, nearest.start)
        {
            #[cfg(test)]
            super::super::seen::record_back_off(&gate.baseline.free, nearest.state, &state);
            return Ok(Some(entry));
        }
    }
    Ok(None)
}
