//! [`solve_meet_points_verified`]: [`super::solve_meet_points`] plus an
//! externally-verified greedy repair search, and the report type describing
//! what it did.
//!
//! See the meet solver module docs (External verification) for why printed-proportion
//! scoring can discriminate a correct solve.
//! [`VerifiedSearch`] repeatedly re-runs
//! [`super::solve::SolveContext::run_pipeline`] with different phase-1
//! vertex-level overrides (and, when the caller allows it, adjusted anchor
//! values), scored by [`ExternalProportions::combined_deviation_observed`], and keeps
//! the best-scoring configuration found.

use super::{
    MeetConstraint, MeetTierInput, SolveControl, SolveError, SolvedTier, SolvedTierFacts,
    solve::{PipelineResult, SolveContext},
};
use crate::{
    geometry::stone_metrics::ExternalProportions,
    observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus},
};
use std::collections::BTreeMap;

/// Combined-deviation score at or below which a solve counts as externally
/// verified.
///
/// The printed figures reproduce the true solid to about 0.1 % (median), while a wrong
/// solve is typically off by about 30 %. The threshold sits between those. On plain
/// solves, every accepted design had its worst meet-derived tier within 10 % of truth.
/// After [`solve_meet_points_verified`]'s repair search, about 90 % of accepted designs
/// still pass that strict per-tier test. The search can find a compensating-error
/// configuration that matches the figures, so acceptance is slightly weaker there
/// (`examples/meet_solver_validation/main.rs` measures it).
pub const VERIFY_ACCEPT_TOL: f64 = 0.01;

/// Repair-search budget: greedy rounds (each committing at most one decision override)
/// and the alternative vertex levels tried per decision. The alternatives are levels 0, 2 and
/// 3 of phase 1's level list, each skipped when it is the phase-1 pick (level 1 by default) or
/// does not exist in that list. The true level is almost always among the first three levels.
const VERIFY_MAX_ROUNDS: usize = 4;
const VERIFY_ALT_LEVELS: [usize; 3] = [0, 2, 3];

/// Minimum combined-score improvement a round's best override must deliver to
/// be committed. Guards against chasing sub-noise fluctuations.
const VERIFY_MIN_GAIN: f64 = 0.002;

/// Pipeline-run budget scale for one design's repair search. A run costs roughly
/// `tiers * planes^3`, and the tier count grows with the plane count, so about
/// `planes^4`. A flat run cap would let large designs burn minutes. A design's budget is
/// `VERIFY_RUN_BUDGET / total_planes^4`, clamped to `[1, VERIFY_MAX_RUNS]`
/// (`VERIFY_MAX_RUNS_CALIBRATED` when anchors are adjustable, since anchor moves need
/// more room). A 60-plane design gets the full budget, a 150-plane one about 20 runs,
/// and a 300-plane one essentially the plain solve only.
const VERIFY_RUN_BUDGET: f64 = 1.0e10;
const VERIFY_MAX_RUNS: usize = 120;
const VERIFY_MAX_RUNS_CALIBRATED: usize = 170;

/// Anchor-calibration move sets, both multiplicative on the anchor's current
/// value. The coarse grid runs once per adjustable anchor before the greedy
/// loop (an estimated anchor's error is up to ~25-40%, so the grid spans that
/// range); the fine steps then compete with the level overrides inside the
/// greedy loop itself, letting anchor refinement and cascade repair interleave
/// -- each committed anchor move re-solves every meet-derived tier against the
/// moved anchor.
const ANCHOR_GRID: [f64; 4] = [0.7, 0.85, 1.2, 1.4];
const ANCHOR_FINE_STEPS: [f64; 4] = [0.93, 0.965, 1.035, 1.075];

/// Greedy rounds when anchors are adjustable: anchor convergence takes several
/// committed moves (7%-scale steps) on top of the level repairs, so the
/// calibrated path gets twice the rounds. The run budget above still caps
/// total cost.
const VERIFY_MAX_ROUNDS_CALIBRATED: usize = 8;

/// One candidate move of the verified repair search's greedy scan.
///
/// NOTE: a joint multiplier over all adjustable anchors was rejected. With any continuous
/// anchor freedom, wrong configurations that reproduce every printed figure stay
/// reachable, so certification needs trusted (real-mast) anchors. Calibrated acceptance
/// is only a quality signal.
enum RepairMove {
    /// Force this tier's phase-1 pick to this vertex-level index.
    Level(usize, usize),
    /// Set this adjustable anchor tier's mast to this value.
    Anchor(usize, f64),
}

