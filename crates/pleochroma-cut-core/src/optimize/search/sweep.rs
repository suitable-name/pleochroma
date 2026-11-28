//! The decisions of one coordinate sweep, several of them worked out at once.
//!
//! A sweep is a list of decisions: the two axial tries, then one pair of candidates per free
//! tier. Each is a function of the state it starts from (the design, its score, the step), and
//! the search takes them in order: a decision that improves on the state replaces it, and the
//! next decision starts from the new one. Most decisions change nothing, so the search works
//! out the next few against the present state on threads of their own ([`decide_batch`]) and
//! reads them in order. Up to the first decision that changes the state they are exactly what
//! the search would have computed one by one; the ones after it started from a state that no
//! longer holds and are thrown away, to be made again from the new state.
//!
//! Nothing of a thrown-away decision reaches the result: not its candidates (the pool only
//! sees a decision the search read), not its evaluations (the count is of decisions read) and
//! not its telemetry (a decision made ahead counts into a telemetry of its own, added to the
//! run's when the search reads it, see `meet_preservation::telemetry`). The result is
//! therefore the same bit for bit for any number of decisions made at once, [`Width`]
//! included: it only chooses how much is tried ahead.

use crate::{
    design::Design,
    meet_preservation::telemetry::Telemetry,
    optimize::candidate::{
        CandidateOutcome, SearchContext, SurvivorEvaluation, evaluate_candidate_pair,
        evaluate_in_context,
    },
};
use std::sync::Arc;

/// One decision of a sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum SweepTask {
    /// The whole stone stretched along its axis by the step (`1.0`) or squeezed (`-1.0`).
    Axial(f64),
    /// The tier at this position of the design, a step steeper and a step shallower.
    Tier(usize),
}

/// The state every decision of one batch starts from.
#[derive(Clone, Copy)]
pub(super) struct SweepState<'a, 'c> {
    /// The design the search stands on.
    pub(super) current: &'a Design,
    /// Its `Fast` score.
    pub(super) score: f32,
    /// The step of the sweep, in degrees.
    pub(super) step_deg: f64,
    pub(super) ctx: &'a SearchContext<'c>,
}

/// What one decision found.
pub(super) struct Decided {
    /// The accepted candidates, the one that improves on the state, and the evaluations spent.
    pub(super) found: SurvivorEvaluation,
    /// What the decision counted, when it was made ahead: added to the run's telemetry only if
    /// the search reads the decision.
    counted: Option<Arc<Telemetry>>,
    /// How long an axial try took (the timing tools read it).
    #[cfg(test)]
    pub(super) axial_time: Option<std::time::Duration>,
}

impl Decided {
    /// The search reads this decision: what it counted joins the run's telemetry.
    pub(super) fn read(&mut self, ctx: &SearchContext<'_>) {
        if let (Some(counted), Some(feasible)) = (self.counted.take(), &ctx.space.feasible) {
            feasible.baseline.telemetry.absorb(&counted);
        }
    }
}

impl SweepState<'_, '_> {
    /// Works out one decision against this state.
    fn decide(&self, task: SweepTask) -> Decided {
        match task {
            SweepTask::Axial(sign) => {
                #[cfg(test)]
                let started = std::time::Instant::now();
                let factor = (sign * self.step_deg.to_radians()).exp();
                let outcome = crate::optimize::families::axial_preference(self.current, factor)
                    .map(|preference| evaluate_in_context(&preference, self.ctx));
                let accepted = if let Some(CandidateOutcome::Accepted { design, score }) = outcome {
                    vec![(*design, score)]
                } else {
                    Vec::new()
                };
                let improves = accepted
                    .first()
                    .is_some_and(|&(_, score)| score < self.score);
                Decided {
                    found: SurvivorEvaluation {
                        best: improves.then_some(0),
                        evaluations: 1,
                        accepted,
                    },
                    counted: None,
                    #[cfg(test)]
                    axial_time: Some(started.elapsed()),
                }
            }
            SweepTask::Tier(tier_index) => Decided {
                found: evaluate_candidate_pair(
                    self.current,
                    tier_index,
                    self.current.tiers[tier_index].angle_deg,
                    self.step_deg,
                    self.ctx,
                    self.score,
                ),
                counted: None,
                #[cfg(test)]
                axial_time: None,
            },
        }
    }

