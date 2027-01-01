//! Resolves a design's write-time solve from a matching cached solve, else a
//! background solve on this module's own [`SolveService`] worker -- never inline on
//! the UI thread. [`resolve_solve_at`] is the entry point of the write paths,
//! [`resolve_solved_then`] that of Edit as Text, and [`solve_proposal_then`] solves a design
//! that is not the open one.

use crate::{MainWindow, gui::thread_start::refusal_sentence};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use slint::ComponentHandle;
use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    fmt,
    sync::Arc,
};

use crate::gui::editor::solve_service::{SolveKind, SolveOutcome, SolveRequest, SolveService};

// --- A matching cached solve, else a background solve, never inline ----------

/// Why a write-time solve produced no masts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gui::editor) enum SolveFailure {
    /// The worker's result described a request that a later one displaced. Says nothing about
    /// the design's geometry, so a caller must not word it as "not a closed solid" nor stamp it
    /// into a file.
    Superseded,
    /// The design itself does not solve; carries the solver's message.
    Failed(String),
    /// The window that waited was closed first. Says nothing about the design, so a caller
    /// writes nothing and asks nothing.
    WindowClosed,
    /// The solve worker's thread could not be started; carries the sentence for the user, who
    /// has not been told yet. Says nothing about the design.
    NotStarted(String),
}

impl fmt::Display for SolveFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Superseded => f.write_str("the solve was displaced by a newer request"),
            Self::Failed(message) | Self::NotStarted(message) => f.write_str(message),
            Self::WindowClosed => f.write_str(WINDOW_CLOSED_MESSAGE),
        }
    }
}

/// Maps a delivered worker answer onto the typed outcome a caller acts on.
///
/// This module only ever submits [`SolveKind::Full`], so a `Verified` result is a
/// bookkeeping error reported as [`SolveFailure::Failed`].
pub(super) fn classify_solve_result(
    outcome: SolveOutcome,
) -> Result<Vec<SolvedTier>, SolveFailure> {
    match outcome {
        SolveOutcome::Displaced => Err(SolveFailure::Superseded),
        SolveOutcome::Solved(result) => result.map_err(|e| SolveFailure::Failed(e.to_string())),
        SolveOutcome::Verified(_) => Err(SolveFailure::Failed(
            "unexpected solve result kind".to_string(),
        )),
        SolveOutcome::Panicked(message) => Err(SolveFailure::Failed(format!(
            "the solver stopped unexpectedly: {message}"
        ))),
    }
}

/// The FIFO of submitted solve keys plus the single key currently on the worker.
///
/// [`SolveService`] keeps only the newest request, so two requests in flight would displace
/// each other. The lane therefore starts a key only after the previous one has finished.
#[derive(Debug, Default)]
pub(super) struct SolveLane {
    /// Keys waiting for the worker, oldest first.
    queued: VecDeque<u64>,
    /// The key the worker is computing, if any.
    running: Option<u64>,
}

impl SolveLane {
    /// Queues `key` behind everything already waiting.
    pub(super) fn enqueue(&mut self, key: u64) {
        self.queued.push_back(key);
    }

    /// The next key to hand to the worker: `None` while one is still running or
    /// nothing waits. Marks the returned key as running.
    pub(super) fn start_next(&mut self) -> Option<u64> {
        if self.running.is_some() {
            return None;
        }
        let key = self.queued.pop_front()?;
        self.running = Some(key);
        Some(key)
    }

    /// Records that the worker delivered `key`'s result. `false` (and no state
    /// change) when `key` was not the running one.
    pub(super) fn finish(&mut self, key: u64) -> bool {
        if self.running == Some(key) {
            self.running = None;
            true
        } else {
            false
        }
    }
}