/// The level overrides of tier `i` for one greedy round: every level of [`VERIFY_ALT_LEVELS`]
/// other than the phase-1 pick `(level index, level count)` that exists in phase 1's list.
/// No pick, no moves.
fn level_moves(i: usize, phase1_pick: Option<(usize, usize)>) -> Vec<RepairMove> {
    let Some((current_li, n_levels)) = phase1_pick else {
        return Vec::new();
    };
    VERIFY_ALT_LEVELS
        .iter()
        .filter(|&&alt| alt != current_li && alt < n_levels)
        .map(|&alt| RepairMove::Level(i, alt))
        .collect()
}

/// Evidence for a trial's external verification.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VerificationScore {
    /// Comparison of the trial's solid against the requested printed proportions.
    pub proportions: Observation<f64>,
    /// Supplied anchors and vertex-derived mast values over all requested tiers.
    pub masts: ObservationCoverage,
}

impl VerificationScore {
    /// Returns the score eligible for ranking and acceptance.
    #[must_use]
    pub fn measured_value(self) -> Option<f64> {
        self.proportions
            .measured_value()
            .filter(|score| score.is_finite() && self.masts.is_measured())
    }
}

/// External verification scores and coverage of the committed search stages.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct VerificationScores {
    /// Plain unrepaired configuration.
    pub initial: VerificationScore,
    /// Configuration after anchor calibration.
    pub calibrated: VerificationScore,
    /// Final returned configuration.
    pub final_score: VerificationScore,
}

/// What [`solve_meet_points_verified`]'s repair search did, for reporting.
#[derive(Debug, Clone, Copy)]
pub struct VerifiedSolveReport {
    /// Typed scores for computation and serialization.
    pub scores: VerificationScores,
    /// Combined external deviation of the plain (unrepaired) solve.
    /// `INFINITY` when it could not be measured.
    pub initial_score: f64,
    /// Combined external deviation after the coarse anchor-calibration grid
    /// (equal to `initial_score` when no anchors were adjustable or the grid
    /// found nothing better).
    pub score_after_calibration: f64,
    /// Legacy numeric deviation, or positive infinity when verification is incomplete.
    pub final_score: f64,
    /// Complete measured coverage with a final deviation at most [`VERIFY_ACCEPT_TOL`].
    pub accepted: bool,
    /// Vertex-level decision overrides the search committed.
    pub overrides_applied: usize,
    /// Anchor-value moves the search committed (coarse grid and fine steps).
    pub anchor_moves_applied: usize,
    /// Total pipeline runs spent (1 = the plain solve was already accepted or
    /// the search found nothing to try). 0 when the input was refused before any run
    /// (`TooManyPlanes`, `NonFiniteInput`).
    pub pipeline_runs: usize,
}

