//! The cancellable "Optimize" action, run off the UI thread.
//!
//! It follows the shape of `deep_solve.rs`: a worker thread, an `Arc<AtomicBool>` cancel
//! flag and `Weak::upgrade_in_event_loop` progress.
//!
//! [`spawn_optimize_run`] is the Optimize tab's entry point. Retarget's Optimize mode has
//! its own worker in `callbacks::retarget_actions::optimize_run`.
//!
//! # Why not the `gui::batch` shape
//!
//! `gui::batch::tilt` and `gui::batch::batch_queue` distribute independent whole-design
//! work items across local lanes and a remote dispatcher. One design's coordinate search
//! is a single evolving state whose sweeps depend on each other, so it reuses only what
//! lives in `pleochroma_cut_core::optimize`: `evaluate_candidate_pair`'s two-thread
//! evaluation of a tier's `+step`/`-step` candidates. Remote dispatch would need
//! `pleochroma-net`'s wire protocol extended.
//!
//! # Real progress, not just elapsed time
//!
//! `deep_solve` reports only elapsed time, because its repair search has no loop this
//! crate controls. `optimize_design` runs this crate's own loop, so
//! [`OptimizeSolveProgress`] carries the real evaluation count (from
//! [`pleochroma_cut_core::optimize::SearchHooks::on_progress`]) alongside elapsed time.
//!
//! A ticker thread throttles how often the UI thread is asked to redraw. `on_progress` runs
//! after every tier decision and only stores into a shared [`AtomicUsize`]; the ticker
//! alone calls `Weak::upgrade_in_event_loop`.
//!
//! # Hinges are measured on the worker
//!
//! A run that varies anchored tiers needs each tier's hinge, which needs a solved design.
//! The worker solves once and measures them, because the UI thread must never solve
//! synchronously and its cached solve may be a frame behind the design. The angle ranges, the
//! number of movable tiers and the lanes of the run are planned from that one solve too.
//!
//! # Cancellation is a real mid-search checkpoint
//!
//! `optimize_design` polls `cancel` once per tier decision, so the search stops within one
//! `evaluate_candidate_pair` call. The final scoring of the end point (a validating solve and one
//! tilt sweep) polls the flag too, so the result arrives at once. A run cancelled before its end
//! point was scored reports the design unchanged. Unlike `deep_solve`, a cancelled run keeps its
//! [`OptimizeRunOutcome::Cancelled`] result rather than discarding it.
//!
//! The callbacks in `callbacks::solve_actions` start a run. The candidate the cutter keeps is
//! applied by `pleochroma_editor::optimize_view::apply_candidate` as one undo step, with the
//! tiers that follow a relation, never straight into `Design`.

mod ticker;

#[cfg(test)]
mod manual_tests;

use crate::gui::{
    background::panic_text,
    thread_start::{refusal_sentence, start_thread},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design, DesignSolveError, OptimizeResult, SearchHooks, free_tier_indices_with,
    optimize::{SearchStage, StartProgress, inclusive_max_evaluations_for},
    optimize_design_with,
};
use pleochroma_editor::optimize_view::{
    RunDraft, RunPlan, optimize_availability, planned_lanes, prepare_optimize_material,
};
use slint::{ComponentHandle, Weak};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
    },
    time::Duration,
};
use ticker::{TickerFeeds, finish_run, spawn_ticker};

/// Progress redraw interval. Cheap next to a search that takes hundreds of milliseconds to
/// hundreds of seconds (see `pleochroma_cut_core::optimize`'s "Cost first" section).
const TICK_INTERVAL: Duration = Duration::from_millis(250);

/// Handle returned by [`spawn_optimize_run`]. Cancelling is a checkpoint inside the search, see
/// the module docs.
pub struct OptimizeSolveHandle {
    cancel: Arc<AtomicBool>,
}

