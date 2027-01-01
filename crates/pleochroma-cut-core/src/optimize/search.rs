//! The coordinate-descent search.
//!
//! It holds [`OptimizeConfig`]/[`SearchHooks`] (user-visible knobs
//! and cancellation), the deterministic tour order ([`seeded_permutation`]), and
//! [`optimize_design`] with its [`OptimizeOptions`] sibling [`optimize_design_with`],
//! which is split into [`baseline_report`], [`run_search`], [`run_polish_stage`] and
//! [`build_result`] (see "Why this is more than one function" on [`optimize_design`]).

use super::{
    candidate::{BaselineWarningCounts, LookGate, SearchContext, preform_volume},
    guard::ShapeGuard,
    look::LookBaseline,
    objective::ObjectiveComponents,
    options::{OptimizeOptions, OptimizeResult},
    pool::CandidatePool,
    space::{Anchor, SearchSpace},
};
use crate::design::{Design, DesignSolveError};
use pleochroma::{color::metrics::FaceUpTone, optics::materials::GemMaterial};
use std::collections::BTreeMap;

#[cfg(doc)]
use super::{candidate::evaluate_candidate_pair, objective::ObjectiveFidelity, polish};

mod config;
mod descents;
mod multi;
mod result;
mod rows;
mod stages;
pub(super) mod sweep;

#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod test_support;

use config::default_polish_evaluations;
pub use config::{
    OptimizeConfig, effective_starts, inclusive_max_evaluations, inclusive_max_evaluations_for,
};
use descents::{Stages, run_from_rows};
#[cfg(test)]
pub(super) use multi::seen;
use result::{ResultInputs, build_result, changes_something};
use rows::RowsStageOutcome;
use stages::{StartRun, baseline_report, run_polish_stage, run_search};

/// Which phase of [`optimize_design`] a [`SearchHooks::on_progress`] call reports on.
///
/// This allows a caller's progress ticker to distinguish between "the counter is
/// frozen because nothing is happening" (a real hang) and "the counter is frozen
/// because this stage reports different work" (the baseline score, any
/// [`ObjectiveFidelity::Full`] checks of proposed results, and polish, which reports
/// its own evaluations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchStage {
    /// Scoring `design` exactly as given, at [`ObjectiveFidelity::Full`], before
    /// any candidate is tried -- always exactly one report, evaluations `0`. It is reported
    /// when the scoring starts, before it runs, not after it: a caller that times stages
    /// from the reports has this scoring's time in the span that follows the report.
    BaselineFull,
    /// The coordinate-descent stage (see [`optimize_design`]'s "Algorithm"
    /// section).
    Coordinate,
    /// The Nelder-Mead polish stage (see [`optimize_design`]'s "Two stages"
    /// section).
    Polish,
    /// Scoring the point the search ended on, at [`ObjectiveFidelity::Full`],
    /// after the last [`Self::Coordinate`]/[`Self::Polish`] report -- exactly one
    /// report for an ordinary run whose end point passes the gate. A run that asked
    /// for alternatives ([`OptimizeOptions::keep_candidates`] above one), or whose
    /// states fail the gate and fall back on the pool's reserve
    /// ([`OptimizeOptions::pool_capacity`]), scores more states at
    /// [`ObjectiveFidelity::Full`], one by one, and reports this stage again for
    /// every one of them (so a progress display stays on "scoring the result").
    FinalFull,
    /// A multi-start run ([`OptimizeConfig::starts`] above one) drawing and scoring its
    /// extra starting points at [`ObjectiveFidelity::Fast`], one evaluation per draw,
    /// before any descent. The draws are scored side by side on the run's lanes, so the
    /// count a report carries is the total of the draws finished so far, and the calling
    /// thread reports after each draw it ran itself. Never reported by a single-start run.
    Screening,
    /// The row search of a keep-look run that asks for one (`OptimizeOptions::row_search`):
    /// coordinated row moves before the per-tier stages. Never reported by any other run.
    Rows,
}