/// Pure decision half of the cached-solve reuse the write paths use in
/// place of a fresh `Design::solve()` on the UI thread: `Some` iff `cached` was solved for a
/// design that `Design::solves_like` `design` (every solve input equal, tier identity and
/// angles included) and has one entry per `design.tiers` -- the same alignment contract
/// [`Design::to_asc_schedule_from_solved_with`]/[`Design::planes_from_solved`]
/// document on their own `solved` parameter. Split out from
/// [`cached_solve_matching`] purely so a test can drive it with a plain fixture,
/// with no `auto_solve` runtime involved.
///
/// A cache whose design is unknown (`solved_for` is `None`) proves nothing and never
/// matches; a tier count alone is not a proof (a depth edit at a
/// constant row count kept the old masts).
#[must_use]
pub(super) fn solve_matches_design(
    cached: Option<&[SolvedTier]>,
    solved_for: Option<&Design>,
    design: &Design,
) -> Option<Vec<SolvedTier>> {
    let cached = cached?;
    (cached.len() == design.tiers.len() && solved_for?.solves_like(design)).then(|| cached.to_vec())
}

/// Reads the shared last-completed background solve and returns it only when
/// [`solve_matches_design`] accepts it against `design`.
///
/// The shared cache (`auto_solve::solid_last_solved`) is the picture's: the last solve the
/// picture asked for, which can lag behind while Auto-Solve is off. The cache states the design
/// it was solved for, and [`solve_matches_design`] compares all solve inputs, so masts of an
/// earlier design are never returned. The write paths use [`resolve_solve_at`], which reads only
/// [`LOCAL_SOLVE_CACHE`].
fn cached_solve_matching(design: &Design) -> Option<Vec<SolvedTier>> {
    shared_cache_matching(
        &crate::gui::editor::auto_solve::solid_last_solved()?,
        design,
    )
}

/// [`cached_solve_matching`] for one given cache, so a test can hand it a cache directly.
pub(super) fn shared_cache_matching(
    cache: &crate::gui::editor::view::SolidLastSolved,
    design: &Design,
) -> Option<Vec<SolvedTier>> {
    let guard = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    solve_matches_design(
        guard.as_ref().map(|held| held.masts.as_slice()),
        guard.as_ref().and_then(|held| held.design.as_deref()),
        design,
    )
}

/// What [`LOCAL_SOLVE_CACHE`] holds: the generation, the design it was solved for, its masts.
type LocalSolve = (u64, Arc<Design>, Vec<SolvedTier>);

crate::gui::window_local::window_local! {
    /// The last solve a write path asked for itself. It is separate from the cache of the
    /// picture, which a Save must not fill: the picture would take the masts for its own.
    /// Without this cache every repeated Save would solve again. Written when such a solve
    /// completes, tagged with the generation it was submitted for, and read with an exact
    /// generation match and the same comparison of the design ([`local_cache_matching`]).
    static LOCAL_SOLVE_CACHE: Option<LocalSolve>, holds: |_| false;
}

/// [`LOCAL_SOLVE_CACHE`]'s read half: `Some` only when the cache holds a solve for exactly
/// `generation` and the design it was solved for solves like `design` (a generation reused
/// for a different design is then rejected).
fn local_cache_matching(design: &Design, generation: u64) -> Option<Vec<SolvedTier>> {
    LOCAL_SOLVE_CACHE.with(|cached| {
        let (cached_generation, solved_for, solved) = cached.as_ref()?;
        (*cached_generation == generation).then(|| {
            solve_matches_design(Some(solved.as_slice()), Some(solved_for.as_ref()), design)
        })?
    })
}

/// A stashed solve continuation -- named purely to keep [`PendingSolve`]'s own type
/// under clippy's `type_complexity` lint.
type SolveContinuation = Box<dyn FnOnce(&MainWindow, Result<Vec<SolvedTier>, SolveFailure>)>;