/// [`solve_meet_points`](super::solve_meet_points) plus an externally verified repair
/// search.
///
/// Wrong solves are self-consistent, so no internal score can separate them from the
/// truth. The proportions printed on a design (`targets`: `Vol/W^3`, `L/W`, `C/W`, `P/W`,
/// `H/W`) can: the true configuration reproduces them, a wrong one does not. See the meet
/// solver module docs (External verification) and [`VERIFY_ACCEPT_TOL`].
///
/// The search is greedy over decisions. It runs the plain pipeline. While the combined
/// deviation stays above [`VERIFY_ACCEPT_TOL`], it overrides each meet-derived tier's
/// phase-1 vertex-level pick with the alternatives in [`VERIFY_ALT_LEVELS`], re-running
/// the pipeline so the change cascades. The best move is committed per round. The search
/// is deterministic: fixed iteration order, `BTreeMap` state, and a deterministic scorer
/// ([`measure_solid`](crate::geometry::stone_metrics::measure_solid)).
///
/// `adjustable_anchors` lists tiers whose [`MeetConstraint::ScaleReference`] values are
/// estimates the search may adjust, such as printed-ratio anchors with 10-25 % error. Never
/// pass anchors that hold real recorded masts. For those tiers a coarse calibration grid
/// ([`ANCHOR_GRID`]) runs first. Fine anchor moves ([`ANCHOR_FINE_STEPS`]) then compete with
/// the level overrides in the greedy loop. Pass `&[]` for the plain repair search.
///
/// With fixed anchors, acceptance is strong evidence of a correct solve: about 90 % of
/// accepted designs pass the strict every-tier-within-10 % test. With adjustable anchors,
/// acceptance is only a quality signal, because continuous anchor freedom lets wrong
/// configurations reproduce all the printed figures (see [`RepairMove`]).
///
/// Latency: each repair run costs one full pipeline solve (see the module docs' "Cost
/// envelope" section and `VERIFY_RUN_BUDGET`). Never cancels and reports no progress. This
/// is a thin wrapper over [`solve_meet_points_verified_with`] with a no-op [`SolveControl`].
/// Above [`super::MAX_PLANES`] it returns an all-[`super::SolveStrategy::Failed`] result instead of
/// an error.
#[must_use]
pub fn solve_meet_points_verified(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
    targets: &ExternalProportions,
    adjustable_anchors: &[usize],
) -> (Vec<SolvedTier>, VerifiedSolveReport) {
    match solve_meet_points_verified_with(
        gear_teeth_abs,
        tiers,
        targets,
        adjustable_anchors,
        &SolveControl::default(),
    ) {
        Ok(result) => result,
        Err(
            err @ (SolveError::TooManyPlanes { .. }
            | SolveError::NonFiniteInput { .. }
            | SolveError::InvalidGear { .. }),
        ) => {
            let reason = match err {
                SolveError::NonFiniteInput { .. } => ObservationReason::NonFinite,
                SolveError::InvalidGear { .. } => ObservationReason::InvalidInput,
                _ => ObservationReason::SolverFailed,
            };
            let status = ObservationStatus::Failed(reason);
            let refused = VerificationScore {
                proportions: Observation::new(
                    None,
                    ObservationCoverage::new(status, 0, targets.expected_score_samples()),
                ),
                masts: ObservationCoverage::new(status, 0, tiers.len()),
            };
            let report = VerifiedSolveReport {
                scores: VerificationScores {
                    initial: refused,
                    calibrated: refused,
                    final_score: refused,
                },
                initial_score: f64::INFINITY,
                score_after_calibration: f64::INFINITY,
                final_score: f64::INFINITY,
                accepted: false,
                overrides_applied: 0,
                anchor_moves_applied: 0,
                pipeline_runs: 0,
            };
            (super::solve::refused_tiers(tiers, &err), report)
        }
        Err(SolveError::Cancelled) => {
            unreachable!("SolveControl::default() never sets cancel")
        }
    }
}

/// Cancellable, progress-reporting sibling of [`solve_meet_points_verified`].
///
/// Same search and determinism guarantee: an unused `control` reproduces
/// [`solve_meet_points_verified`] exactly. Every pipeline run of the repair search (the
/// coarse anchor grid and each greedy-round trial) receives `control`. Cancel and progress
/// therefore surface as they do in [`super::solve_meet_points_with`]. The search has no
/// progress unit of its own.
///
/// # Errors
///
/// [`SolveError::NonFiniteInput`] when any tier carries a non-finite (NaN or
/// infinite) `angle_deg`, index, or `ScaleReference` mast (checked before any
/// solving starts); [`SolveError::TooManyPlanes`] when the design has more
/// than [`super::MAX_PLANES`] facet-plane instances (checked before any solving
/// starts); [`SolveError::Cancelled`] the first time `control`'s cancel flag
/// is observed set, from inside whichever pipeline run was in flight.
pub fn solve_meet_points_verified_with(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
    targets: &ExternalProportions,
    adjustable_anchors: &[usize],
    control: &SolveControl<'_>,
) -> Result<(Vec<SolvedTier>, VerifiedSolveReport), SolveError> {
    solve_meet_points_verified_with_facts(
        gear_teeth_abs,
        tiers,
        targets,
        adjustable_anchors,
        control,
    )
    .map(|(solved, _, report)| (solved, report))
}