impl SearchStage {
    /// A small, stable numeric encoding for a caller that needs to carry a
    /// [`SearchStage`] across a boundary this enum can't cross directly -- e.g. a
    /// shared [`std::sync::atomic::AtomicU8`] a progress ticker thread polls, the
    /// same way a caller might already share the running evaluation count.
    /// Paired with [`Self::from_code`].
    #[must_use]
    pub const fn to_code(self) -> u8 {
        match self {
            Self::BaselineFull => 0,
            Self::Coordinate => 1,
            Self::Polish => 2,
            Self::FinalFull => 3,
            Self::Screening => 4,
            Self::Rows => 5,
        }
    }

    /// The inverse of [`Self::to_code`]. Any value outside `0..=5` (never
    /// produced by [`Self::to_code`] itself) decodes to [`Self::Coordinate`],
    /// the stage a progress reader is safest defaulting to before the first real
    /// report arrives.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code {
            0 => Self::BaselineFull,
            2 => Self::Polish,
            3 => Self::FinalFull,
            4 => Self::Screening,
            5 => Self::Rows,
            _ => Self::Coordinate,
        }
    }
}

/// Cooperative cancellation and real progress reporting for [`optimize_design`].
///
/// Unlike `gui::editor::deep_solve` (which calls into an opaque repair search with
/// no checkpoint to poll, hence its "UI-level abandonment" cancellation model),
/// this module owns its entire search loop -- so a real mid-search checkpoint is
/// possible: `cancel` is polled once per tier decision, and `on_progress` is
/// invoked with the running evaluation count and the active [`SearchStage`] at
/// every point this module's own doc comment on [`SearchStage`] names -- including
/// the polish stage's own evaluations, the baseline score, and the full-fidelity
/// checking of proposed results when the run reaches it.
///
/// Every field defaults to `None` ([`SearchHooks::default`]) for a caller (e.g. a
/// test) that wants none of them.
#[derive(Default)]
pub struct SearchHooks<'a> {
    /// Flag polled during the search; setting it stops the search early. The search stops
    /// within one candidate pair, and the final scoring honors it as well: the validating
    /// solve and the [`ObjectiveFidelity::Full`] sweep of the end point are stopped by the
    /// flag too. A run cancelled before its end point was scored reports the design unchanged
    /// (no candidate, `cancelled` set).
    pub cancel: Option<&'a std::sync::atomic::AtomicBool>,
    /// Callback invoked with the evaluation count and current stage.
    pub on_progress: Option<&'a dyn Fn(usize, SearchStage)>,
    /// Callback invoked by a multi-start run ([`OptimizeConfig::starts`] above one) on
    /// the calling thread, each time the lane the caller's thread runs begins a start
    /// (descent or polish). Never called by a single-start run.
    pub on_start: Option<&'a dyn Fn(StartProgress)>,
}

/// What a multi-start run tells [`SearchHooks::on_start`].
///
/// Which start the calling thread's lane is beginning, out of how many, and the best
/// `Fast` score any finished start has reached so far (the starting design's own `Fast`
/// score before the first wave ends).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StartProgress {
    /// Zero-based index of the start (`0` is the design's own descent).
    pub index: usize,
    /// How many starts are planned or already run (at least `index + 1`).
    pub count: usize,
    /// The best `Fast` score reached so far, the internal loss (lower is better).
    pub best_fast_score: f32,
}

impl SearchHooks<'_> {
    fn is_cancelled(&self) -> bool {
        self.cancel
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn report(&self, evaluations: usize, stage: SearchStage) {
        if let Some(on_progress) = self.on_progress {
            on_progress(evaluations, stage);
        }
    }
}

/// One splitmix64 step, the PRNG behind [`seeded_permutation`]. Not cryptographic; it
/// avoids a `rand` dependency for that one shuffle.
pub(super) const fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A Fisher-Yates shuffle of `0..len` seeded by `seed`: the order in which
/// [`optimize_design`]'s coordinate search visits free tiers. Each sweep gets its own
/// permutation (the sweep index is mixed into `seed`). A plain `Vec` is used, never a hash
/// collection, so the order is deterministic (see the parent module's "Determinism" section).
pub(super) fn seeded_permutation(len: usize, seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    let mut state = seed;
    for i in (1..len).rev() {
        // The remainder is below `i + 1`, which is a `usize`, so it always fits.
        let r = usize::try_from(splitmix64_next(&mut state) % (i as u64 + 1))
            .expect("a remainder below a usize bound fits in usize");
        order.swap(i, r);
    }
    order
}