/// One submitted solve awaiting its result.
struct PendingSolve {
    /// The design to submit.
    design: Arc<Design>,
    /// Runs exactly once with the final outcome.
    on_done: SolveContinuation,
    /// Builds the request's kind when the lane hands it to the worker. A plain function, so the
    /// kind (and with it a test-only fault) travels with the request
    /// and no flag is kept anywhere.
    make_kind: fn() -> SolveKind,
}

/// The kind every write-time solve uses.
const fn full_solve_kind() -> SolveKind {
    SolveKind::Full
}

crate::gui::window_local::window_local! {
    /// This module's [`SolveService`] worker, created on first use ([`ensure_solve_service`])
    /// and kept for the life of the window.
    static SOLVE_SERVICE: Option<SolveService>, holds: |_| false;
    /// Submitted solves, keyed by the `generation` that `SolveRequest` and its result echo
    /// back. The key is opaque here: it is only a continuation key.
    static PENDING_SOLVES: HashMap<u64, PendingSolve>, holds: |list| !list.is_empty();
    /// Which pending keys wait for the worker and which one is on it.
    static SOLVE_LANE: SolveLane, holds: |_| false;
    /// The window [`SOLVE_SERVICE`] reports to (see [`ensure_solve_service`]).
    static SOLVE_OWNER: Option<slint::Weak<MainWindow>>, holds: |_| false;
}

thread_local! {
    static NEXT_SOLVE_KEY: Cell<u64> = const { Cell::new(0) };
}

/// Lets go of the solve worker, the waiting continuations (each may close over a save's
/// context, which holds the design library handle), the lane and the solve cache a previous
/// main window left behind. See `gui::window_release`.
pub(super) fn release_window_state() {
    let service = SOLVE_SERVICE.take();
    let pending = PENDING_SOLVES.take();
    drop(SOLVE_LANE.take());
    let owner = SOLVE_OWNER.take();
    drop(LOCAL_SOLVE_CACHE.take());
    drop(service);
    // Clear the solve state before calling continuations, which may touch window holders.
    let ui = owner.and_then(|owner| owner.upgrade());
    for (_, on_done, outcome) in closing_notices(pending) {
        if let Some(ui) = ui.as_ref() {
            #[cfg(feature = "ui-harness")]
            crate::harness_support::note_closing_notice();
            on_done(ui, outcome);
        }
    }
}

/// One waiting continuation with its key and the failure it is told when the window closes.
type ClosingNotice = (
    u64,
    SolveContinuation,
    Result<Vec<SolvedTier>, SolveFailure>,
);

/// The window-free half of [`release_window_state`]: every waiting
/// continuation paired with the failure it is told, oldest key first, so the order is the same
/// on every run.
fn closing_notices(pending: HashMap<u64, PendingSolve>) -> Vec<ClosingNotice> {
    let mut notices: Vec<_> = pending
        .into_iter()
        .map(|(key, waiting)| (key, waiting.on_done, Err(SolveFailure::WindowClosed)))
        .collect();
    notices.sort_by_key(|(key, _, _)| *key);
    notices
}

/// Submits a request that panics on the worker, then reports what the waiting caller was told
/// (the UI harness's "after a solver panic a subsequent save and export succeed"). The fault
/// travels in the request's own kind; the worker, the lane and the cache are the production
/// ones, so a later save or export shows whether they survived.
///
/// Returns `false` when the editor has no live design to solve.
#[cfg(feature = "ui-harness")]
pub(in crate::gui::editor) fn harness_submit_panicking_solve(
    ui: &MainWindow,
    done: impl FnOnce(String) + 'static,
) -> bool {
    let Some(design) = super::LIVE_EDITOR_STATE.with(|cell| {
        let state = cell.as_ref()?.try_borrow().ok()?;
        Some(Arc::new(state.design.clone()))
    }) else {
        return false;
    };
    submit_solve(
        ui,
        design,
        || SolveKind::PanicForTest,
        move |_ui, result| {
            done(match result {
                Ok(_) => "solved".to_string(),
                Err(failure) => failure.to_string(),
            });
        },
    );
    true
}