/// [`solve_meet_points_verified_with`] plus the facts behind each tier's prose.
///
/// The facts behind the [`SolvedTier::detail`] prose come back as data
/// ([`SolvedTierFacts`]) for the returned configuration. The solved tiers and the report are the same bit for bit.
///
/// # Errors
///
/// Exactly those of [`solve_meet_points_verified_with`].
pub fn solve_meet_points_verified_with_facts(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
    targets: &ExternalProportions,
    adjustable_anchors: &[usize],
    control: &SolveControl<'_>,
) -> Result<(Vec<SolvedTier>, Vec<SolvedTierFacts>, VerifiedSolveReport), SolveError> {
    let ctx = SolveContext::prepare(gear_teeth_abs, tiers, control)?;
    let adjustable = eligible_anchors(&ctx, adjustable_anchors);
    let mut search = VerifiedSearch::start(&ctx, targets, &adjustable, control)?;
    search.run(control)?;
    search.publish(control)
}

/// The requested adjustable tiers that are anchors, ascending and without repeats.
fn eligible_anchors(ctx: &SolveContext<'_>, requested: &[usize]) -> Vec<usize> {
    let mut eligible: Vec<usize> = requested
        .iter()
        .copied()
        .filter(|&i| i < ctx.tiers.len() && ctx.is_anchor[i])
        .collect();
    eligible.sort_unstable();
    eligible.dedup();
    eligible
}

/// The pipeline-run and greedy-round limits, `(runs, rounds)`, of a design with
/// `total_planes` planes (the six blank planes included). `calibrated` is true when any
/// anchor is adjustable.
fn search_limits(total_planes: usize, calibrated: bool) -> (usize, usize) {
    let (run_cap, max_rounds) = if calibrated {
        (VERIFY_MAX_RUNS_CALIBRATED, VERIFY_MAX_ROUNDS_CALIBRATED)
    } else {
        (VERIFY_MAX_RUNS, VERIFY_MAX_ROUNDS)
    };
    let planes = total_planes as f64;
    // The largest run count in `1..=run_cap` the budget affords: `floor(ratio)` clamped to
    // the cap, found without a float-to-integer cast (a NaN ratio affords only one run).
    let budget_ratio = VERIFY_RUN_BUDGET / (planes * planes * planes * planes);
    let max_runs = (1..=run_cap)
        .take_while(|&runs| runs as f64 <= budget_ratio)
        .last()
        .unwrap_or(1);
    (max_runs, max_rounds)
}

/// Mutable state of one verified repair search, shared by its phases (the
/// coarse anchor grid and the greedy rounds).
struct VerifiedSearch<'a, 'c> {
    ctx: &'c SolveContext<'a>,
    targets: &'c ExternalProportions,
    adjustable: &'c [usize],
    max_runs: usize,
    max_rounds: usize,
    level_overrides: BTreeMap<usize, usize>,
    anchor_values: BTreeMap<usize, f64>,
    best: PipelineResult,
    best_score: VerificationScore,
    initial_score: VerificationScore,
    calibrated_score: VerificationScore,
    runs: usize,
    anchor_moves: usize,
    /// Every trial handed to the pipeline, in order (the baseline run is not one).
    #[cfg(test)]
    trials: Vec<Trial>,
}

/// The level overrides and anchor masts of one trial run.
#[cfg(test)]
type Trial = (BTreeMap<usize, usize>, BTreeMap<usize, f64>);

fn score_after_pipeline(
    context: &SolveContext<'_>,
    trial: &PipelineResult,
    targets: &ExternalProportions,
    control: &SolveControl<'_>,
) -> Result<VerificationScore, SolveError> {
    if control.is_cancelled() {
        return Err(SolveError::Cancelled);
    }
    Ok(context.config_score(trial, targets))
}

fn anchor_trial_mast(base: f64, factor: f64) -> Option<f64> {
    let mast = base * factor;
    (mast.is_finite() && mast > 0.0 && mast.to_bits() != base.to_bits()).then_some(mast)
}

fn legacy_score(score: VerificationScore) -> f64 {
    score.measured_value().unwrap_or(f64::INFINITY)
}

fn accepts(score: VerificationScore) -> bool {
    score
        .measured_value()
        .is_some_and(|score| score <= VERIFY_ACCEPT_TOL)
}

fn improves(trial: VerificationScore, current: VerificationScore, minimum_gain: f64) -> bool {
    trial.measured_value().is_some_and(|trial| {
        current
            .measured_value()
            .is_none_or(|current| trial < current - minimum_gain)
    })
}