    /// A decision made ahead: [`Self::decide`] with its counts kept apart.
    fn decide_ahead(&self, task: SweepTask) -> Decided {
        let counted = Arc::new(Telemetry::default());
        let mut decided =
            Telemetry::counting_into(Some(Arc::clone(&counted)), || self.decide(task));
        decided.counted = Some(counted);
        decided
    }
}

/// Works out `tasks` against `state` at once and returns the decisions in task order.
///
/// The calling thread takes the first task, which the search always reads; each other task
/// gets a thread of its own and is a decision made ahead. One task starts no thread, so a
/// width of one is the search as it was (and all there is on `wasm32`).
pub(super) fn decide_batch(tasks: &[SweepTask], state: &SweepState<'_, '_>) -> Vec<Decided> {
    let Some((&first, ahead)) = tasks.split_first() else {
        return Vec::new();
    };
    if ahead.is_empty() {
        return vec![state.decide(first)];
    }
    std::thread::scope(|scope| {
        // Every thread is started before this one begins its own decision: the list of handles
        // is what makes them run beside it, not after it.
        let handles: Vec<_> = ahead
            .iter()
            .map(|&task| scope.spawn(move || state.decide_ahead(task)))
            .collect();
        let mut decided = Vec::with_capacity(tasks.len());
        decided.push(state.decide(first));
        for handle in handles {
            decided.push(handle.join().expect("a sweep thread must not panic"));
        }
        decided
    })
}

/// How many decisions the search works out at once, learned from how they turn out.
///
/// It doubles after a batch that changed nothing, up to the most the descent's threads carry
/// (two per decision: the two directions of a tier), and halves after a batch in which a
/// decision changed the state, since everything after that decision was work thrown away. A
/// descent that accepts often therefore tries little ahead, and one that has converged tries
/// as much as the machine carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Width {
    now: usize,
    most: usize,
}

impl Width {
    /// The width of a descent that may use `threads` threads; it starts at one decision.
    pub(super) fn new(threads: usize) -> Self {
        Self {
            now: 1,
            most: most_at_once(threads),
        }
    }

    /// How many decisions the next batch holds, of `left` that remain in the sweep.
    pub(super) fn of(self, left: usize) -> usize {
        self.now.min(left).max(1)
    }

    /// The batch just read changed the state (`true`) or nothing.
    pub(super) fn learn(&mut self, changed: bool) {
        self.now = if changed {
            (self.now / 2).max(1)
        } else {
            (self.now * 2).min(self.most)
        };
    }
}

/// The most decisions a descent with `threads` threads works out at once.
///
/// This crate's own tests take one (the search as it was: they read per-thread witnesses a
/// second thread would not feed) unless a test chose a number ([`seam::force`]) or a timing
/// tool asked for the rule of a release build.
fn most_at_once(threads: usize) -> usize {
    #[cfg(test)]
    {
        if let Some(forced) = seam::forced() {
            return forced.max(1);
        }
        if !crate::optimize::constrained::projection_probes::seam::as_released() {
            return 1;
        }
    }
    (threads / 2).max(1)
}

/// The test switch for the number of decisions made at once.
#[cfg(test)]
pub(in crate::optimize) mod seam {
    use std::cell::Cell;

    thread_local! {
        /// The most decisions every descent of this thread makes at once, when a test chose.
        static FORCED: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// Makes every descent this thread runs work out up to `most` decisions at once (`None`:
    /// the tests' default of one).
    pub(in crate::optimize) fn force(most: Option<usize>) {
        FORCED.with(|forced| forced.set(most));
    }

    pub(super) fn forced() -> Option<usize> {
        FORCED.with(Cell::get)
    }
}

#[cfg(test)]
#[path = "sweep_tests.rs"]
mod tests;