/// One accepted change [`optimize_design`] proposes: tier `index`'s angle moves from
/// `from_deg` to `to_deg`. Never applied by this module itself -- see
/// [`super::apply_optimize_outcome`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AngleChange {
    /// Tier position this refers to.
    pub index: usize,
    /// Tier angle before the change, in degrees.
    pub from_deg: f64,
    /// Tier angle after the change, in degrees.
    pub to_deg: f64,
}

/// What [`optimize_design`] found.
///
/// The before/after objective (always measured at [`ObjectiveFidelity::Full`],
/// even though the search itself uses [`ObjectiveFidelity::Fast`] -- see the
/// parent module's "Cost" section), how many candidate evaluations it
/// spent getting there, and which tiers it would change.
#[derive(Debug, Clone, PartialEq)]
pub struct OptimizeOutcome {
    /// Source, score inputs and complete accepted depths, also retained over worker transport.
    pub provenance: Option<super::OptimizationProvenance>,
    /// Objective components of the starting design.
    pub before: ObjectiveComponents,
    /// Combined score of the starting design, the internal loss (lower is better).
    pub before_score: f32,
    /// `100.0 -` the starting design's own
    /// [`crate::yield_metrics::volumetric_yield`] percentage -- the same figure
    /// [`super::objective::ObjectiveWeights::score_with_yield`] blended into
    /// [`Self::before_score`] at [`OptimizeConfig::weights`]'s own
    /// `yield_weight`, reported here too so a before/after report can show the
    /// yield term even when `yield_weight == 0.0` left it out of the score
    /// itself.
    pub before_yield_loss_pct: f32,
    /// Objective components after applying the changes.
    pub after: ObjectiveComponents,
    /// Combined score (internal loss) after applying the changes. Never above
    /// [`Self::before_score`]: when the search's end point does not measure as an
    /// improvement at [`ObjectiveFidelity::Full`], the outcome proposes no change and
    /// `after` is `before`.
    pub after_score: f32,
    /// [`Self::before_yield_loss_pct`]'s counterpart for the design
    /// [`Self::changes`] produced.
    pub after_yield_loss_pct: f32,
    /// Number of candidate evaluations attempted: each pair direction that reached a solve,
    /// each axial try and each screening draw or row point, whether or not it produced a
    /// design the gates accept. A direction refused before any solve (an unsafe or
    /// out-of-range angle) is not counted.
    pub evaluations: usize,
    /// Proposed angle changes, one per modified tier.
    pub changes: Vec<AngleChange>,
    /// `true` iff [`SearchHooks::cancel`] was observed set before the run ended on its own.
    /// A cancel that reaches the final ratings publishes nothing partial: `after` is
    /// `before` and `changes` is empty.
    pub cancelled: bool,
    /// How many of `evaluations` were spent in the polish stage (see
    /// [`OptimizeConfig::polish_start_step_deg`]) -- `0` when the coordinate stage
    /// was cancelled before reaching it, when polishing is disabled, or when a
    /// freshly-imported design has no free tiers at all.
    pub polish_evaluations: usize,
    /// The score improvement (coordinate stage's ending score minus the polish
    /// stage's, `>= 0.0`) actually adopted from the polish stage by the search's end point.
    /// `0.0` when the best result is not the end point itself but another state of the
    /// candidate pool. `0.0` whenever
    /// `polish_evaluations == 0`, or when the polish stage ran but never beat the
    /// coordinate stage's own result -- the polish stage's point is only ever
    /// adopted when it strictly improves on the score it started from, exactly like
    /// every other candidate this module considers.
    pub polish_improvement: f32,
}