/// What a continuation still waiting for a solve is told when its window is released.
pub(super) const WINDOW_CLOSED_MESSAGE: &str = "The window was closed before the solve finished.";

/// Hands the worker the next queued request, if it is idle. A request whose worker cannot be
/// started is ended, and the next one is tried.
fn dispatch_next_solve(ui: &MainWindow) {
    loop {
        let Some(key) = SOLVE_LANE.with_mut(SolveLane::start_next) else {
            return;
        };
        let request = PENDING_SOLVES.with(|pending| {
            pending
                .get(&key)
                .map(|entry| (Arc::clone(&entry.design), entry.make_kind))
        });
        if let Some((design, make_kind)) = request {
            // The borrow of the service ends before the refusal is told.
            let refused = SOLVE_SERVICE.with(|service| {
                service.as_ref().and_then(|service| {
                    service
                        .submit(SolveRequest {
                            design,
                            generation: key,
                            kind: make_kind(),
                        })
                        .err()
                })
            });
            let Some(error) = refused else {
                return;
            };
            SOLVE_LANE.with_mut(|lane| lane.finish(key));
            refuse_solve(ui, key, &error);
            continue;
        }
        // The continuation is gone (already delivered): free the worker's slot and
        // look at the next key.
        SOLVE_LANE.with_mut(|lane| lane.finish(key));
    }
}

/// Keeps the lazy solve service for the current window.
///
/// The worker reports back through a weak handle to the window it was created for. When that
/// window is gone (a second main window in the same thread, as the UI harness builds one per
/// scenario) the worker, the waiting continuations and the lane belong to a dead window and would
/// swallow every later result, so they are dropped and the worker is created again.
fn ensure_solve_service(ui: &MainWindow) {
    let owner_alive = SOLVE_OWNER.with(|owner| {
        owner.as_ref()
            .is_some_and(|weak| weak.upgrade().is_some())
    });
    if !owner_alive {
        SOLVE_SERVICE.set(None);
        drop(PENDING_SOLVES.take());
        SOLVE_LANE.set(SolveLane::default());
        SOLVE_OWNER.set(Some(ui.as_weak()));
    }
    SOLVE_SERVICE.with_mut(|service| {
        service.get_or_insert_with(|| {
            SolveService::new(
                ui.as_weak(),
                // These paths show no progress.
                |_ui, _progress| {},
                |ui, result| {
                    #[cfg(feature = "ui-harness")]
                    crate::harness_support::note_write_solve_answer();
                    let key = result.generation;
                    SOLVE_LANE.with_mut(|lane| lane.finish(key));
                    let Some(pending) = PENDING_SOLVES.with_mut(|pending| pending.remove(&key))
                    else {
                        // Already delivered, or this module never submitted it.
                        dispatch_next_solve(ui);
                        return;
                    };
                    let outcome = classify_solve_result(result.outcome);
                    // The worker is idle again: start the next queued request before the
                    // continuation runs, which may itself submit more.
                    dispatch_next_solve(ui);
                    (pending.on_done)(ui, outcome);
                },
            )
        });
    });
}

/// Ends the waiting request `key` because no solve worker could be started. Never inline, and
/// the caller words the message.
fn refuse_solve(ui: &MainWindow, key: u64, error: &std::io::Error) {
    let sentence = refusal_sentence("The design could not be solved", error);
    let _ = ui.as_weak().upgrade_in_event_loop(move |ui| {
        let Some(waiting) = PENDING_SOLVES.with_mut(|pending| pending.remove(&key)) else {
            return;
        };
        (waiting.on_done)(&ui, Err(SolveFailure::NotStarted(sentence)));
    });
}