impl OptimizeSolveHandle {
    /// Requests cancellation. The search stops at its next checkpoint.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// One progress tick of an optimize run.
///
/// `max_evaluations` is [`inclusive_max_evaluations_for`]'s figure, which includes the polish
/// stages' caps, so the count never passes it. `stage` lets a caller show a stage name instead
/// of a stalled fraction during [`SearchStage::BaselineFull`] and [`SearchStage::FinalFull`].
#[derive(Debug, Clone, Copy)]
pub struct OptimizeSolveProgress {
    pub evaluations: usize,
    pub max_evaluations: usize,
    pub stage: SearchStage,
    /// The several-starts search's latest "start i of n, best ..." report; `None` for a
    /// single start and before the first report.
    pub start: Option<StartProgress>,
    pub elapsed: Duration,
}

/// The latest [`StartProgress`], published as one value under a mutex so the ticker never
/// reads an index, count and score from different reports (three
/// independently relaxed atomics did not publish one coherent tuple). `None` means no report
/// yet.
#[derive(Default)]
struct StartCell {
    latest: Mutex<Option<StartProgress>>,
}

impl StartCell {
    fn store(&self, progress: StartProgress) {
        *self
            .latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(progress);
    }

    fn load(&self) -> Option<StartProgress> {
        *self
            .latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Runs the worker's `work`, turning a panic into its message so the caller can still finish
/// the run (stop the ticker, deliver an outcome). Without it a panicking
/// worker leaves the ticker running and the UI busy forever.
fn catch_worker<R>(work: impl FnOnce() -> R) -> Result<R, String> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|payload| panic_text(payload.as_ref()).to_owned())
}

/// Makes the worker panic once when the UI harness armed it, so a
/// scenario can watch the run end with `Panicked` instead of leaving the ticker and the busy
/// flag behind. The payload is unwound without the panic hook, as a real panic's message is
/// carried by [`catch_worker`].
#[cfg(feature = "ui-harness")]
fn injected_worker_panic() {
    if crate::harness_support::take_optimize_panic() {
        std::panic::resume_unwind(Box::new("injected Optimize worker panic"));
    }
}

/// Without the harness there is nothing to inject.
#[cfg(not(feature = "ui-harness"))]
const fn injected_worker_panic() {}

/// Whether a progress tick delivered on the UI thread may still paint: not after the run's
/// cancel flag was raised.
fn tick_may_paint(cancel: &AtomicBool) -> bool {
    !cancel.load(Ordering::Relaxed)
}

/// The "start K of N" report worth showing at `stage`: dropped once the polish (and the final
/// scoring after it) is running, where the stored report is stale; kept for screening and the
/// coordinate stage.
const fn start_for_stage(
    stage: SearchStage,
    start: Option<StartProgress>,
) -> Option<StartProgress> {
    match stage {
        SearchStage::Polish | SearchStage::FinalFull => None,
        _ => start,
    }
}

/// What a run of the Optimize tab produced: the whole [`OptimizeResult`] (the best outcome,
/// the ranked candidates and the mast changes).
pub enum OptimizeRunOutcome {
    /// The search finished.
    Completed { run: SearchedRun },
    /// Cancelled. `run` holds the partial result found before the checkpoint fired.
    Cancelled { run: SearchedRun },
    /// Cancelled before the search produced anything: the baseline solve or scoring saw the
    /// cancel flag. Nothing was searched, so no result is held and no error is shown.
    CancelledBeforeResult,
    /// `design` did not solve: a block lacks a
    /// [`pleochroma_cut_core::design::MeetConstraint::ScaleReference`] anchor, or a
    /// [`pleochroma_cut_core::TierTarget`] cannot be resolved. The search never started.
    Failed { error: DesignSolveError },
    /// The design's material cannot be rated (not in the catalog, an untraceable refractive
    /// index, or no material at all), or the settings leave nothing to run. `message` is the
    /// editor's own sentence. The search never started, and no other material stands in for an
    /// unusable one.
    Refused { message: String },
    /// The worker thread could not be created; `sentence` is the whole message for the screen.
    NotStarted { sentence: String },
    /// The worker thread panicked; `message` is the panic text. The run is over and nothing
    /// was searched to the end.
    Panicked { message: String },
}

/// What a search that ran found, and the lanes it used.
pub struct SearchedRun {
    /// The best outcome, the ranked candidates and the mast changes.
    pub result: OptimizeResult,
    /// How many lanes the run used.
    pub lanes: usize,
}

/// Everything [`spawn_optimize_run`]'s worker thread needs, moved onto it. Bundled so the
/// function signature stays short.
pub struct OptimizeRunRequest {
    /// The design to search. Its own material selection is what the objective rates.
    pub design: Arc<Design>,
    /// The catalogue's custom materials when Optimize was launched. The objective uses the
    /// same resolved material as the viewport (via `design_stone_material`), including any
    /// `refractive_index_override`.
    pub custom_materials: Arc<Vec<GemMaterial>>,
    /// The read form: the search knobs, what may change, the selection and the typed ranges.
    /// The worker completes it with the hinges of its solve.
    pub draft: RunDraft,
    /// How many threads the machine offers, for the lanes of the run.
    pub available_threads: usize,
}

/// Spawns the search worker and its progress ticker off the UI thread.
///
/// `on_progress` runs on the UI event loop about every [`TICK_INTERVAL`] while the search runs;
/// `on_done` runs once with the final outcome. Generic over the UI handle so this module does not
/// depend on `crate::MainWindow`, as in `deep_solve::spawn_deep_solve`.
pub fn spawn_optimize_run<T, P, D>(
    ui_weak: Weak<T>,
    request: OptimizeRunRequest,
    on_progress: P,
    on_done: D,
) -> OptimizeSolveHandle
where
    T: ComponentHandle + 'static,
    P: Fn(&T, OptimizeSolveProgress) + Send + 'static + Clone,
    D: FnOnce(&T, OptimizeRunOutcome) + Send + 'static,
{
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_ticker = Arc::clone(&cancel);
    let cancel_worker = Arc::clone(&cancel);
    let done_flag = Arc::new(AtomicBool::new(false));
    let done_ticker = Arc::clone(&done_flag);
    let evaluations_done = Arc::new(AtomicUsize::new(0));
    let evaluations_ticker = Arc::clone(&evaluations_done);
    // Shown until the worker's first report arrives.
    let stage_done = Arc::new(AtomicU8::new(SearchStage::BaselineFull.to_code()));
    let stage_ticker = Arc::clone(&stage_done);
    let start_done = Arc::new(StartCell::default());
    let start_ticker = Arc::clone(&start_done);
    let ticker_ui = ui_weak.clone();
    // Covers screening, the coordinate stage and each kept start's polish. The worker
    // refines the free-tier count once the hinges are known.
    let max_evaluations = Arc::new(AtomicUsize::new(inclusive_max_evaluations_for(
        &request.draft.config,
        request.draft.options.keep_candidates,
        free_tier_indices_with(&request.design, &request.draft.options).len(),
    )));
    let max_evaluations_ticker = Arc::clone(&max_evaluations);

    let ticker = TickerFeeds {
        cancel: cancel_ticker,
        done: done_ticker,
        stage: stage_ticker,
        evaluations: evaluations_ticker,
        max_evaluations: max_evaluations_ticker,
        start: start_ticker,
    };
    // Both sides can take `on_done`, so a refused thread still ends the run.
    let on_done = Arc::new(Mutex::new(Some(on_done)));
    let refusal = (
        ui_weak.clone(),
        Arc::clone(&on_done),
        Arc::clone(&done_flag),
    );

    let started = spawn_ticker(ticker_ui, ticker, on_progress).and_then(|()| {
        start_thread("optimize-search", move || {
            let hooks = SearchHooks {
                cancel: Some(&cancel_worker),
                on_progress: Some(&|evaluations: usize, stage: SearchStage| {
                    evaluations_done.store(evaluations, Ordering::Relaxed);
                    stage_done.store(stage.to_code(), Ordering::Relaxed);
                }),
                on_start: Some(&|progress: StartProgress| start_done.store(progress)),
            };
            let guarded = catch_worker(|| {
                injected_worker_panic();
                plan_and_search(request, &hooks, &max_evaluations)
            });
            // Set on every path, a panic included, so the ticker stops.
            done_flag.store(true, Ordering::Relaxed);
            let cancelled = cancel_worker.load(Ordering::Relaxed);
            let outcome = match guarded {
                Ok(result) => run_outcome_for(cancelled, result),
                Err(message) => OptimizeRunOutcome::Panicked { message },
            };
            let _ = ui_weak.upgrade_in_event_loop(move |ui| finish_run(&ui, &on_done, outcome));
        })
        .map(|_| ())
    });
    if let Err(error) = started {
        let (ui_refused, on_done, ticker_done) = refusal;
        // Stops a ticker that did start.
        ticker_done.store(true, Ordering::Relaxed);
        let sentence = refusal_sentence("Optimize cannot start", &error);
        let _ = ui_refused.upgrade_in_event_loop(move |ui| {
            finish_run(&ui, &on_done, OptimizeRunOutcome::NotStarted { sentence });
        });
    }

    OptimizeSolveHandle { cancel }
}

/// Why a run produced nothing to search with.
#[derive(Debug, Clone)]
enum RunFailure {
    /// The design does not solve.
    Solve(DesignSolveError),
    /// The design's material cannot be rated; the editor's sentence.
    Material(String),
    /// The settings cannot be run (no hinges, or nothing to move); the editor's sentence.
    Settings(String),
}

/// What the worker's one solve prepares for the search.
#[derive(Debug)]
struct PreparedRun {
    plan: RunPlan,
    material: GemMaterial,
    lanes: usize,
}

/// Plans the run on the worker and searches it, telling the ticker the final evaluation count.
fn plan_and_search(
    request: OptimizeRunRequest,
    hooks: &SearchHooks<'_>,
    max_evaluations: &AtomicUsize,
) -> Result<SearchedRun, RunFailure> {
    let OptimizeRunRequest {
        design,
        custom_materials,
        draft,
        available_threads,
    } = request;
    let PreparedRun {
        plan,
        material,
        lanes,
    } = prepare_run_inputs(&design, &custom_materials, draft, available_threads)?;
    max_evaluations.store(
        inclusive_max_evaluations_for(
            &plan.config,
            plan.options.keep_candidates,
            plan.movable_tiers,
        ),
        Ordering::Relaxed,
    );
    optimize_design_with(&design, &material, &plan.config, &plan.options, hooks)
        .map(|result| SearchedRun { result, lanes })
        .map_err(RunFailure::Solve)
}

/// The worker's one solve. It rates the design's own material on the starting stone's planes as
/// the render does (see `prepare_optimize_material`), so the tone objective's face-up color
/// matches the render, then completes the draft with the hinges and ranges and counts the lanes.
///
/// # Errors
///
/// In this order: [`RunFailure::Solve`] when the design does not solve, the same error the search
/// would give; [`RunFailure::Material`] when the material is unusable: it is refused, never
/// replaced; [`RunFailure::Settings`] when the draft cannot be prepared or nothing can move.
fn prepare_run_inputs(
    design: &Design,
    custom: &[GemMaterial],
    draft: RunDraft,
    available_threads: usize,
) -> Result<PreparedRun, RunFailure> {
    let solved = design.solve().map_err(RunFailure::Solve)?;
    let material = prepare_optimize_material(design, &solved, custom)
        .map_err(RunFailure::Material)?
        .gem;
    let plan = draft
        .prepare(design, Some(&solved))
        .map_err(RunFailure::Settings)?;
    let (available, reason) =
        optimize_availability(design, plan.config.max_evaluations, &plan.options);
    if !available {
        return Err(RunFailure::Settings(reason));
    }
    let lanes = planned_lanes(&plan.config, plan.movable_tiers, available_threads);
    Ok(PreparedRun {
        plan,
        material,
        lanes,
    })
}

/// Maps the worker's result to the UI outcome. A cancelled run keeps its partial
/// [`OptimizeResult`]. A cancel that stopped the baseline solve or scoring is
/// [`OptimizeRunOutcome::CancelledBeforeResult`], not a failure. Any other solve failure wins
/// even when cancelled, since it was never searched.
fn run_outcome_for(
    cancelled: bool,
    result: Result<SearchedRun, RunFailure>,
) -> OptimizeRunOutcome {
    match result {
        Err(RunFailure::Solve(error)) if cancelled && error.is_cancelled() => {
            OptimizeRunOutcome::CancelledBeforeResult
        }
        Err(RunFailure::Solve(error)) => OptimizeRunOutcome::Failed { error },
        Err(RunFailure::Material(message) | RunFailure::Settings(message)) => {
            OptimizeRunOutcome::Refused { message }
        }
        Ok(run) if cancelled => OptimizeRunOutcome::Cancelled { run },
        Ok(run) => OptimizeRunOutcome::Completed { run },
    }
}

#[cfg(test)]
mod tests;