/// Runs a deterministic coordinate (pattern) search over `design`'s free tier angles
/// (see [`super::free_tier_indices`]) to minimize [`super::objective::ObjectiveWeights::score`].
///
/// [`optimize_design_with`] is the same search with an [`OptimizeOptions`] request.
/// Entirely synchronous on the calling thread (aside from the short-lived worker
/// threads [`evaluate_candidate_pair`] spawns per tier decision and, with several
/// starts, the lane threads of the multi-start driver) -- a caller
/// that needs the whole search off the UI thread wraps this call the same way
/// `gui::editor::deep_solve` wraps `solve_meet_points_verified`. `hooks` (see
/// [`SearchHooks`]) is that caller's way to observe progress and request
/// cancellation while this runs.
///
/// # Algorithm
///
/// Greedy coordinate descent with a shrinking step, chosen because it needs no
/// gradient (this objective has none -- a ray can flip from TIR to refract-out at
/// an arbitrary threshold angle) and because every evaluation is independently
/// interpretable (accept/reject), which is what makes the "never propose geometry
/// that fails to close" and "manufacturability must not regress" gates
/// straightforward to enforce per-step.
///
/// Each sweep visits every free tier once, in a fresh [`seeded_permutation`] order,
/// and for each tries `angle + step` and `angle - step` concurrently (via
/// [`evaluate_candidate_pair`]), keeping whichever accepted result has the lower
/// score. A sweep that accepts no improvement at all halves `step`; the coordinate
/// stage stops when `step` would drop below `config.min_step_deg`,
/// [`OptimizeConfig::max_evaluations`] is reached, or `hooks.cancel` is observed
/// set, whichever comes first.
///
/// # Two stages
///
/// Axis-aligned moves stall on a ridge where paired angles (e.g. a crown break and
/// a pavilion main) must move together to hold a critical-angle relation -- see the
/// parent module's "Coordinate descent stalls on diagonal ridges" section, carried
/// into [`super::polish`]'s doc comment. Once a coordinate sweep's
/// halved `step_deg` first drops below [`OptimizeConfig::polish_start_step_deg`],
/// the coordinate stage stops early and a deterministic Nelder-Mead simplex search
/// ([`polish::run_polish`]) takes over from its best point, moving every free
/// tier's angle at once. The polish stage's own point is only adopted if it
/// strictly improves on the score the coordinate stage handed it -- see
/// [`OptimizeOutcome::polish_improvement`]. `polish_start_step_deg: None` (or
/// non-positive) skips this stage entirely and the coordinate stage runs to
/// `min_step_deg` exactly as it did before this stage existed.
///
/// # A freshly-imported design has nothing to optimize
///
/// If [`super::free_tier_indices`] is empty, this returns immediately with
/// `evaluations: 0` and `before == after` -- `hooks.cancel` is never consulted,
/// though `hooks.on_progress` still receives [`baseline_report`]'s one
/// [`SearchStage::BaselineFull`] report, since that scoring happens regardless of
/// whether there turns out to be anything free to search over.
///
/// # Errors
///
/// Propagates [`Design::solve`]'s [`DesignSolveError`] if `design` itself (before any
/// candidate is even tried) does not solve.
///
/// # Panics
///
/// Never in practice: `current` only advances to states that
/// [`super::candidate::evaluate_candidate`] already proved solve, close and do not
/// regress manufacturability.
///
/// # Why this is more than one function
///
/// Split into [`baseline_report`] (measure the starting point), [`run_search`] (the
/// coordinate-descent stage), [`run_polish_stage`] (the Nelder-Mead hand-off) and
/// [`build_result`] (measure the ending point and diff it against the start). The
/// starting-point measurements are bundled in [`Baseline`] and the stage results in
/// [`SearchRunSummary`], which keeps every function under clippy's `too_many_lines`
/// and `too_many_arguments` limits.
pub fn optimize_design(
    design: &Design,
    material: &GemMaterial,
    config: &OptimizeConfig,
    hooks: &SearchHooks<'_>,
) -> Result<OptimizeOutcome, DesignSolveError> {
    optimize_design_with(design, material, config, &OptimizeOptions::default(), hooks)
        .map(|result| result.outcome)
}

/// The result of a run with nothing to move: the starting design, unchanged and unscored anew.
fn unchanged_result(
    baseline: &Baseline,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
) -> OptimizeResult {
    let mut result = OptimizeResult::unchanged(
        OptimizeOutcome {
            provenance: None,
            before: baseline.before,
            before_score: baseline.before_score,
            before_yield_loss_pct: baseline.before_yield_loss_pct,
            after: baseline.before,
            after_score: baseline.before_score,
            after_yield_loss_pct: baseline.before_yield_loss_pct,
            evaluations: 0,
            changes: Vec::new(),
            cancelled: false,
            polish_evaluations: 0,
            polish_improvement: 0.0,
        },
        config.lighting,
        baseline.tone_before,
        (config.weights.tone_weight > 0.0).then_some(config.weights.tone_goal),
    );
    result.keep_look = options.look_guard.is_some();
    result
}

