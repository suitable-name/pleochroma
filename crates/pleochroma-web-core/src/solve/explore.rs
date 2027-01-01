//! Design Paths as solve Worker jobs: "Look at This Design" (`SolveRequest::ExploreSense`)
//! and "Explore Paths", "Explore Again" and "Explore Further" (`SolveRequest::ExplorePaths`).
//!
//! # Same sensing and run as the desktop
//!
//! [`run_sense`] senses the design the job carries with `sense_design` and answers
//! [`SolveResponse::ExploreSensed`] with the [`SenseResult`]; a design that cannot be sensed
//! answers [`SolveResponse::AnalysisFailed`] with the editor's sentence for it
//! (`NOT_LOOKED_AT`). [`run_explore`] runs the editor's shared entry point
//! (`pleochroma_editor::explore_view::session::run_paths`) on the design or further from a path of
//! the earlier result, on this computer (`LocalScorer`), and answers
//! [`SolveResponse::ExploredPaths`] with the [`ExploreResult`], the solved masts of the base design
//! and of every path's design (for the page's pictures and Preview), `None` for a design that does
//! not solve. A stopped run's finished designs are solved too, within a time budget. A path named by `further` that is no longer in its result answers
//! [`SolveResponse::AnalysisFailed`].
//!
//! # Material
//!
//! Both jobs rate the design's own material as the desktop's sensing and run do: the design's
//! material selection goes through `pleochroma_editor::explore_view::run_material` with the
//! session's custom materials, which resolves a named material, a typed index or the schedule's
//! index and sizes it for the starting stone. A design whose material cannot be used answers
//! [`SolveResponse::AnalysisFailed`] with the catalog's sentence.
//!
//! The carat weights use the specific gravity the page resolved for the design's material, which
//! travels in the job's parameters ([`SenseParams::specific_gravity`],
//! [`ExploreParams::specific_gravity`]) because a [`GemMaterial`] records none.
//!
//! # Progress, cancel and one lane
//!
//! A browser run uses one lane (`lane_plan` on wasm32 always gives one), and the base sensing
//! uses the machine's tracing threads on native. The sensing reports the Sensing stage through
//! [`SolveHooks::on_job`] before every cancel poll, and the run reports every counted progress
//! event after applying it to a [`RunProgress`]: the stage text (`stage_text`), the bar fraction
//! and the stage code (`stage_code`). The Worker's hook throttles those reports and polls the
//! job's cancel URL from them, so progress after every unit keeps the page's solve client from
//! timing the job out. The engine calls its hooks from its lanes and tracing threads; the two
//! wrappers below serialize those calls. A run stopped through `SolveHooks::cancel` answers
//! [`SolveResponse::ExploredPaths`] with the paths it finished and `stopped_early` set.

use std::{
    cell::RefCell,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design,
    explore::{
        EXPLORE_MODEL_VERSION, ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress,
        ExploreResult, ExploreRun, ExploreStage, LocalScorer, PathId, SenseResult, sense_design,
    },
};
use pleochroma_editor::{
    explore_view::{
        RunProgress, run_material, run_paths, stage_code, stage_text, text::NOT_LOOKED_AT,
    },
    solve_policy::solve_cancellably,
};
use serde::{Deserialize, Serialize};

use super::{JobProgress, SolveHooks, SolveResponse};

/// The sentence for an Explore Further whose path is no longer in the earlier result
/// (the desktop's message).
const PATH_GONE_TEXT: &str = "That path is no longer in the result.";

const PATH_MODEL_CHANGED_TEXT: &str =
    "The earlier result used a different Design Paths model. Choose Explore Paths to run again.";

/// How long the masts of a stopped run's paths are recovered for before the remaining paths stay
/// unsolved. Kept under the page's graceful-cancel deadline (`GRACEFUL_CANCEL_MS`, 30 s), after
/// which the Worker is replaced and the whole partial result is lost.
const RECOVERY_BUDGET_MS: f64 = 20_000.0;

/// The solved masts of a run's base design and of each of its paths.
type RunMasts = (Option<Vec<SolvedTier>>, Vec<Option<Vec<SolvedTier>>>);

