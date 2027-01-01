//! Off-UI-thread solving.
//!
//! [`SolveService`] runs solves on one worker thread, a [`LatestWorker`]: the last request
//! wins. It serves Deep Solve (`deep_solve::spawn_deep_solve`), the save and export solves
//! (`native_io::solve`) and the candidate-preview solves. `auto_solve::dispatch_background_solve`
//! (see [`SolveKind::Full`]) and the Optimize search (`optimize_solve::spawn_optimize_run`) keep
//! workers of their own. The UI thread never solves and never blocks.
//!
//! # Answers
//!
//! Every accepted request is answered exactly once while the window lives, with one of four
//! ends: its result, cancelled, displaced ([`SolveOutcome::Displaced`], a later request took
//! its place) or panicked. A request that [`SolveService::submit`] refuses (no thread) gets no
//! answer: the error is the answer. [`SolveResult::generation`] is the caller's own number,
//! echoed back; the service does not know what is current.
//!
//! # Cancellation
//!
//! [`SolveHandle::cancel`] sets the flag that `SolveControl::with_cancel` observes at every
//! cancel point `pleochroma` exposes (per sweep and per pipeline run). A request that still
//! waits is answered as cancelled at once. Dropping the service cancels its newest request, so
//! a long solve stops; the answer still comes.
//!
//! # Progress
//!
//! The window hears of the newest state at most every 100 ms, and always of the last one before
//! a pause.

use super::auto_solve::solve_cancellably;
use crate::gui::latest_worker::{LatestWorker, Turn};
use pleochroma::geometry::{
    meet_solver::{
        SolveControl, SolveError, SolveProgress, SolvedTier, VerifiedSolveReport,
        solve_meet_points_verified_with,
    },
    stone_metrics::ExternalProportions,
};
use pleochroma_cut_core::{Design, DesignSolveError};
use progress::ProgressFeed;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    io,
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

mod progress;

/// What to solve, and how -- one worker request. See the module doc comment.
pub enum SolveKind {
    /// A full [`Design::solve_with`].
    ///
    /// Submitted by `native_io`'s save and export paths when no cached solve matches the
    /// current design (`native_io::solve::submit_full_solve`), and by this module's
    /// `cancel_during_a_large_real_solve_is_observed_after_the_solve_was_entered` test.
    ///
    /// `auto_solve::dispatch_background_solve` keeps its own worker instead. That worker also
    /// formats UI models (tier items, warnings, yield text), and `on_result` runs on the UI
    /// thread, so that formatting cannot move here.
    Full,
    /// `pleochroma::geometry::meet_solver::solve_meet_points_verified_with`'s externally
    /// verified repair search ("Deep Solve"). It passes no adjustable anchors, as `deep_solve`
    /// does.
    Verified {
        /// The printed proportions the repair search scores candidate mast
        /// configurations against.
        targets: ExternalProportions,
        /// Whether the worker should also compute this design's own plain solve (the
        /// "baseline" that the per-tier mast-delta table compares against) on this thread,
        /// before the verified search. `false` when the caller already holds a valid cached
        /// plain solve. It cannot be a separate request, because the last request wins.
        compute_baseline: bool,
    },
    /// A candidate design solved for display in the viewport in place of the real
    /// one (Retarget's live overlay, Optimize's Preview toggle): the cancellable
    /// counterpart of [`Design::solve`], so it keeps that method's over-plane-cap
    /// fallback instead of surfacing it as an error the way [`Self::Full`] does.
    /// The request's own `generation` is the ghost's sequence number.
    ///
    /// Submit it on a service of its own: the last request wins, so sharing one
    /// with a save or export would displace that request's solve.
    GhostPreview,
    /// A request whose worker panics, for the UI harness and the unit tests only (a
    /// subsequent save and export must still succeed). The fault travels
    /// in the request itself; there is no flag, and normal builds do not have this variant.
    #[cfg(any(test, feature = "ui-harness"))]
    PanicForTest,
}

/// [`SolveOutcome::Verified`]'s `Ok` payload: the verified repair search's own
/// result, plus the baseline plain solve computed alongside it when
/// [`SolveKind::Verified::compute_baseline`] asked for one.
pub struct VerifiedSolve {
    /// The verified repair search's own solved masts.
    pub solved: Vec<SolvedTier>,
    /// The aggregate verdict to display.
    pub report: Box<VerifiedSolveReport>,
    /// This design's own plain solve, computed on the SAME worker thread as
    /// `solved` above -- `None` when `compute_baseline` was `false` (the caller
    /// already had one), or when the plain solve itself failed (a design that
    /// does not even plain-solve). Either way, the caller omits its per-tier
    /// delta table rather than blocking on this.
    pub baseline: Option<Vec<SolvedTier>>,
}