/// [`optimize_design`] with an [`OptimizeOptions`] request, returning ranked alternatives.
///
/// The search is the same two-stage one (see that function's "Algorithm" and "Two
/// stages" sections), over a space the request may widen or narrow, and it returns the
/// best result plus the alternatives.
///
/// With [`OptimizeOptions::default`] this searches exactly the space [`optimize_design`]
/// does (same free tiers, same candidates). Every accepted state is additionally gated
/// against the captured meet network and the outcome carries its provenance, so the
/// outcome is the same except that it is certified (or the run reports no change). The
/// request may
///
/// - let `ScaleReference` tiers with a hinge move too
///   ([`OptimizeOptions::vary_anchored`]; their masts follow their hinges, reported as
///   [`OptimizeResult::mast_changes`]),
/// - let a tier with a target turn without a hinge, leaving the target to set its depth
///   ([`OptimizeOptions::vary_anchored`]),
/// - confine tiers to angle ranges ([`OptimizeOptions::angle_bounds`]),
/// - reject candidates that lose the girdle band or a table facet
///   ([`OptimizeOptions::min_girdle_fraction`]),
/// - keep several distinct end points ([`OptimizeOptions::keep_candidates`]), and
/// - favour options that keep the stone's table size and crown-to-pavilion ratio
///   ([`OptimizeOptions::shape_target`], a penalty in every score).
///
/// The weights may also carry a face-up tone term
/// ([`ObjectiveWeights::tone_weight`](super::objective::ObjectiveWeights::tone_weight),
/// `tone_goal`). The result always reports the tones ([`OptimizeResult::tone_before`],
/// [`OptimizeCandidate::tone`](super::OptimizeCandidate::tone)) and the lighting the run
/// toned under ([`OptimizeResult::lighting`]); [`OptimizeResult::tone_goal`] is
/// `Some` iff the tone was weighted.
///
/// # Several candidates
///
/// During both stages the run keeps the best distinct states it saw by fast score
/// (distinct: some free angle at least the separation apart, see
/// [`OptimizeOptions::candidate_separation_deg`]; the candidates wanted plus a reserve,
/// see [`OptimizeOptions::pool_capacity`]). At the end the end point and then those
/// states, best fast score first, are re-scored at [`ObjectiveFidelity::Full`], one by
/// one (cancellable between scorings; each reports [`SearchStage::FinalFull`]), until
/// [`OptimizeOptions::keep_candidates`] of them have passed the gate: a state that
/// changes something and scores no worse than the starting design becomes one of
/// [`OptimizeResult::candidates`], best full score first, and `outcome` describes the
/// first of them. With one candidate (the default) and an end point that passes there is
/// no extra scoring and the list holds the end point alone; only when a state fails the
/// gate is the next one scored, so the reserve costs nothing until it is needed.
///
/// # Errors
///
/// Propagates [`Design::solve`]'s [`DesignSolveError`] if `design` itself (before any
/// candidate is even tried) does not solve.
///
/// # Panics
///
/// Never in practice; see [`optimize_design`].
pub fn optimize_design_with(
    design: &Design,
    material: &GemMaterial,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
    hooks: &SearchHooks<'_>,
) -> Result<OptimizeResult, DesignSolveError> {
    // Values that would break the run (a zero or NaN step) are replaced before anything reads
    // them; a valid configuration passes through unchanged.
    let config = &config.sanitised();
    let options = &options.sanitised_for(design);
    // A baseline the caller supplies may have served earlier operations: this run reports
    // only what it adds to its counters. A baseline captured here starts at zero.
    let diagnostics_start = options.preservation_baseline.as_ref().map_or_else(
        crate::meet_preservation::SearchDiagnostics::default,
        |baseline| baseline.diagnostics(),
    );
    let baseline = baseline_report(design, material, config, options, hooks)?;

    if baseline.free.is_empty() && super::constrained::movable_masts(design, options).is_empty() {
        let mut result = unchanged_result(&baseline, config, options);
        super::provenance::stamp_result_since(
            design,
            material,
            config,
            options,
            &baseline.preservation,
            &super::provenance::StampBasis {
                diagnostics_start,
                original_facts: baseline.facts,
                scored: Vec::new(),
            },
            &mut result,
        )?;
        return Ok(result);
    }

    let space = search_space(design, options, &baseline);
    let ctx = search_context(
        design,
        material,
        config,
        options,
        &baseline,
        &space,
        hooks.cancel,
    );
    let pool = CandidatePool::new(
        options.pool_capacity(),
        options.separation_deg(config.min_step_deg),
    );
    let row_outcome = match options.row_search {
        Some(row_search) if ctx.look_gate.is_some() => {
            rows::run_rows_stage(design, config, &ctx, &baseline, pool, hooks, row_search)
        }
        _ => RowsStageOutcome::skipped(design, baseline.before_score_fast, pool),
    };
    let stages = Stages {
        options,
        ctx: &ctx,
        baseline: &baseline,
    };
    let (current, mut rivals, summary) =
        run_from_rows(&stages, config, hooks, design, row_outcome).with_rivals(&baseline.free);
    // A pool state that is the start again is no candidate: rating it would only cost time.
    rivals.retain(|rival| changes_something(design, &rival.design));

    let (mut result, scored) = build_result(&ResultInputs {
        design,
        current: &current,
        rivals: &rivals,
        keep: options.candidate_capacity(),
        ctx: &ctx,
        baseline: &baseline,
        hooks,
        summary: &summary,
    })?;
    super::provenance::stamp_result_since(
        design,
        material,
        config,
        options,
        &baseline.preservation,
        &super::provenance::StampBasis {
            diagnostics_start,
            original_facts: baseline.facts,
            scored,
        },
        &mut result,
    )?;
    Ok(result)
}

