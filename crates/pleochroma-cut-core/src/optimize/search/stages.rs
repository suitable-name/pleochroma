//! The first two stages of [`optimize_design_with`](super::optimize_design_with).
//!
//! They are measuring
//! the starting point ([`baseline_report`]), the coordinate-descent stage ([`run_search`]) and
//! the Nelder-Mead hand-off ([`run_polish_stage`]). Proposals go through the meet-preserving
//! projection when the request carries one.

use super::{
    Baseline, CoordinateStageOutcome, OptimizeConfig, PolishStageOutcome, SearchHooks, SearchStage,
    default_polish_evaluations, seeded_permutation,
    sweep::{self, Decided, SweepState, SweepTask, Width},
};
use crate::{
    design::{Design, DesignSolveError},
    manufacturability::{
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_concave_tools,
        check_manufacturability_flat_with_geometry,
    },
    meet_preservation::{SolvedGeometry, telemetry::PhaseSlot},
    optimize::{
        candidate::{
            BaselineWarningCounts, CandidateOutcome, ScoredStone, SearchContext,
            build_free_angle_candidate, evaluate_in_context, measure_with_tone,
            measure_with_tone_cancellable, pattern_penalty, shape_penalty, yield_loss_pct,
        },
        guard::ShapeGuard,
        look::LookBaseline,
        objective::{ObjectiveComponents, ObjectiveFidelity},
        options::OptimizeOptions,
        polish,
        pool::CandidatePool,
        space::free_tiers_with_anchors,
    },
};
use glam::DVec3;
use pleochroma::{
    geometry::{
        meet_solver::SolvedTier,
        stone_metrics::{SolidMesh, SolidMetrics},
    },
    optics::materials::GemMaterial,
};
use std::sync::atomic::AtomicBool;

#[cfg(doc)]
use super::optimize_design;

/// What one coordinate descent owns when several share a config: see [`run_search`].
pub(super) struct StartRun {
    /// The evaluation budget of this descent (a soft cap, checked per tier decision).
    pub(super) max_evaluations: usize,
    /// The seed of this descent's sweep orders.
    pub(super) seed: u64,
    /// The `Fast` score of the design the descent starts from.
    pub(super) initial_score: f32,
    /// The threads the descent's candidates may use at once: what decides how many decisions
    /// of a sweep are worked out ahead ([`sweep::Width`]). The result does not depend on it.
    pub(super) threads: usize,
}

/// The preservation baseline the request carries, or one captured from `design`.
fn preservation_baseline_of(
    design: &Design,
    options: &OptimizeOptions,
    hooks: &SearchHooks<'_>,
) -> Result<std::sync::Arc<crate::meet_preservation::MeetPreservationBaseline>, DesignSolveError> {
    if let Some(baseline) = &options.preservation_baseline {
        return Ok(baseline.clone());
    }
    crate::meet_preservation::MeetPreservationBaseline::capture_with(design, hooks.cancel)
        .map(std::sync::Arc::new)
        .map_err(DesignSolveError::Preservation)
}

/// The look a run holds its results to, or `None` when the request neither guards nor badges
/// the look.
///
/// It is the request's own look when it brings one that fits this design (a Retarget: the
/// design before the shift), else the look of the start, which `of_start` measures.
fn look_to_hold(
    design: &Design,
    options: &OptimizeOptions,
    of_start: impl FnOnce() -> LookBaseline,
) -> Option<LookBaseline> {
    (options.look_guard.is_some() || options.look_badges).then(|| {
        options
            .look_baseline
            .as_deref()
            .filter(|given| given.tier_count() == design.tiers.len())
            .cloned()
            .unwrap_or_else(of_start)
    })
}

/// The error of a baseline scoring stopped by the caller.
const fn cancelled_solve() -> DesignSolveError {
    DesignSolveError::Solve(pleochroma::geometry::meet_solver::SolveError::Cancelled)
}

/// The girdle guard measured on the start, or `None` when the request sets no girdle fraction.
fn baseline_guard(
    design: &Design,
    options: &OptimizeOptions,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    planes: &[(glam::DVec3, f64)],
    mesh: &pleochroma::geometry::stone_metrics::SolidMesh,
    metrics: Option<&pleochroma::geometry::stone_metrics::SolidMetrics>,
) -> Option<ShapeGuard> {
    options.min_girdle_fraction.map(|fraction| {
        ShapeGuard::measure(design, solved, planes, mesh, metrics, fraction)
            .with_thinnest_fraction(options.min_girdle_thinnest_fraction)
    })
}