/// The solved masts of `design` and of every path of `result`, each solved once; `None` for a
/// design that does not solve.
///
/// A graceful stop leaves `hooks.cancel` set and a solve under it answers "cancelled" at once,
/// so the finished designs are solved under a flag of their own; nothing of the search is
/// started again. After a stop the paths are solved only within [`RECOVERY_BUDGET_MS`]. A hard
/// cancel replaces the Worker and needs no flag.
fn solve_run_masts(design: &Design, result: &ExploreResult, hooks: &SolveHooks<'_>) -> RunMasts {
    let own = AtomicBool::new(false);
    let stopped = hooks.cancel.load(Ordering::Relaxed);
    let started = (hooks.now_ms)();
    let base = solve_cancellably(design, &own).ok();
    let paths = result
        .paths
        .iter()
        .map(|path| {
            if stopped && (hooks.now_ms)() - started > RECOVERY_BUDGET_MS {
                return None;
            }
            solve_cancellably(&path.design, &own).ok()
        })
        .collect();
    (base, paths)
}

/// The "Look at This Design" job's inputs: the tilt rating range in degrees from table-up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SenseParams {
    /// The rating range of the tilt: 30 (the default) or 90 degrees from table-up.
    pub tilt_rating_deg: u16,
    /// The specific gravity of the design's material, for the carat estimate.
    pub specific_gravity: Option<f64>,
}

/// The "Explore Paths" job's inputs: the run request, what it may change, and the earlier
/// result and path of an Explore Further run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExploreParams {
    /// The run request (seed, budget, path count, rating range and lighting).
    pub config: ExploreConfig,
    /// What the run may change (the switches, the block and the family list).
    pub options: ExploreOptions,
    /// `Some` for an Explore Further run: the result to continue from and the path.
    pub further: Option<Box<FurtherFrom>>,
    /// The specific gravity of the design's material, for the carat estimate.
    pub specific_gravity: Option<f64>,
}

/// An Explore Further run's starting point: the earlier result and the path explored from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FurtherFrom {
    /// The earlier run's result.
    pub result: ExploreResult,
    /// The path of `result` to continue from.
    pub path: PathId,
}

/// The answer to a look at the design: the sensing result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensedData {
    /// The base design as sensing saw it.
    pub sense: SenseResult,
}

/// The answer to an Explore Paths run: the result and the solved masts for the pictures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExploredData {
    /// The run's result, with the paths it found (or the ones it finished before a stop).
    pub result: ExploreResult,
    /// The solved masts of the base design; `None` when it does not solve.
    pub base_masts: Option<Vec<SolvedTier>>,
    /// One entry per path of `result.paths`, `None` when that path's design does not solve.
    pub path_masts: Vec<Option<Vec<SolvedTier>>>,
}

/// The sensing stage's opening event: the one event the desktop seeds its progress bar with
/// before a look.
const fn sensing_event() -> ExploreProgress {
    ExploreProgress {
        stage: ExploreStage::Sensing,
        family: None,
        done: 0,
        total: 1,
        step: 1,
        steps: 1,
    }
}

/// The answer for a job that cannot run.
const fn analysis_failed(message: String) -> SolveResponse {
    SolveResponse::AnalysisFailed {
        message,
        missing_anchor: false,
    }
}

/// The cancel hook of [`run_sense`]: before each reading of the cancel flag it reports the
/// Sensing stage through [`SolveHooks::on_job`], which the Worker throttles and polls the job's
/// cancel URL from.
struct SensingCancel<'a> {
    on_job: &'a dyn Fn(JobProgress),
    cancel: &'a AtomicBool,
    reporting: Mutex<()>,
}

// SAFETY: the sensing tracers call the cancel hook from their tracing threads, and the
// progress callback (`on_job`) is not `Sync` on its own. `cancelled` holds the `reporting`
// mutex around the call, so no two threads reach the callback at once.
unsafe impl Sync for SensingCancel<'_> {}

impl SensingCancel<'_> {
    /// Reports the Sensing stage, then answers whether the job is cancelled.
    fn cancelled(&self) -> bool {
        let _serial = self
            .reporting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (self.on_job)(JobProgress {
            message: stage_text(&sensing_event(), false),
            fraction: None,
            stage: 0,
        });
        self.cancel.load(Ordering::Relaxed)
    }
}

/// The run's progress hook: the engine calls it from its lanes, so the `Sync` bound on
/// [`ExploreHooks`] requires a callback that can be shared. The progress state is a `RefCell`,
/// which is not `Sync`; a mutex serializes every call, so one lane at a time applies the event,
/// reports it and reaches the caller's progress hook.
struct RunReporting<'a> {
    on_job: &'a dyn Fn(JobProgress),
    progress: Mutex<RefCell<RunProgress>>,
}