/// The space a run over `design` searches: the request's angle bounds, the measured hinges and
/// the projection onto the starting design's meet network.
fn search_space(design: &Design, options: &OptimizeOptions, baseline: &Baseline) -> SearchSpace {
    let mut space = SearchSpace::new(options, baseline.anchors.clone());
    space.feasible = Some(super::constrained::FeasibleSpace {
        baseline: baseline.preservation.clone(),
        free: baseline.free.clone(),
        masts: super::constrained::movable_masts(design, options),
        policy: options.preservation_policy,
        // The request is a projection-only input (`OptimizeOptions::turn_request`): a search
        // judges every probe by its own turn, and its scoring identity does not record one.
        turn_request: None,
    });
    space
}

/// What every stage of a run reads: the fixed inputs, the gates and the space.
///
/// A request with a look guard gates every candidate on it. A request that only asks for look
/// badges measures a report at the final scoring and gates nothing.
fn search_context<'a>(
    design: &Design,
    material: &'a GemMaterial,
    config: &'a OptimizeConfig,
    options: &'a OptimizeOptions,
    baseline: &'a Baseline,
    space: &'a SearchSpace,
    cancel: Option<&'a std::sync::atomic::AtomicBool>,
) -> SearchContext<'a> {
    SearchContext {
        cancel,
        material,
        weights: &config.weights,
        baseline_warnings: &baseline.warnings,
        lighting: config.lighting,
        space,
        guard: baseline.guard.as_ref(),
        shape_target: options.active_shape_target(),
        pattern_term: options.active_pattern_term(),
        preform_volume: preform_volume(design),
        look_gate: options
            .look_guard
            .as_ref()
            .zip(baseline.look.as_ref())
            .map(|(guard, baseline)| LookGate { guard, baseline }),
        look_badges: if options.look_badges && options.look_guard.is_none() {
            baseline.look.as_ref()
        } else {
            None
        },
    }
}

/// The single-descent search: the coordinate stage from `design` itself, then the polish
/// stage. What [`optimize_design_with`] runs whenever [`effective_starts`] is one.
/// `initial_score` is the `Fast` score of `design`: the baseline's own, or the row stage's best
/// for a keep-look run with a row search.
fn run_single_start(
    design: &Design,
    config: &OptimizeConfig,
    ctx: &SearchContext,
    baseline: &Baseline,
    pool: CandidatePool,
    hooks: &SearchHooks<'_>,
    initial_score: f32,
) -> (Design, CandidatePool, SearchRunSummary) {
    let start = StartRun {
        max_evaluations: config.max_evaluations,
        seed: config.seed,
        // The one descent of the run has the machine to itself.
        threads: super::multistart::descent_threads(1),
        initial_score,
    };
    let coord = run_search(design, config, ctx, baseline, pool, hooks, &start);
    let coord_evaluations = coord.evaluations;
    let coord_cancelled = coord.cancelled;
    let coord_score = coord.score;

    let polish = if coord_cancelled {
        PolishStageOutcome {
            current: coord.design,
            evaluations: 0,
            improvement: 0.0,
            cancelled: true,
            pool: coord.pool,
        }
    } else {
        run_polish_stage(baseline, config, ctx, hooks, coord)
    };

    let summary = SearchRunSummary {
        evaluations: coord_evaluations + polish.evaluations,
        cancelled: coord_cancelled || polish.cancelled,
        polish_evaluations: polish.evaluations,
        polish_improvement: polish.improvement,
        starts_run: 1,
        best_start: 0,
        // The polish stage reports what it gained on the coordinate stage's score.
        end_score: coord_score - polish.improvement,
    };
    (polish.current, polish.pool, summary)
}