/// One request for [`SolveService::submit`]. `design` is an `Arc` (not a plain
/// clone) so a caller that already snapshotted one for another purpose (a
/// solid-preview replan, say) can hand the SAME allocation to both without a
/// second `Design::clone`.
pub struct SolveRequest {
    pub design: Arc<Design>,
    /// The caller's own domain generation counter at submit time -- opaque to this
    /// module, carried through unchanged onto [`SolveResult::generation`] for the
    /// caller's own staleness check.
    pub generation: u64,
    pub kind: SolveKind,
}

/// How a request ended.
pub enum SolveOutcome {
    /// [`SolveKind::Full`]/[`SolveKind::GhostPreview`]'s result.
    /// Read by `native_io`'s save/export continuations (`native_io::resolve_solve_at`), by
    /// Edit as Text (`native_io::resolve_solved_then`) and by the ghost preview's landing
    /// handler.
    Solved(Result<Vec<SolvedTier>, DesignSolveError>),
    /// [`SolveKind::Verified`]'s result.
    Verified(Result<VerifiedSolve, DesignSolveError>),
    /// The worker panicked while solving this request. The worker
    /// survives, and every waiting caller is told with the panic's text instead of waiting
    /// forever.
    Panicked(String),
    /// A later request took its place. It says nothing about the design.
    Displaced,
}

/// The answer to one accepted request of a [`SolveService`].
pub struct SolveResult {
    /// Echoed from the [`SolveRequest`] this answers -- see
    /// [`SolveRequest::generation`]'s own doc comment.
    pub generation: u64,
    pub elapsed: Duration,
    pub outcome: SolveOutcome,
}

/// A delivered, throttled progress tick -- generation-tagged the same way
/// [`SolveResult`] is, for a caller driving a per-generation progress banner.
#[derive(Debug, Clone, Copy)]
pub struct SolveProgressReport {
    pub generation: u64,
    pub progress: SolveProgress,
}

/// One request on its way through the worker.
struct Queued {
    request: SolveRequest,
    seq: u64,
    cancelled: Arc<AtomicBool>,
}

/// Runs a closure on the window thread: the event loop, or a list in a test.
pub(super) type PostLater = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

/// The progress of the request the worker runs, so that a panic can close it.
type RunningFeed = Arc<Mutex<Option<Arc<ProgressFeed>>>>;

/// What is done with an answer on the window thread, and the way there.
#[derive(Clone)]
struct Answers {
    post: PostLater,
    result: Arc<dyn Fn(SolveResult) + Send + Sync>,
    progress: Arc<dyn Fn(SolveProgressReport) + Send + Sync>,
    /// Test seam: runs on the worker before each solve.
    #[cfg(test)]
    before_solve: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Answers {
    /// Posts `result` to the window.
    fn send(&self, result: SolveResult) {
        let show = Arc::clone(&self.result);
        (self.post)(Box::new(move || show(result)));
    }
}

/// Returned by [`SolveService::submit`]. Cancelling stops EXACTLY this request --
/// see the module doc comment, "Cancellation".
#[derive(Clone)]
pub struct SolveHandle {
    pub generation: u64,
    seq: u64,
    cancelled: Arc<AtomicBool>,
    worker: Weak<LatestWorker<Queued>>,
    newest: Arc<AtomicU64>,
    answers: Answers,
}

impl SolveHandle {
    /// Requests cancellation -- see the module doc comment.
    ///
    /// An older request only gets its flag raised: its solve was stopped when the newer one
    /// came, and it ends as cancelled instead of displaced.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if self.newest.load(Ordering::SeqCst) != self.seq {
            return;
        }
        let Some(worker) = self.worker.upgrade() else {
            return;
        };
        if let Some(waiting) = worker.cancel() {
            debug_assert_eq!(waiting.seq, self.seq, "only the newest request can wait");
            self.answers.send(SolveResult {
                generation: waiting.request.generation,
                elapsed: Duration::ZERO,
                outcome: cancelled_outcome(&waiting.request.kind),
            });
        }
    }
}