impl<'a, 'c> VerifiedSearch<'a, 'c> {
    /// Runs and scores the plain solve: the state every search phase starts from.
    ///
    /// # Errors
    ///
    /// [`SolveError::Cancelled`] when `control` stops the run or its scoring.
    fn start(
        ctx: &'c SolveContext<'a>,
        targets: &'c ExternalProportions,
        adjustable: &'c [usize],
        control: &SolveControl<'_>,
    ) -> Result<Self, SolveError> {
        let (max_runs, max_rounds) = search_limits(ctx.total_planes, !adjustable.is_empty());
        let anchor_values: BTreeMap<usize, f64> = adjustable
            .iter()
            .map(|&i| {
                let v = match &ctx.tiers[i].constraint {
                    MeetConstraint::ScaleReference(v) => v.abs(),
                    _ => 0.0,
                };
                (i, v)
            })
            .collect();
        let level_overrides: BTreeMap<usize, usize> = BTreeMap::new();
        let best = ctx.run_pipeline(&level_overrides, &anchor_values, control)?;
        let best_score = score_after_pipeline(ctx, &best, targets, control)?;
        Ok(Self {
            ctx,
            targets,
            adjustable,
            max_runs,
            max_rounds,
            level_overrides,
            anchor_values,
            best,
            best_score,
            initial_score: best_score,
            calibrated_score: best_score,
            runs: 1,
            anchor_moves: 0,
            #[cfg(test)]
            trials: Vec::new(),
        })
    }

    /// The coarse anchor grid, then the greedy rounds.
    ///
    /// # Errors
    ///
    /// [`SolveError::Cancelled`] the first time `control` is observed stopping a trial.
    fn run(&mut self, control: &SolveControl<'_>) -> Result<(), SolveError> {
        self.coarse_anchor_grid(control)?;
        self.calibrated_score = self.best_score;
        for _ in 0..self.max_rounds {
            if !self.greedy_round(control)? {
                break;
            }
        }
        Ok(())
    }

    /// The solved tiers, facts and report of the committed configuration.
    ///
    /// # Errors
    ///
    /// [`SolveError::Cancelled`] when `control` stops the final report.
    fn publish(
        &self,
        control: &SolveControl<'_>,
    ) -> Result<(Vec<SolvedTier>, Vec<SolvedTierFacts>, VerifiedSolveReport), SolveError> {
        let scores = VerificationScores {
            initial: self.initial_score,
            calibrated: self.calibrated_score,
            final_score: self.best_score,
        };
        let report = VerifiedSolveReport {
            scores,
            initial_score: legacy_score(scores.initial),
            score_after_calibration: legacy_score(scores.calibrated),
            final_score: legacy_score(scores.final_score),
            accepted: accepts(scores.final_score),
            overrides_applied: self.level_overrides.len(),
            anchor_moves_applied: self.anchor_moves,
            pipeline_runs: self.runs,
        };
        let (solved, facts) = self.ctx.finish(&self.best, control)?;
        Ok((solved, facts, report))
    }

    /// One trial: runs the pipeline under `levels` and `anchors`, counts it and scores it.
    ///
    /// # Errors
    ///
    /// [`SolveError::Cancelled`] when `control` stops the run or its scoring.
    fn trial(
        &mut self,
        levels: &BTreeMap<usize, usize>,
        anchors: &BTreeMap<usize, f64>,
        control: &SolveControl<'_>,
    ) -> Result<(PipelineResult, VerificationScore), SolveError> {
        #[cfg(test)]
        self.trials.push((levels.clone(), anchors.clone()));
        let result = self.ctx.run_pipeline(levels, anchors, control)?;
        self.runs += 1;
        let score = score_after_pipeline(self.ctx, &result, self.targets, control)?;
        Ok((result, score))
    }

    /// An incomplete configuration may be repaired when all printed targets are usable.
    fn done(&self) -> bool {
        !self.targets.can_verify()
            || matches!(
                self.best_score.proportions.coverage.status,
                ObservationStatus::Failed(ObservationReason::NonFinite)
            )
            || accepts(self.best_score)
            || self.runs >= self.max_runs
    }