// SAFETY: every access to `progress` and every call into `on_job` goes through `report`, which
// takes the `progress` mutex first, so no two threads touch them at once.
unsafe impl Sync for RunReporting<'_> {}

impl<'a> RunReporting<'a> {
    /// Reporting for `on_job`, with no event applied yet.
    fn new(on_job: &'a dyn Fn(JobProgress)) -> Self {
        Self {
            on_job,
            progress: Mutex::new(RefCell::new(RunProgress::default())),
        }
    }

    /// Applies `event` to the progress, then reports the stage text, the bar fraction and the
    /// stage code through `on_job`.
    fn report(&self, event: ExploreProgress) {
        let held = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        let mut progress = held.borrow_mut();
        progress.apply(event);
        // The line reads what the bar reads: a count that arrives late does not step back.
        let shown = progress.as_event().unwrap_or(event);
        let report = JobProgress {
            message: stage_text(&shown, false),
            fraction: Some(progress.fraction()),
            stage: u32::try_from(stage_code(event.stage)).unwrap_or(0),
        };
        // The lock stays held while the caller's hook runs: `on_job` is not `Sync` on its
        // own, so another lane must not enter it at the same time.
        (self.on_job)(report);
        drop(progress);
        drop(held);
    }
}

/// "Look at This Design": senses `design` in the design's own material -- see the module doc
/// comment.
///
/// `None` from `sense_design` (a cancelled look, or a design that cannot be measured) answers
/// [`SolveResponse::AnalysisFailed`] with `NOT_LOOKED_AT`.
#[must_use]
pub fn run_sense(
    design: &Design,
    params: &SenseParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> SolveResponse {
    let selection = design.material.clone();
    let material = match run_material(design, &selection, custom) {
        Ok(material) => material,
        Err(message) => return analysis_failed(message),
    };
    let cancel = SensingCancel {
        on_job: hooks.on_job,
        cancel: hooks.cancel,
        reporting: Mutex::new(()),
    };
    let cancelled = || cancel.cancelled();
    sense_design(
        design,
        &material,
        params.specific_gravity,
        params.tilt_rating_deg,
        None,
        &cancelled,
    )
    .map_or_else(
        || analysis_failed(NOT_LOOKED_AT.to_owned()),
        |sense| SolveResponse::ExploreSensed(Box::new(SensedData { sense })),
    )
}

/// "Explore Paths", "Explore Again" or "Explore Further": runs Design Paths on `design` -- see
/// the module doc comment.
///
/// A design whose material cannot be used, a path missing from its earlier result or a result
/// from another Design Paths model answers [`SolveResponse::AnalysisFailed`]. A stopped run
/// answers the paths it finished with `result.stopped_early` set.
#[must_use]
pub fn run_explore(
    design: &Design,
    params: &ExploreParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> SolveResponse {
    let further = params.further.as_deref();
    if further.is_some_and(|from| from.result.model_version != EXPLORE_MODEL_VERSION) {
        return analysis_failed(PATH_MODEL_CHANGED_TEXT.to_owned());
    }
    let selection = design.material.clone();
    let material = match run_material(design, &selection, custom) {
        Ok(material) => material,
        Err(message) => return analysis_failed(message),
    };
    let reporting = RunReporting::new(hooks.on_job);
    let flag = hooks.cancel;
    let cancelled = || flag.load(Ordering::Relaxed);
    let on_progress = |event: ExploreProgress| reporting.report(event);
    let on_base = |_: &SenseResult| {};
    let explore_hooks = ExploreHooks {
        cancel: &cancelled,
        on_progress: &on_progress,
        on_base: &on_base,
    };
    let earlier_path = further.map(|from| (&from.result, from.path));
    let run = ExploreRun {
        config: &params.config,
        options: &params.options,
        extra: &[],
        hooks: &explore_hooks,
        scorer: &LocalScorer,
        specific_gravity: params.specific_gravity,
    };
    let Some(result) = run_paths(design, &material, earlier_path, &run) else {
        return analysis_failed(PATH_GONE_TEXT.to_owned());
    };
    let (base_masts, path_masts) = solve_run_masts(design, &result, hooks);
    SolveResponse::ExploredPaths(Box::new(ExploredData {
        result,
        base_masts,
        path_masts,
    }))
}

#[cfg(test)]
mod tests;