/// The start's manufacturability counts: the flat checks every candidate passes, and the
/// concave tool checks the final `Full` gate adds (nothing for a flat design).
fn baseline_warning_counts(
    design: &Design,
    solved: &[SolvedTier],
    mesh: &SolidMesh,
    metrics: Option<&SolidMetrics>,
) -> BaselineWarningCounts {
    let mut warnings = check_manufacturability_flat_with_geometry(
        design,
        solved,
        Some(mesh),
        metrics,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    warnings.extend(check_concave_tools(
        design,
        solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    BaselineWarningCounts::count(&warnings)
}

/// What the start pays on top of its weighted loss: the shape penalty its candidates pay (zero
/// when the target was read off it) and the pattern penalty, so every score in the run stays
/// comparable.
///
/// # Errors
///
/// A stopped pattern trace is a cancelled baseline.
fn baseline_penalty(
    options: &OptimizeOptions,
    metrics: Option<&SolidMetrics>,
    mesh: &SolidMesh,
    planes: &[(DVec3, f64)],
    stone: &ScoredStone,
    material: &GemMaterial,
    cancel: Option<&AtomicBool>,
) -> Result<f32, DesignSolveError> {
    let shape = shape_penalty(options.active_shape_target(), metrics, mesh, planes);
    let pattern = pattern_penalty(
        options.active_pattern_term(),
        stone.finished(),
        material,
        cancel,
    )
    .ok_or_else(cancelled_solve)?;
    // `shape` is never negative zero, so adding 0.0 changes no bit.
    Ok(shape + pattern)
}

/// Builds [`optimize_design`]'s [`Baseline`].
///
/// Reports [`SearchStage::BaselineFull`] (evaluations `0`, since none of `config`'s budget
/// is spent here) through `hooks` before the one [`ObjectiveFidelity::Full`] scoring this
/// function performs. That scoring is the expensive part (see the parent module's
/// "Cost" section), and without the report a progress display would sit on a frozen
/// counter before the search had started.
///
/// # Errors
///
/// Propagates [`Design::solve`]'s [`DesignSolveError`]. A `Full` scoring stopped by
/// [`SearchHooks::cancel`] is reported as the solve's own cancelled error
/// (`DesignSolveError::Solve(SolveError::Cancelled)`), the same cancellation the callers
/// already read from the flag.
pub(super) fn baseline_report(
    design: &Design,
    material: &GemMaterial,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
    hooks: &SearchHooks<'_>,
) -> Result<Baseline, DesignSolveError> {
    let preservation = preservation_baseline_of(design, options, hooks)?;
    // The validating solve is the baseline's only solve and arrangement beyond the capture's
    // own: its tiers, planes, mesh and metrics are those of `design` as passed.
    let SolvedGeometry {
        facts: baseline_facts,
        solved: baseline_solved,
        planes: baseline_planes,
        mesh: baseline_mesh,
        metrics: baseline_solid,
    } = preservation
        .validate_and_solve_with_geometry(design, options.preservation_policy, hooks.cancel)
        .map_err(DesignSolveError::Preservation)?;
    let baseline_metrics = Some(baseline_solid);
    let weights = &config.weights;
    let lighting = config.lighting;
    hooks.report(0, SearchStage::BaselineFull);
    let warnings = baseline_warning_counts(
        design,
        &baseline_solved,
        &baseline_mesh,
        baseline_metrics.as_ref(),
    );
    // The stone with its concave tools (none for a flat design): every score of the run,
    // the baseline's included, measures the stone the cutter holds.
    let baseline_stone = ScoredStone::of(design, &baseline_solved, &baseline_planes);
    let (baseline_yield, carve_closed) =
        baseline_stone.yield_metrics_checked(&baseline_planes, baseline_metrics.as_ref());
    // A carve that closes now must keep closing in every candidate.
    let warnings = warnings.with_carve_closed(carve_closed);
    let full_timer = preservation.telemetry.phase_slot(PhaseSlot::FullOptics);
    // The `Full` sweep stops when the caller cancels; a stopped sweep is a cancelled baseline
    // (the error the solve reports for it), never a scored one.
    // A sweep whose pose workers could not start is its own error, never a cancel.
    let Some((before, tone_before, before_tone_loss)) = measure_with_tone_cancellable(
        baseline_stone.finished(),
        material,
        weights,
        ObjectiveFidelity::Full,
        lighting,
        hooks.cancel,
    )?
    else {
        return Err(cancelled_solve());
    };
    drop(full_timer);
    let before_yield_loss_pct = yield_loss_pct(design, baseline_yield.as_ref());
    let before_penalty = baseline_penalty(
        options,
        baseline_metrics.as_ref(),
        &baseline_mesh,
        &baseline_planes,
        &baseline_stone,
        material,
        hooks.cancel,
    )?;
    let has_pattern = options.active_pattern_term().is_some();
    let score_of = |components: &ObjectiveComponents, tone: f32| {
        weights.loss_beside_pattern(has_pattern, components, before_yield_loss_pct, tone)
            + before_penalty
    };
    let before_score = score_of(&before, before_tone_loss);
    // Same planes and yield, re-scored at `Fast` so `run_search` compares like with like
    // (see `Baseline::before_score_fast`). The tone is measured only when it is weighted.
    let fast_timer = preservation.telemetry.phase_slot(PhaseSlot::FastOptics);
    let (before_fast, before_fast_tone, before_fast_tone_loss) = measure_with_tone(
        baseline_stone.finished(),
        material,
        weights,
        ObjectiveFidelity::Fast,
        lighting,
    );
    drop(fast_timer);
    let before_score_fast = score_of(&before_fast, before_fast_tone_loss);
    let (free, anchors) =
        free_tiers_with_anchors(design, options, &baseline_solved, &baseline_planes);
    // The start closes (the gate that returned the geometry requires it), so the guard and
    // the look baseline read the one mesh already built.
    let guard = baseline_guard(
        design,
        options,
        &baseline_solved,
        &baseline_planes,
        &baseline_mesh,
        baseline_metrics.as_ref(),
    );
    let look = look_to_hold(design, options, || {
        LookBaseline::measure(
            design,
            &baseline_solved,
            &baseline_planes,
            &baseline_mesh,
            baseline_facts.shape,
        )
    });
    Ok(Baseline {
        preservation,
        facts: baseline_facts,
        before,
        before_score,
        before_score_fast,
        before_yield_loss_pct,
        tone_before,
        // A candidate keeps the start's tone, both measured by the quick scoring.
        warnings: warnings.with_tone_floor(weights, before_fast_tone),
        free,
        anchors,
        guard,
        look,
    })
}

/// [`optimize_design`]'s coordinate-descent stage itself -- see that function's own
/// doc comment for the algorithm. Returns the design the stage ended on, that
/// design's own [`ObjectiveFidelity::Fast`] score (so [`run_polish_stage`] does not
/// have to re-evaluate the point it starts from), how many candidate evaluations
/// were spent, and whether [`SearchHooks::cancel`] cut it short.
///
/// When [`OptimizeConfig::polish_start_step_deg`] is disabled (`None` or non-positive),
/// the hand-off check below never fires, so the candidates tried and accepted are the
/// same as the plain coordinate search.
///
/// `pool` collects the best accepted candidates by `Fast` score (see [`CandidatePool`]): the
/// candidates the request keeps plus the full-fidelity gate's reserve of fallbacks. The
/// starting design's own `Fast` score keeps none of them out. An offer clones the accepted design only when
/// the pool keeps it; a disabled pool ignores the offers.
///
/// `start` carries the values a run owns when several starts share one config: its slice of
/// the evaluation budget, its sweep seed, the `Fast` score of `design` (the point it starts
/// from) and the threads it may use. A single-start search passes the config's own values,
/// the baseline's `Fast` score and the machine's threads.
///
/// The decisions of a sweep (the axial line search, then one pair per free tier) are taken in
/// order, each from the state the one before left. Several of them are worked out at once on
/// threads of their own and read in that order ([`Descent::sweep`], [`sweep`]); the result is
/// the same for any number of threads.
pub(super) fn run_search(
    design: &Design,
    config: &OptimizeConfig,
    ctx: &SearchContext,
    baseline: &Baseline,
    pool: CandidatePool,
    hooks: &SearchHooks<'_>,
    start: &StartRun,
) -> CoordinateStageOutcome {
    let free = &baseline.free;
    let sweeps = Sweeps {
        ctx,
        baseline,
        hooks,
        max_evaluations: start.max_evaluations,
    };
    let mut descent = Descent {
        current: design.clone(),
        // Seeded from the `Fast` baseline, never `baseline.before_score` (`Full`): every
        // candidate compared against the score is scored at `Fast`, so a `Full` start could
        // accept a candidate that only reproduces the starting point (see
        // `Baseline::before_score_fast`).
        score: start.initial_score,
        evaluations: 0,
        pool,
        width: Width::new(start.threads),
        cancelled: false,
    };
    let mut step_deg = config.initial_step_deg;
    let mut sweep_index = 0u64;

    while step_deg >= config.min_step_deg && descent.evaluations < start.max_evaluations {
        let order = seeded_permutation(
            free.len(),
            start.seed ^ sweep_index.wrapping_mul(0x9E37_79B9_7F4A_7C15),
        );
        sweep_index += 1;
        // The axial family is tried first, within the same evaluation budget: a multi-way
        // meet need not wait for one coordinate to cross an infeasible region.
        let tasks: Vec<SweepTask> = std::iter::once(SweepTask::Axial)
            .chain(order.iter().map(|&slot| SweepTask::Tier(free[slot])))
            .collect();
        let improved = descent.sweep(&tasks, step_deg, &sweeps);
        if descent.cancelled {
            break;
        }
        if !improved {
            step_deg /= 2.0;
            // Once the step is this fine, further axis-aligned halving only grinds on a
            // ridge, so hand off to the polish stage (see `optimize_design`'s "Two stages").
            let should_hand_off = config
                .polish_start_step_deg
                .is_some_and(|threshold| threshold > 0.0 && step_deg < threshold);
            if should_hand_off {
                break;
            }
        }
    }

    CoordinateStageOutcome {
        design: descent.current,
        score: descent.score,
        evaluations: descent.evaluations,
        cancelled: descent.cancelled,
        pool: descent.pool,
    }
}

/// What the sweeps of one descent share.
struct Sweeps<'a> {
    ctx: &'a SearchContext<'a>,
    baseline: &'a Baseline,
    hooks: &'a SearchHooks<'a>,
    /// The descent's evaluation budget (a soft cap, checked before every decision).
    max_evaluations: usize,
}

/// Where one coordinate descent stands.
struct Descent {
    /// The design the search stands on, and its `Fast` score.
    current: Design,
    score: f32,
    /// The evaluations of the decisions read so far.
    evaluations: usize,
    pool: CandidatePool,
    /// How many decisions are worked out at once.
    width: Width,
    /// The caller cancelled.
    cancelled: bool,
}

impl Descent {
    /// One sweep: the decisions `tasks` in order, at the step `step_deg`. `true` when one of
    /// them improved on the state.
    ///
    /// The next few decisions are worked out at once against the present state
    /// ([`sweep::decide_batch`]) and read in order, each only where the search would have made
    /// it: after a look at the cancel flag and at the budget, and only while the state they
    /// started from still holds. The sweep ends at the budget, and with [`Self::cancelled`]
    /// set when the caller cancelled.
    fn sweep(&mut self, tasks: &[SweepTask], step_deg: f64, run: &Sweeps<'_>) -> bool {
        let mut improved = false;
        let mut next = 0usize;
        while next < tasks.len() {
            if run.hooks.is_cancelled() {
                self.cancelled = true;
                return improved;
            }
            if self.evaluations >= run.max_evaluations {
                break;
            }
            let batch = &tasks[next..next + self.width.of(tasks.len() - next)];
            let decided = sweep::decide_batch(
                batch,
                &SweepState {
                    current: &self.current,
                    score: self.score,
                    step_deg,
                    left: run.max_evaluations - self.evaluations,
                    ctx: run.ctx,
                },
            );
            let mut changed = false;
            for (ahead, decision) in decided.into_iter().enumerate() {
                if ahead > 0 {
                    if run.hooks.is_cancelled() {
                        self.cancelled = true;
                        return improved;
                    }
                    if self.evaluations >= run.max_evaluations {
                        break;
                    }
                }
                next += 1;
                if self.read(decision, run) {
                    // The decisions after this one started from the state before it.
                    changed = true;
                    improved = true;
                    break;
                }
            }
            self.width.learn(changed);
        }
        improved
    }

    /// Reads one decision: counts it, reports it, offers what it accepted to the pool and
    /// moves to the candidate that improves on the state. `true` when the state changed.
    fn read(&mut self, mut decision: Decided, run: &Sweeps<'_>) -> bool {
        decision.read(run.ctx);
        self.evaluations += decision.found.evaluations;
        #[cfg(test)]
        if let Some(elapsed) = decision.axial_time {
            crate::optimize::tests::timing_axial::record_axial(elapsed);
        }
        run.hooks.report(self.evaluations, SearchStage::Coordinate);
        let free = &run.baseline.free;
        // Whatever its score says against the start's: the `Full` ratings decide that.
        for (candidate, score) in &decision.found.accepted {
            self.pool.offer_design(candidate, free, *score);
        }
        // The winner is one of the accepted designs: it moves out of the list, nothing
        // clones it.
        let Some(best) = decision.found.best else {
            return false;
        };
        let (design, score) = decision.found.accepted.swap_remove(best);
        self.current = design;
        self.score = score;
        true
    }
}

/// The polish stage: runs [`polish::run_polish`] from the coordinate stage's end point and
/// applies its result to `current`'s free tiers if it strictly improves on `current_score`.
/// The scoring closure goes through [`build_free_angle_candidate`] and [`evaluate_in_context`],
/// the same solve, closure, guard and manufacturability gate as the coordinate stage. Only
/// free tiers (`baseline.free`) are ever written. Every accepted point is also offered to the
/// candidate pool.
///
/// Disabled ([`OptimizeConfig::polish_start_step_deg`] is `None` or non-positive) it returns
/// at once with zero evaluations.
///
/// Each evaluation reports [`SearchStage::Polish`] with a running total that starts at
/// `coord.evaluations`, so a caller's counter keeps climbing across the hand-off. Only
/// called with `coord.cancelled == false`.
pub(super) fn run_polish_stage(
    baseline: &Baseline,
    config: &OptimizeConfig,
    ctx: &SearchContext,
    hooks: &SearchHooks<'_>,
    coord: CoordinateStageOutcome,
) -> PolishStageOutcome {
    let free = &baseline.free;
    let CoordinateStageOutcome {
        design: current,
        score: current_score,
        evaluations: coord_evaluations,
        cancelled: _,
        mut pool,
    } = coord;
    let Some(start_step) = config
        .polish_start_step_deg
        .filter(|&step| step > 0.0 && !free.is_empty())
    else {
        return PolishStageOutcome {
            current,
            evaluations: 0,
            improvement: 0.0,
            cancelled: false,
            pool,
        };
    };

    let starting_point: Vec<f64> = free.iter().map(|&i| current.tiers[i].angle_deg).collect();
    let max_evaluations = config
        .polish_max_evaluations
        .unwrap_or_else(|| default_polish_evaluations(free.len()));
    let min_spread = config.min_step_deg / 2.0;

    let mut polish_evaluations_done = 0usize;
    let mut best_polished: Option<(Design, f32)> = None;
    let evaluate = |angles: &[f64]| -> f32 {
        let score = build_free_angle_candidate(&current, free, &starting_point, angles, ctx.space)
            .map_or(f32::INFINITY, |candidate| {
                match evaluate_in_context(&candidate, ctx) {
                    CandidateOutcome::Rejected => f32::INFINITY,
                    CandidateOutcome::Accepted { score, design } => {
                        pool.offer_design(&design, free, score);
                        if score < current_score
                            && best_polished.as_ref().is_none_or(|(_, best)| score < *best)
                        {
                            best_polished = Some((*design, score));
                        }
                        score
                    }
                }
            });
        polish_evaluations_done += 1;
        hooks.report(
            coord_evaluations + polish_evaluations_done,
            SearchStage::Polish,
        );
        score
    };

    let result = polish::run_polish(
        &starting_point,
        current_score,
        start_step,
        max_evaluations,
        min_spread,
        &|| hooks.is_cancelled(),
        evaluate,
    );

    let (current, improvement) = best_polished.map_or((current, 0.0), |(improved, score)| {
        (improved, current_score - score)
    });
    PolishStageOutcome {
        current,
        evaluations: result.evaluations,
        improvement,
        cancelled: result.cancelled,
        pool,
    }
}

#[cfg(test)]
mod sweep_tests;
#[cfg(test)]
mod tests;