    /// Coarse anchor-calibration grid: per adjustable anchor (ascending), try
    /// [`ANCHOR_GRID`] multiples of the anchor's value when its grid starts (read once;
    /// an improvement committed mid-grid does not rebase later multiples) against the
    /// fixed level state, committing every improvement as it is found.
    ///
    /// # Errors
    ///
    /// [`SolveError::Cancelled`] the first time `control`'s cancel flag is
    /// observed set inside a trial pipeline run.
    fn coarse_anchor_grid(&mut self, control: &SolveControl<'_>) -> Result<(), SolveError> {
        for ai in self.adjustable {
            let base = self.anchor_values[ai];
            for &mult in &ANCHOR_GRID {
                let Some(mast) = anchor_trial_mast(base, mult) else {
                    continue;
                };
                if self.done() {
                    return Ok(());
                }
                let mut trial_anchors = self.anchor_values.clone();
                trial_anchors.insert(*ai, mast);
                let levels = self.level_overrides.clone();
                let (trial, score) = self.trial(&levels, &trial_anchors, control)?;
                if improves(score, self.best_score, 0.0) {
                    self.anchor_values = trial_anchors;
                    self.best = trial;
                    self.best_score = score;
                    self.anchor_moves += 1;
                }
            }
        }
        Ok(())
    }

    /// Every candidate move of one greedy round, in deterministic order: level
    /// overrides for each not-yet-overridden meet-derived tier, then fine
    /// multiplicative steps for each adjustable anchor.
    fn candidate_moves(&self) -> Vec<RepairMove> {
        let mut moves: Vec<RepairMove> = Vec::new();
        for i in 0..self.ctx.tiers.len() {
            if self.ctx.is_anchor[i] || self.level_overrides.contains_key(&i) {
                continue;
            }
            // The override acts in phase 1, so the alternatives index phase 1's level list: the
            // pick and the level count of phase 1, not the final pick of phase 3.
            moves.extend(level_moves(i, self.best.phase1_pick[i]));
        }
        for &ai in self.adjustable {
            let base = self.anchor_values[&ai];
            for &step in &ANCHOR_FINE_STEPS {
                if let Some(mast) = anchor_trial_mast(base, step) {
                    moves.push(RepairMove::Anchor(ai, mast));
                }
            }
        }
        moves
    }

    /// Applies one move to the committed search state.
    fn commit(&mut self, mv: &RepairMove) {
        match *mv {
            RepairMove::Level(i, alt) => {
                self.level_overrides.insert(i, alt);
            }
            RepairMove::Anchor(ai, val) => {
                self.anchor_values.insert(ai, val);
                self.anchor_moves += 1;
            }
        }
    }

    /// One greedy round: score every candidate move, commit the single best
    /// improvement (or exit early on an accepted trial). Returns whether the
    /// search should continue with another round.
    ///
    /// # Errors
    ///
    /// [`SolveError::Cancelled`] the first time `control`'s cancel flag is
    /// observed set inside a trial pipeline run.
    fn greedy_round(&mut self, control: &SolveControl<'_>) -> Result<bool, SolveError> {
        if self.done() {
            return Ok(false);
        }
        let moves = self.candidate_moves();
        let mut round_best: Option<(usize, PipelineResult, VerificationScore)> = None;
        for (mi, mv) in moves.iter().enumerate() {
            if self.runs >= self.max_runs {
                break;
            }
            let (trial_levels, trial_anchors) = match *mv {
                RepairMove::Level(i, alt) => {
                    let mut l = self.level_overrides.clone();
                    l.insert(i, alt);
                    (l, self.anchor_values.clone())
                }
                RepairMove::Anchor(ai, val) => {
                    let mut a = self.anchor_values.clone();
                    a.insert(ai, val);
                    (self.level_overrides.clone(), a)
                }
            };
            let (trial, score) = self.trial(&trial_levels, &trial_anchors, control)?;
            if accepts(score) {
                self.commit(mv);
                self.best = trial;
                self.best_score = score;
                return Ok(false);
            }
            if improves(score, self.best_score, 0.0)
                && round_best
                    .as_ref()
                    .is_none_or(|r| improves(score, r.2, 0.0))
            {
                round_best = Some((mi, trial, score));
            }
        }
        Ok(match round_best {
            Some((mi, result, score)) if improves(score, self.best_score, VERIFY_MIN_GAIN) => {
                self.commit(&moves[mi]);
                self.best = result;
                self.best_score = score;
                self.runs < self.max_runs
            }
            _ => false,
        })
    }
}

#[cfg(test)]
mod budget_tests;

#[cfg(test)]
mod calibration_tests;

#[cfg(test)]
mod cancel_tests;

#[cfg(test)]
mod fixture_tests;

#[cfg(test)]
mod search_fixtures;

#[cfg(test)]
mod threshold_tests;

#[cfg(test)]
mod winner_tests;

#[cfg(test)]
mod tests;