/// The solver's `Cancelled` error, as the outcome of a request of `kind`.
const fn cancelled_outcome(kind: &SolveKind) -> SolveOutcome {
    if matches!(kind, SolveKind::Verified { .. }) {
        SolveOutcome::Verified(Err(DesignSolveError::Solve(SolveError::Cancelled)))
    } else {
        SolveOutcome::Solved(Err(DesignSolveError::Solve(SolveError::Cancelled)))
    }
}

/// How a request that ran ends: cancelled first, then displaced, then what was solved.
fn end_of(
    kind: &SolveKind,
    cancelled: bool,
    superseded: bool,
    outcome: SolveOutcome,
) -> SolveOutcome {
    if cancelled {
        cancelled_outcome(kind)
    } else if superseded {
        SolveOutcome::Displaced
    } else {
        outcome
    }
}

/// Runs one request to completion or cancellation, calling `on_progress` for each
/// [`SolveProgress`] (not throttled here; the [`ProgressFeed`] limits the deliveries). It
/// has no `Weak` or event-loop dependency, so a test can run it on a plain thread.
fn run_solve(
    request: &SolveRequest,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(SolveProgress),
) -> SolveOutcome {
    let control = SolveControl::with_cancel(cancel).reporting(on_progress);
    match &request.kind {
        SolveKind::Full => SolveOutcome::Solved(request.design.solve_with(&control)),
        SolveKind::GhostPreview => SolveOutcome::Solved(solve_cancellably(&request.design, cancel)),
        #[cfg(any(test, feature = "ui-harness"))]
        SolveKind::PanicForTest => panic!("injected solver panic"),
        SolveKind::Verified {
            targets,
            compute_baseline,
        } => {
            // The baseline runs first, on this thread, so the UI thread never solves it.
            // It shares `cancel` with the verified search below. A cancel during the
            // baseline stops it quickly, and the search then returns `SolveError::Cancelled`
            // at once.
            let baseline = (*compute_baseline)
                .then(|| solve_cancellably(&request.design, cancel).ok())
                .flatten();
            let gear_teeth_abs = request.design.meta.gear_teeth_abs();
            // Target tiers hold a placeholder mast until resolved, so the search must run on
            // the resolved inputs, the way `Design::solve_with` does.
            let tiers = match request.design.resolved_meet_tier_inputs_with(&control) {
                Ok(tiers) => tiers,
                Err(error) => return SolveOutcome::Verified(Err(DesignSolveError::from(error))),
            };
            SolveOutcome::Verified(
                solve_meet_points_verified_with(gear_teeth_abs, &tiers, targets, &[], &control)
                    .map(|(solved, report)| VerifiedSolve {
                        solved,
                        report: Box::new(report),
                        baseline,
                    })
                    .map_err(DesignSolveError::from),
            )
        }
    }
}

/// The worker behind the solves of one caller -- see the module doc comment.
pub struct SolveService {
    worker: Arc<LatestWorker<Queued>>,
    /// The sequence number of the newest accepted request.
    newest: Arc<AtomicU64>,
    /// The handle of the newest accepted request, for `Drop`.
    last: RefCell<Option<SolveHandle>>,
    answers: Answers,
}

impl SolveService {
    /// `on_progress`/`on_result` are invoked on the UI/event-loop thread -- both silently do
    /// nothing once `ui_weak` no longer upgrades (window closed while a solve was in flight).
    /// No thread starts here; the first [`Self::submit`] starts it.
    #[must_use]
    pub fn new<T, P, D>(ui_weak: slint::Weak<T>, on_progress: P, on_result: D) -> Self
    where
        T: ComponentHandle + 'static,
        P: Fn(&T, SolveProgressReport) + Send + Sync + 'static,
        D: Fn(&T, SolveResult) + Send + Sync + 'static,
    {
        let progress_window = ui_weak.clone();
        Self::with_answers(Answers {
            post: Arc::new(|run: Box<dyn FnOnce() + Send>| {
                // Refused only when the event loop has ended: nothing is left to tell.
                let _ = slint::invoke_from_event_loop(run);
            }),
            result: Arc::new(move |result: SolveResult| {
                if let Some(ui) = ui_weak.upgrade() {
                    on_result(&ui, result);
                }
            }),
            progress: Arc::new(move |report: SolveProgressReport| {
                if let Some(ui) = progress_window.upgrade() {
                    on_progress(&ui, report);
                }
            }),
            #[cfg(test)]
            before_solve: None,
        })
    }