/// Submits a full solve of `design` to this module's own [`SOLVE_SERVICE`] behind any
/// request already waiting, delivering the result to `on_done` once it lands (never
/// inline on the UI thread's own call stack). Used only when a cache has nothing
/// usable.
fn submit_full_solve(
    ui: &MainWindow,
    design: Arc<Design>,
    on_done: impl FnOnce(&MainWindow, Result<Vec<SolvedTier>, SolveFailure>) + 'static,
) {
    submit_solve(ui, design, full_solve_kind, on_done);
}

/// [`submit_full_solve`] with the request's kind chosen by the caller.
fn submit_solve(
    ui: &MainWindow,
    design: Arc<Design>,
    make_kind: fn() -> SolveKind,
    on_done: impl FnOnce(&MainWindow, Result<Vec<SolvedTier>, SolveFailure>) + 'static,
) {
    ensure_solve_service(ui);
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_solve_entry(crate::harness_support::SolveEntry::WriteTime);
    let key = NEXT_SOLVE_KEY.with(|c| {
        let key = c.get();
        c.set(key + 1);
        key
    });
    PENDING_SOLVES.with_mut(|pending| {
        pending.insert(
            key,
            PendingSolve {
                design,
                on_done: Box::new(on_done),
                make_kind,
            },
        );
    });
    SOLVE_LANE.with_mut(|lane| lane.enqueue(key));
    dispatch_next_solve(ui);
}

/// Solves an uncommitted proposal without using or publishing live design caches.
pub(in crate::gui::editor) fn solve_proposal_then(
    ui: &MainWindow,
    design: Arc<Design>,
    then: impl FnOnce(&MainWindow, Arc<Design>, Result<Vec<SolvedTier>, SolveFailure>) + 'static,
) {
    submit_full_solve(ui, Arc::clone(&design), move |ui, result| {
        then(ui, design, result);
    });
}

/// Resolves a design's solve from the shared cache when it matches, else from a background
/// solve. `then` runs exactly once, on the UI thread, with `design` handed back alongside the
/// result. It never runs inline with a background solve.
///
/// Used by Edit as Text (`gui::editor::raw_text`).
pub(in crate::gui::editor) fn resolve_solved_then(
    ui: &MainWindow,
    design: Arc<Design>,
    then: impl FnOnce(&MainWindow, Arc<Design>, Result<Vec<SolvedTier>, String>) + 'static,
) {
    if let Some(solved) = cached_solve_matching(&design) {
        then(ui, design, Ok(solved));
        return;
    }
    let for_submit = Arc::clone(&design);
    submit_full_solve(ui, for_submit, move |ui, result| {
        then(ui, design, result.map_err(|failure| failure.to_string()));
    });
}

/// [`resolve_solved_then`]'s generation-tracked, typed sibling -- for the write paths
/// (`save`), which can cheaply name the design's live `EditorState::generation` at the
/// same moment they clone `design` out of it. Identical shape and guarantee (`then`
/// runs exactly once, cache or background solve, never inline), except the cache it
/// may answer from is [`LOCAL_SOLVE_CACHE`] -- tagged with `generation` -- never the
/// shared one [`cached_solve_matching`] reads, and the error is a [`SolveFailure`]:
/// a caller can tell a design that does not solve from a solve that was displaced.
pub(in crate::gui::editor) fn resolve_solve_at(
    ui: &MainWindow,
    design: Arc<Design>,
    generation: u64,
    then: impl FnOnce(&MainWindow, Arc<Design>, Result<Vec<SolvedTier>, SolveFailure>) + 'static,
) {
    if let Some(solved) = local_cache_matching(&design, generation) {
        then(ui, design, Ok(solved));
        return;
    }
    let for_submit = Arc::clone(&design);
    submit_full_solve(ui, for_submit, move |ui, result| {
        if let Ok(solved) = &result {
            LOCAL_SOLVE_CACHE.set(Some((generation, Arc::clone(&design), solved.clone())));
        }
        then(ui, design, result);
    });
}

#[cfg(test)]
mod tests;
