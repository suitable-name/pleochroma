//! Harness counters, landing probes and the one-time Optimize worker panic.

use super::fault_guard::{ArmedFault, OneShot};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

/// How many times the Optimize pattern jobs solved the starting stone of each run, by run id.
/// Keyed by run so a job of another run or scenario cannot move the count of the run a scenario
/// watches.
static PATTERN_BASE_SOLVES: Mutex<BTreeMap<u64, usize>> = Mutex::new(BTreeMap::new());

/// The id of the newest pattern run that started jobs (`0`: none yet).
static LATEST_PATTERN_RUN: AtomicU64 = AtomicU64::new(0);

/// Counts one base solve of the pattern jobs of run `run`.
pub fn count_pattern_base_solve(run: u64) {
    *PATTERN_BASE_SOLVES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(run)
        .or_insert(0) += 1;
}

/// Remembers that run `run` started pattern jobs.
pub fn note_pattern_run(run: u64) {
    LATEST_PATTERN_RUN.store(run, Ordering::SeqCst);
}

/// The id of the newest Optimize run that started pattern jobs, or `None` before any did. A run
/// that starts no jobs (a stale run) leaves it alone.
#[must_use]
pub fn latest_pattern_run() -> Option<u64> {
    Some(LATEST_PATTERN_RUN.load(Ordering::SeqCst)).filter(|run| *run != 0)
}

/// The base solves the pattern jobs of run `run` have made. A run's rapid picks add one in
/// total, not one per pick.
#[must_use]
pub fn pattern_base_solves(run: u64) -> usize {
    PATTERN_BASE_SOLVES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&run)
        .copied()
        .unwrap_or(0)
}

/// The Deep Solve side of the window, read before and after an Optimize run lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandingProbe {
    /// The Deep Solve running flag.
    pub deep_solve_running: bool,
    /// The Deep Solve status line.
    pub deep_solve_status: String,
    /// The sentence the picture shows while a run holds the render (empty: no hold).
    pub render_hold_reason: String,
}

impl LandingProbe {
    fn of(ui: &crate::MainWindow) -> Self {
        use slint::ComponentHandle as _;
        Self {
            deep_solve_running: ui.global::<crate::EditorModel>().get_deep_solve_running(),
            deep_solve_status: ui
                .global::<crate::EditorModel>()
                .get_deep_solve_status()
                .to_string(),
            render_hold_reason: ui
                .global::<crate::ViewportModel>()
                .get_render_hold_reason()
                .to_string(),
        }
    }
}

/// `(before, after)` of every Optimize landing that ran, oldest first.
static LANDING_PROBES: Mutex<Vec<(LandingProbe, LandingProbe)>> = Mutex::new(Vec::new());

/// The probe of the Deep Solve side of `ui` (for the landing's before and after).
pub fn landing_probe(ui: &crate::MainWindow) -> LandingProbe {
    LandingProbe::of(ui)
}

/// Records one landing: the probe just before and just after it, on the UI thread.
pub fn note_optimize_landing(before: LandingProbe, after: LandingProbe) {
    LANDING_PROBES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((before, after));
}

/// Removes and returns the `(before, after)` probes of the Optimize landings so far.
#[must_use]
pub fn take_optimize_landings() -> Vec<(LandingProbe, LandingProbe)> {
    std::mem::take(
        &mut *LANDING_PROBES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// The facts from the completed search and the time handed to the estimator.
#[derive(Clone, Copy, Debug)]
pub struct OptimizeFinish {
    /// Whether the worker's scoring stamp records an active pattern term, or no stamp was made.
    pub pattern_term: Option<bool>,
    /// What the worker reported evaluating in the search.
    pub evaluations: usize,
    /// How many candidates survived the worker's full-scoring gate.
    pub candidates: usize,
    /// The elapsed seconds supplied to the production estimator.
    pub elapsed_secs: f32,
}

struct WatchedFinish {
    request: u64,
    result: Cell<Option<OptimizeFinish>>,
}

thread_local! {
    static WATCHED_FINISH: RefCell<Weak<WatchedFinish>> = const { RefCell::new(Weak::new()) };
}

/// Owns the finish observation for one held Optimize request on the UI thread.
#[must_use]
pub struct OptimizeFinishWatch(Rc<WatchedFinish>);

impl OptimizeFinishWatch {
    /// The worker's completed result, once its delivery has run.
    #[must_use]
    pub fn finished(&self) -> Option<OptimizeFinish> {
        self.0.result.get()
    }
}

impl Drop for OptimizeFinishWatch {
    fn drop(&mut self) {
        WATCHED_FINISH.with_borrow_mut(|slot| {
            if std::ptr::eq(slot.as_ptr(), Rc::as_ptr(&self.0)) {
                *slot = Weak::new();
            }
        });
    }
}

/// Watches for the completed search of `request`. Dropping the watch releases its observation.
pub fn watch_optimize_finish(request: u64) -> OptimizeFinishWatch {
    let watch = Rc::new(WatchedFinish {
        request,
        result: Cell::new(None),
    });
    WATCHED_FINISH.with_borrow_mut(|slot| *slot = Rc::downgrade(&watch));
    OptimizeFinishWatch(watch)
}

/// Copies the facts only when this job has a live observer.
pub fn note_optimize_finish(
    request: u64,
    result: &pleochroma_cut_core::OptimizeResult,
    elapsed_secs: f32,
) {
    WATCHED_FINISH.with_borrow(|slot| {
        if let Some(watch) = slot.upgrade().filter(|watch| watch.request == request) {
            let pattern_term = result.outcome.provenance.as_ref().map(|stamp| {
                // The worker appends the active pattern term as the final scoring field.
                stamp
                    .scoring
                    .rsplit_once('|')
                    .is_some_and(|(_, field)| field.starts_with("pattern:"))
            });
            watch.result.set(Some(OptimizeFinish {
                pattern_term,
                evaluations: result.outcome.evaluations,
                candidates: result.candidates.len(),
                elapsed_secs,
            }));
        }
    });
}

/// Whether the next Optimize worker panics (see [`panic_next_optimize`]).
static PANIC_NEXT_OPTIMIZE: OneShot<()> = OneShot::new();

/// Makes the worker of the next Optimize run panic.
///
/// The run must end with its panic message, stop the progress and release the running flag. The
/// guard disarms a fault that no run reached and reports it.
pub fn panic_next_optimize() -> ArmedFault {
    PANIC_NEXT_OPTIMIZE.arm((), "the panic of the next Optimize worker")
}

/// Consumes the fault armed by [`panic_next_optimize`].
pub fn take_optimize_panic() -> bool {
    PANIC_NEXT_OPTIMIZE.take_if(|()| true).is_some()
}