    fn with_answers(answers: Answers) -> Self {
        let running = RunningFeed::default();
        let handle = {
            let answers = answers.clone();
            let running = Arc::clone(&running);
            move |queued: Queued, turn: &Turn| run_queued(&answers, &running, &queued, turn)
        };
        let failed = {
            let answers = answers.clone();
            move |generation: u64, text: &str| report_panic(&answers, &running, generation, text)
        };
        Self {
            worker: Arc::new(LatestWorker::new(
                "editor-solve",
                |queued: &Queued| queued.request.generation,
                handle,
                failed,
            )),
            newest: Arc::new(AtomicU64::new(0)),
            last: RefCell::new(None),
            answers,
        }
    }

    /// Queues `request` and returns a handle that cancels EXACTLY this request. A request
    /// that was still waiting is answered as displaced, after this call has returned.
    ///
    /// # Errors
    ///
    /// The system refused the worker thread. Nothing changed, and the next call tries again.
    pub fn submit(&self, request: SolveRequest) -> io::Result<SolveHandle> {
        let generation = request.generation;
        let seq = self.newest.load(Ordering::SeqCst) + 1;
        let cancelled = Arc::new(AtomicBool::new(false));
        let replaced = self
            .worker
            .submit(Queued {
                request,
                seq,
                cancelled: Arc::clone(&cancelled),
            })
            .map_err(|refused| refused.error)?;
        self.newest.store(seq, Ordering::SeqCst);
        if let Some(old) = replaced {
            self.answers.send(SolveResult {
                generation: old.request.generation,
                elapsed: Duration::ZERO,
                outcome: SolveOutcome::Displaced,
            });
        }
        let handle = SolveHandle {
            generation,
            seq,
            cancelled,
            worker: Arc::downgrade(&self.worker),
            newest: Arc::clone(&self.newest),
            answers: self.answers.clone(),
        };
        *self.last.borrow_mut() = Some(handle.clone());
        Ok(handle)
    }
}

impl Drop for SolveService {
    /// Cancels the newest request, running or waiting; its answer still comes. The thread is
    /// not joined: `Drop` runs on the UI thread.
    fn drop(&mut self) {
        if let Some(handle) = self.last.get_mut().take() {
            handle.cancel();
        }
    }
}

/// Runs one request on the worker and posts its answer.
fn run_queued(answers: &Answers, running: &RunningFeed, queued: &Queued, turn: &Turn) {
    let request = &queued.request;
    let generation = request.generation;
    let start = Instant::now();
    let feed = Arc::new(ProgressFeed::new(generation, Arc::clone(&answers.progress)));
    *running.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&feed));

    let forward = |progress: SolveProgress| {
        if !turn.superseded() {
            feed.report(progress, &answers.post);
        }
    };
    // Harness seam: a Deep Solve waits here while its gate is blocked, and reports one tick
    // when it goes on, as a worker that was slow to start would.
    #[cfg(feature = "ui-harness")]
    if matches!(request.kind, SolveKind::Verified { .. })
        && crate::harness_support::DEEP_SOLVE_WORKERS.wait()
    {
        forward(SolveProgress {
            phase: pleochroma::geometry::meet_solver::SolvePhase::Refine,
            sweep: 0,
            max_sweeps: 1,
            blocks_done: 0,
            blocks_total: 1,
        });
    }

    // Harness seam: a full solve (a save, an export, a comparison) waits here while its
    // gate is blocked.
    #[cfg(feature = "ui-harness")]
    if matches!(request.kind, SolveKind::Full) {
        crate::harness_support::WRITE_SOLVE_WORKERS.wait();
    }

    #[cfg(test)]
    if let Some(gate) = &answers.before_solve {
        gate();
    }

    let outcome = run_solve(request, turn.flag(), &forward);
    let superseded = turn.superseded();
    let cancelled = queued.cancelled.load(Ordering::SeqCst);
    let result = SolveResult {
        generation,
        elapsed: start.elapsed(),
        outcome: end_of(&request.kind, cancelled, superseded, outcome),
    };
    let show = Arc::clone(&answers.result);
    (answers.post)(Box::new(move || {
        feed.end();
        show(result);
    }));
}

/// Answers the request whose solve panicked; no progress of it follows the answer.
fn report_panic(answers: &Answers, running: &RunningFeed, generation: u64, text: &str) {
    let feed = running
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    let result = SolveResult {
        generation,
        elapsed: Duration::ZERO,
        outcome: SolveOutcome::Panicked(text.to_owned()),
    };
    let show = Arc::clone(&answers.result);
    (answers.post)(Box::new(move || {
        if let Some(feed) = feed {
            feed.end();
        }
        show(result);
    }));
}

#[cfg(test)]
mod tests;