/// [`optimize_design`]'s "measure the starting point" half, bundled into one
/// struct: the [`Design::solve`]'d, [`ObjectiveFidelity::Full`]-scored baseline,
/// the [`BaselineWarningCounts`] every candidate gets checked against, and the
/// free tier indices the search is allowed to move.
struct Baseline {
    preservation: std::sync::Arc<crate::meet_preservation::MeetPreservationBaseline>,
    /// The facts of the starting design's own validation under the run's policy.
    facts: crate::meet_preservation::PreservationFacts,
    before: ObjectiveComponents,
    before_score: f32,
    /// The starting design scored at [`ObjectiveFidelity::Fast`]: what [`run_search`]
    /// seeds its current score from. Every candidate is scored `Fast` too (see the
    /// parent module's "Cost" section). Comparing against the `Full` figure
    /// would mix fidelities, and the two can differ by a lot on the same design, so a
    /// candidate that changes nothing could read as an improvement.
    before_score_fast: f32,
    /// The yield loss that `weights.score_with_yield` blended into
    /// [`Self::before_score`], kept so [`OptimizeOutcome::before_yield_loss_pct`]
    /// reports the same figure.
    before_yield_loss_pct: f32,
    /// The starting design's face-up tone, from the `Full` baseline scoring (always
    /// measured, weighted or not).
    tone_before: Option<FaceUpTone>,
    warnings: BaselineWarningCounts,
    free: Vec<usize>,
    /// Where each anchored free tier turns, read from the starting design's own solve.
    anchors: BTreeMap<usize, Anchor>,
    /// The girdle/table guard measured on the starting design, when the request
    /// asked for one (and the starting design closes, so there is something to keep).
    guard: Option<ShapeGuard>,
    /// The starting design's zones, shares, angles and proportions, measured when the
    /// request has a look guard or asks for look badges (and the starting design closes).
    look: Option<LookBaseline>,
}

/// [`run_search`]'s return: the design and score the coordinate stage ended on, its
/// evaluation count, whether [`SearchHooks::cancel`] cut it short, and the candidate
/// pool so far. Bundled so [`run_polish_stage`] stays under clippy's
/// `too_many_arguments` limit.
struct CoordinateStageOutcome {
    design: Design,
    score: f32,
    evaluations: usize,
    cancelled: bool,
    pool: CandidatePool,
}

/// [`run_polish_stage`]'s return: the design it ended on (whether or not the polish
/// stage's own point was actually adopted), how many evaluations the polish stage
/// spent, the score improvement adopted (`0.0` if none), whether cancellation cut it
/// short, and the candidate pool as it ended. [`build_result`] always re-solves and
/// re-scores `current` at [`ObjectiveFidelity::Full`], so no `Fast` score is kept.
struct PolishStageOutcome {
    current: Design,
    evaluations: usize,
    improvement: f32,
    cancelled: bool,
    pool: CandidatePool,
}

/// What a finished search run reports beyond the design it ended on, for
/// [`build_result`].
struct SearchRunSummary {
    evaluations: usize,
    cancelled: bool,
    polish_evaluations: usize,
    polish_improvement: f32,
    /// How many starts ran (`1` for a single-start search).
    starts_run: usize,
    /// Which start's end point is the result (`0` is the design's own descent).
    best_start: usize,
    /// The `Fast` score of the end point: what two descents of one run are compared by
    /// (`descents::merged_descents`).
    end_score: f32,
}
