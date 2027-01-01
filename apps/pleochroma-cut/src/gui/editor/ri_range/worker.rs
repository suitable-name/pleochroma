//! The RI range worker: the traced range of the open design, off the UI thread.
//!
//! The verdict's worker (`gui::editor::verdict`) hands every solve and material change of the
//! editor to [`note_solved`] and [`design_changed`]. The geometric hint shows at once
//! ([`super::present`]); the trace starts once changes pause for [`REQUEST_DEBOUNCE`], runs on a
//! thread of its own and lands back on the UI thread. A newer change cancels the run in flight.
//!
//! The cache is keyed by `pleochroma_editor::ri_range::cache_key`: the stone, the design's own
//! index in ten-thousandths and the version of the limits. A design that is a library entry also
//! has its range stored (`put_ri_range`), for "Designs that work here".
//!
//! # State
//!
//! The window's [`STATE`] lives on the UI thread. Workers hand results back through the event
//! loop, and a result whose serial is not current is dropped.

use crate::gui::messages::MessageKind;
use super::present;
use crate::{
    MainWindow, RiChartModel, RiRangeModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{self, Lost},
        editor::{
            native_io::{CatalogueSource, saved_catalogue_source},
            state::EditorState,
        },
    },
    settings::SettingsPersister,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    EditorSession, HistoryDesignId, ResultBasis,
    ri_range::{self, RiRange},
    solved_stone::SolvedStone,
};
use pleochroma_vault::{db::sqlite::Database, model::ri_range::StoredRiRange};
use slint::{ComponentHandle, Timer, TimerMode, Weak};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How long a change waits for a newer one before the trace starts: a drag replans many times a
/// second, and a trace costs about 350 pose evaluations.
const REQUEST_DEBOUNCE: Duration = Duration::from_millis(400);

/// How many traced ranges the cache keeps.
const CACHE_CAPACITY: usize = 12;

/// Why a waiter got no range: every waiter is told one way or the other, so no chart stays
/// on "computing" and no export waits for a result that will not come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum WaitEnd {
    /// Another design, or a newer solve, took the place of the one that was asked for: the range
    /// it waited for describes nothing now.
    Superseded,
    /// The trace gave no range (no solve, a short mast list, a panic or a thread that did not start).
    Failed,
    /// The open design has no solved facets to trace: its solve failed, or it has no tiers.
    Unsolved,
}

/// What a waiter is told: the range of the design it waited for, or why there is none.
pub(in crate::gui) enum Settled {
    /// The traced range of the design.
    Ready(Arc<RiRange>),
    /// No range will come.
    Ended(WaitEnd),
}

/// What a waiter gets once its design's range exists, or can no longer exist.
type Waiter = Box<dyn FnOnce(&MainWindow, Settled)>;

/// A waiter with the design it asked about.
type Waiting = (DesignKey, Waiter);

/// The design a waiter asks about: its identity in the history. An export or chart takes it from
/// the editor when it starts, so it never reads the range of a previous solve of an edited design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui) struct DesignKey {
    /// The identity of the design.
    pub(in crate::gui) design: HistoryDesignId,
    /// Only for order: which of two designs of one document is the later one.
    pub(in crate::gui) generation: u64,
}

impl DesignKey {
    /// The design `editor` holds now.
    pub(in crate::gui) fn of(editor: &EditorState) -> Self {
        Self {
            design: editor.current_design_id(),
            generation: editor.current_generation(),
        }
    }
}

/// The design the worker holds, and every later one that an edit made which left the range alone.
struct Held {
    /// The solved design a trace is about.
    snapshot: Arc<Snapshot>,
    /// The designs the snapshot describes.
    basis: ResultBasis,
    /// The generation of the newest design of `basis`, for order only.
    generation: u64,
}

/// How a waiter's design relates to the design the worker holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// The design the worker traces: the waiter gets its range.
    Current,
    /// An edit of the same document the solve has not reached yet: the waiter waits for it.
    Pending,
    /// Another document, an older design, or no design: no range will come.
    Gone,
}

/// `key` against the design the worker holds (`held`, `None` without one).
fn standing(key: &DesignKey, held: Option<&Held>) -> Standing {
    match held {
        Some(held) if held.basis.describes(&key.design) => Standing::Current,
        Some(held)
            if held.basis.same_document(&key.design) && key.generation > held.generation =>
        {
            Standing::Pending
        }
        _ => Standing::Gone,
    }
}

/// What an admitted waiter waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum WaitFor {
    /// The range of the design is being traced or is about to be.
    Trace,
    /// The design is not solved yet.
    Solve,
}

/// What a new waiter finds.
pub(in crate::gui) enum Admission {
    /// The range of its design exists.
    Ready(Arc<RiRange>),
    /// It will be traced, or its edit will be solved: wait.
    Wait(WaitFor),
    /// No range will come.
    Ended,
}

/// The admission of a waiter for `key` against `state`: the stored range only for the design it
/// was traced for, never the previous solve's range of an edited design. A waiter of the design
/// whose trace already failed ends at once: no trace will come for it.
fn admit(state: &State, key: &DesignKey) -> Admission {
    match standing(key, state.held.as_ref()) {
        Standing::Gone => Admission::Ended,
        Standing::Pending => Admission::Wait(WaitFor::Solve),
        Standing::Current => match state.latest.clone() {
            Some(range) => Admission::Ready(range),
            None if state.failed_serial == Some(state.serial) => Admission::Ended,
            None => Admission::Wait(WaitFor::Trace),
        },
    }
}

/// `admission` as a caller reads it while a solve is on its way to this worker (`landing`): the
/// design is solved then, and its trace is due.
fn while_landing(admission: Admission, landing: bool) -> Admission {
    match admission {
        Admission::Wait(WaitFor::Solve) if landing => Admission::Wait(WaitFor::Trace),
        other => other,
    }
}

/// Why a waiter gets no range when no trace of its design failed: the worker holds no solved
/// design (`WaitEnd::Unsolved`), or it holds another one (`WaitEnd::Superseded`).
const fn end_without_range(held: Option<&Held>) -> WaitEnd {
    match held {
        None => WaitEnd::Unsolved,
        Some(_) => WaitEnd::Superseded,
    }
}

/// Why an [`Admission::Ended`] waiter ends: the trace of its design failed (`WaitEnd::Failed`),
/// or else what [`end_without_range`] says.
fn wait_end(state: &State, key: &DesignKey) -> WaitEnd {
    if standing(key, state.held.as_ref()) == Standing::Current
        && state.failed_serial == Some(state.serial)
    {
        WaitEnd::Failed
    } else {
        end_without_range(state.held.as_ref())
    }
}

/// The design as the last solve left it, copied so the worker can own it.
pub(super) struct Snapshot {
    /// The design.
    pub(super) design: Design,
    /// The masts of its solve.
    pub(super) solved: Vec<SolvedTier>,
    /// The design's effective refractive index.
    pub(super) n0: f64,
    /// The library row the design equals, at the revision it was loaded or saved
    /// ([`saved_catalogue_source`]); `None` for a design without a row or with unsaved edits.
    /// The range is stored only against this revision.
    pub(super) saved: Option<CatalogueSource>,
}

/// What the UI thread remembers of the range.
#[derive(Default)]
struct State {
    /// The design the next trace is about; `None` without a solved design.
    held: Option<Held>,
    /// Bumped by every change. A result with another serial is dropped.
    serial: u64,
    /// The range of the design as it stands, once it is traced.
    latest: Option<Arc<RiRange>>,
    /// The serial of a trace that gave no range for the design as it stands, until a change
    /// starts the next trace: a waiter admitted after the failure ends at once instead of
    /// waiting for a result that will not come.
    failed_serial: Option<u64>,
    /// Stops the run in flight.
    cancel: Option<Arc<AtomicBool>>,
    /// Callers waiting for the range of the current design.
    waiting: Vec<Waiting>,
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl State {
    /// The edit that moved `before` to the design `session` holds now left the range alone.
    fn carry_over(&mut self, before: &HistoryDesignId, session: &EditorSession) {
        if let Some(held) = self.held.as_mut()
            && held.basis.carry_over(before, session)
        {
            held.generation = session.current_generation();
        }
        for (key, _) in &mut self.waiting {
            if key.design == *before {
                *key = DesignKey {
                    design: session.current_design_id(),
                    generation: session.current_generation(),
                };
            }
        }
    }
}

/// [`State::carry_over`] for the worker of this window.
pub(in crate::gui::editor) fn carry_over(before: &HistoryDesignId, session: &EditorSession) {
    STATE.with_mut(|state| state.carry_over(before, session));
}

/// Splits `waiting` into the waiters whose design is still held or to come (they stay) and the
/// others (they are ended). With no design (`held` is `None`) every waiter ends.
fn partition_waiters<W>(
    waiting: Vec<(DesignKey, W)>,
    held: Option<&Held>,
) -> (Vec<(DesignKey, W)>, Vec<W>) {
    let (keep, ended) = waiting
        .into_iter()
        .partition::<Vec<_>, _>(|(waited, _)| standing(waited, held) != Standing::Gone);
    (keep, ended.into_iter().map(|(_, waiter)| waiter).collect())
}

/// Applies a finished trace of request `serial` to `state`.
///
/// `None` when `serial` is no longer current (a newer change owns the waiters). Otherwise the
/// waiters of the traced design leave the state with the range they are told: the result, or
/// `None` for a trace that gave nothing, so every waiter ends one way or the other. A waiter of a
/// later edit stays for its own solve.
fn take_settled(
    state: &mut State,
    serial: u64,
    range: Option<&Arc<RiRange>>,
) -> Option<Vec<Waiting>> {
    if state.serial != serial {
        return None;
    }
    state.cancel = None;
    match range {
        Some(range) => {
            state.latest = Some(Arc::clone(range));
            state.failed_serial = None;
        }
        None => state.failed_serial = Some(serial),
    }
    let held = state.held.as_ref();
    let (served, rest) = std::mem::take(&mut state.waiting)
        .into_iter()
        .partition::<Vec<_>, _>(|(waited, _)| standing(waited, held) == Standing::Current);
    state.waiting = rest;
    Some(served)
}

crate::gui::window_local::window_local! {
    static STATE: State, holds: |state| !state.waiting.is_empty();
    /// Holds the trace back until changes stop arriving for [`REQUEST_DEBOUNCE`].
    static DEBOUNCE: Timer, holds: |_| false;
    /// The library, to store the range of a design that is an entry.
    static DB: Option<Arc<Mutex<Database>>>, holds: Option::is_some;
}

/// Traced ranges, newest last; one entry per key.
static CACHE: Mutex<Vec<(u64, Arc<RiRange>)>> = Mutex::new(Vec::new());

/// Registers the chip's click and keeps the library for storing ranges.
pub(in crate::gui) fn setup(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    _render_ctx: &Arc<Mutex<RenderContext>>,
    _settings_store: &Arc<SettingsPersister>,
) {
    DB.set(Some(Arc::clone(db)));
    let ui_weak = ui.as_weak();
    ui.global::<RiRangeModel>().on_chip_clicked(move || {
        if let Some(ui) = ui_weak.upgrade() {
            ui.global::<RiChartModel>().invoke_open_chart();
        }
    });
}

/// Registers the Save listener of the RI range: a Save makes a design that was edited when it was
/// solved equal to its row, so it is traced again and its range is stored.
///
/// The editor's setup calls this right after `native_io::reset_for_new_window`, which drops every
/// save listener: registered from [`setup`] (which runs before the editor's setup) it was lost.
pub(in crate::gui) fn listen_for_saves() {
    crate::gui::editor::native_io::on_save_completed(|ui, state, _| {
        let Ok(editor) = state.try_borrow() else {
            return;
        };
        let (saved, design) = (
            saved_catalogue_source(&editor),
            editor.current_design_id(),
        );
        drop(editor);
        if let Some(saved) = saved {
            design_saved(ui, saved, &design);
        }
    });
}

/// Cancels an export waiting for a traced range before releasing the window's holders.
pub(in crate::gui) fn release_window_state() {
    super::export_wait::release_window_state();
}

/// The newest result for the design as it is solved now.
///
/// `None` while it is computing, and without a design.
pub(in crate::gui) fn latest() -> Option<Arc<RiRange>> {
    STATE.with(|state| state.latest.clone())
}

/// The range of design `key` when it is traced; `None` while it is computing, for an edit the
/// solve has not reached, and for another design.
pub(in crate::gui) fn latest_for(key: &DesignKey) -> Option<Arc<RiRange>> {
    STATE.with(|state| match admit(state, key) {
        Admission::Ready(range) => Some(range),
        Admission::Wait(_) | Admission::Ended => None,
    })
}

/// What a waiter for design `key` would find now, without registering one: a field that
/// only shows the state reads this, and an `Ended` answer is final. It is asked about the open
/// design, so a solve that is on its way to this worker counts as a trace to come.
pub(in crate::gui) fn admission_for(key: &DesignKey) -> Admission {
    let admission = STATE.with(|state| admit(state, key));
    while_landing(admission, crate::gui::editor::verdict::solve_is_landing())
}

/// Runs `done` on the UI thread once the range of design `key` is settled: at once with it when
/// it exists, at once as ended when the worker holds no such design (or no solved design at all)
/// or the trace of the design already failed, otherwise when the trace of that design lands or
/// fails, or the design is replaced or loses its solve. `done` runs exactly once (but not when
/// the window is released).
pub(in crate::gui) fn when_settled(
    ui: &MainWindow,
    key: DesignKey,
    done: impl FnOnce(&MainWindow, Settled) + 'static,
) {
    let admission = STATE.with_mut(|state| match admit(state, &key) {
        Admission::Wait(_) => {
            state.waiting.push((key, Box::new(done)));
            None
        }
        Admission::Ready(range) => Some((Settled::Ready(range), done)),
        Admission::Ended => {
            let end = wait_end(state, &key);
            Some((Settled::Ended(end), done))
        }
    });
    if let Some((settled, done)) = admission {
        done(ui, settled);
    }
}

/// Keeps the design of the solve that just landed; [`design_changed`] acts on it.
///
/// `solved` is `None` for a design that did not solve, and a design without tiers is no design.
/// `saved` is the library row the design EQUALS ([`saved_catalogue_source`]): the stored range
/// is judged against the row's geometry.
/// `key` names the design: callers waiting for the range of another document are ended by
/// [`design_changed`], not served the new document's range.
pub(in crate::gui::editor) fn note_solved(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    n_d: f64,
    saved: Option<CatalogueSource>,
    key: DesignKey,
) {
    let held = snapshot_of(design, solved, n_d, saved).map(|snapshot| Held {
        snapshot,
        basis: ResultBasis::at(key.design),
        generation: key.generation,
    });
    STATE.with_mut(|state| state.held = held);
}

/// The held snapshot with library row `row` attached, when it describes the saved `design` and
/// does not already hold that row revision; `None` otherwise.
fn attach_saved(held: &Held, design: &HistoryDesignId, row: CatalogueSource) -> Option<Snapshot> {
    let snapshot = &held.snapshot;
    (held.basis.describes(design) && snapshot.saved.as_ref() != Some(&row)).then(|| Snapshot {
        design: snapshot.design.clone(),
        solved: snapshot.solved.clone(),
        n0: snapshot.n0,
        saved: Some(row),
    })
}

/// A Save of `design` landed in library row `saved`: the design that had unsaved edits
/// when it was solved (or whose row the Save wrote again) now equals that row revision, so its
/// range is traced again and stored against it. Does nothing when the held stone is not the saved
/// design's or already holds that row revision.
fn design_saved(ui: &MainWindow, saved: CatalogueSource, design: &HistoryDesignId) {
    let attached = STATE.with_mut(|state| {
        let held = state.held.as_mut()?;
        let again = attach_saved(held, design, saved)?;
        held.snapshot = Arc::new(again);
        Some(())
    });
    if attached.is_some() {
        design_changed(ui);
    }
}

/// The open design has gone (or has no tiers): hides the chip and forgets the range.
pub(in crate::gui) fn design_cleared(ui: &MainWindow) {
    STATE.with_mut(|state| state.held = None);
    design_changed(ui);
}

/// Called after every solve and material change: shows the hint and starts the trace once
/// changes pause.
pub(in crate::gui) fn design_changed(ui: &MainWindow) {
    let (serial, snapshot, ended, end) = STATE.with_mut(|state| {
        if let Some(cancel) = state.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        state.serial += 1;
        state.latest = None;
        state.failed_serial = None;
        let waiting = std::mem::take(&mut state.waiting);
        let (keep, ended) = partition_waiters(waiting, state.held.as_ref());
        state.waiting = keep;
        let end = end_without_range(state.held.as_ref());
        let snapshot = state.held.as_ref().map(|held| Arc::clone(&held.snapshot));
        (state.serial, snapshot, ended, end)
    });
    DEBOUNCE.with(Timer::stop);
    // A caller that waited for another document's range (or for a design that is gone) is told.
    for done in ended {
        done(ui, Settled::Ended(end));
    }
    // The field's preview and an open chart follow the design the worker holds now, also one that
    // gives nothing to trace.
    super::field::standing_changed(ui);
    crate::gui::editor::ri_chart::standing_changed(ui);
    let Some(snapshot) = snapshot else {
        present::hide(ui);
        return;
    };
    present::show_hint(ui, &snapshot.design, &snapshot.solved);
    let ui_weak = ui.as_weak();
    DEBOUNCE.with(|timer| {
        timer.start(TimerMode::SingleShot, REQUEST_DEBOUNCE, move || {
            start(&ui_weak, serial, Arc::clone(&snapshot));
        });
    });
}

/// The snapshot of a solve, or `None` for a design that gives nothing to trace.
fn snapshot_of(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    n0: f64,
    saved: Option<CatalogueSource>,
) -> Option<Arc<Snapshot>> {
    let solved = solved.filter(|_| !design.tiers.is_empty())?;
    Some(Arc::new(Snapshot {
        design: design.clone(),
        solved: solved.to_vec(),
        n0,
        saved,
    }))
}

/// Traces exactly `design` with the masts `solved` at the index `n0`, for a caller that waits
/// for this one result (the cutting sheet export).
///
/// It is independent of the debounced trace of the open design, of Auto-Solve and of later
/// edits, and stores nothing. `None` when the design gives nothing to trace (no tiers, a mast
/// list that does not fit, or a concave tool that cannot be placed) or `cancel` stopped it. Runs
/// on the caller's thread.
pub(super) fn trace_for(
    design: &Design,
    solved: &[SolvedTier],
    n0: f64,
    cancel: &AtomicBool,
) -> Option<Arc<RiRange>> {
    if design.tiers.is_empty() {
        return None;
    }
    trace(design, solved, n0, None, cancel).map(|(range, _)| range)
}

/// What became of storing a traced range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Storing {
    /// There was no library or no saved row to store it for.
    NotAsked,
    /// The row holds it now.
    Stored,
    /// It was not stored; the sentence for the cutter.
    Refused(&'static str),
}

/// What a trace gives: the range, and what became of storing it.
type Traced = (Arc<RiRange>, Storing);

/// The landing of the trace job's `answer`: the range, `None` when the job gave none, and what
/// became of storing it.
fn landing_of(answer: Result<Option<Traced>, Lost>) -> (Option<Arc<RiRange>>, Storing) {
    match answer {
        Ok(Some((range, storing))) => (Some(range), storing),
        Ok(None) => (None, Storing::NotAsked),
        Err(lost) => {
            tracing::warn!("{}", lost.sentence("The RI range could not be traced"));
            (None, Storing::NotAsked)
        }
    }
}

/// Starts the trace of `snapshot` on a thread of its own.
fn start(ui_weak: &Weak<MainWindow>, serial: u64, snapshot: Arc<Snapshot>) {
    let Some(ui) = ui_weak.upgrade() else {
        return;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    STATE.with_mut(|state| {
        if state.serial == serial {
            state.cancel = Some(Arc::clone(&cancel));
        }
    });
    // A weak handle only: the trace computes for a while, and this thread must not keep the
    // library handle alive after its window was let go. The range is stored, if at all, only
    // when the handle is still there at the end.
    let db: Option<std::sync::Weak<Mutex<Database>>> =
        DB.with(|db| db.as_ref().map(Arc::downgrade));
    #[cfg(feature = "ui-harness")]
    crate::harness_support::RANGE_TRACES.opened(serial);
    // A refused start shows no message: the cutter did not ask for this trace, and whoever
    // waits for the number is told in `landed`.
    background::run_in_background(
        "ri-range",
        &ui,
        move || {
            let store = db.as_ref().zip(snapshot.saved.as_ref());
            trace(
                &snapshot.design,
                &snapshot.solved,
                snapshot.n0,
                store,
                &cancel,
            )
        },
        move |ui, answer| {
            let (range, storing) = landing_of(answer);
            match storing {
                Storing::Refused(sentence) => crate::gui::show_toast(ui, sentence, MessageKind::Info),
                // The row was written, also by a trace that is no longer current.
                Storing::Stored => crate::gui::material_reference::designs_changed(),
                Storing::NotAsked => {}
            }
            #[cfg(feature = "ui-harness")]
            crate::harness_support::RANGE_TRACES
                .deliver(serial, ui, move |ui| landed(ui, serial, range));
            #[cfg(not(feature = "ui-harness"))]
            landed(ui, serial, range);
        },
    );
}

/// A trace's result, back on the UI thread. Dropped when `serial` is no longer current.
///
/// A current trace that gave no range (no solve, a panic, a thread that did not start) still ends
/// every waiter, as failed: nothing is left on "computing" for good. Returns whether the
/// trace was still the current one.
fn landed(ui: &MainWindow, serial: u64, range: Option<Arc<RiRange>>) -> bool {
    let waiting = STATE.with_mut(|state| take_settled(state, serial, range.as_ref()));
    let Some(waiting) = waiting else {
        return false;
    };
    let Some(range) = range else {
        for (_, done) in waiting {
            done(ui, Settled::Ended(WaitEnd::Failed));
        }
        return true;
    };
    present::show_traced(ui, &range);
    crate::gui::editor::verdict::apply_small_tilt(ui);
    for (_, done) in waiting {
        done(ui, Settled::Ready(Arc::clone(&range)));
    }
    true
}

/// Traces the finished stone of `design` with the masts `solved` at the index `n0` (or takes the
/// cached range) and, with `store`, stores it for that library row.
///
/// `None` when `cancel` stopped it, `solved` does not fit the design's tiers or a concave tool
/// cannot be placed.
fn trace(
    design: &Design,
    solved: &[SolvedTier],
    n0: f64,
    store: Option<(&std::sync::Weak<Mutex<Database>>, &CatalogueSource)>,
    cancel: &AtomicBool,
) -> Option<Traced> {
    let solved_stone = SolvedStone::new(design, solved)?;
    let finished = solved_stone.finished();
    let slot = ri_range::cache_key(finished, n0);
    let range = cache_get(slot).or_else(|| {
        let range = Arc::new(ri_range::compute(finished, n0, cancel)?);
        cache_put(slot, Arc::clone(&range));
        Some(range)
    })?;
    // A cancelled run (a cache hit included) stores nothing: a newer change owns the result.
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let storing = store
        .and_then(|(db, saved)| {
            let db = db.upgrade()?;
            Some(persist(
                &db,
                saved,
                ri_range::stored_key(finished),
                &range,
            ))
        })
        .map_or(Storing::NotAsked, |written| {
            written.map_or_else(Storing::Refused, |()| Storing::Stored)
        });
    Some((range, storing))
}

/// What the cutter reads when the row no longer holds the design the range was traced for.
/// True for a row another window, program or sync wrote and for a design this window replaced.
const ENTRY_CHANGED: &str = "The RI range was not stored in the library: the design there was \
                             changed or removed after this one was loaded or saved. \
                             Load it from the library again, or save it anew if it is gone.";

/// What the cutter reads when the library could not be read or written.
const STORE_FAILED: &str = "The RI range could not be stored in the library.";

/// Stores the range of library row `saved` (the hash bits as the library keeps them), only while
/// the row still holds the design of that revision ([`CatalogueSource::current_row`]). The range
/// is traced with the library unlocked, so the row can be saved, reimported or have its side
/// values (frosting, axes, finish) changed meanwhile; the check and the write are one write
/// transaction. The error is the sentence for the cutter.
fn persist(
    db: &Mutex<Database>,
    saved: &CatalogueSource,
    planes_hash: u64,
    range: &RiRange,
) -> Result<(), &'static str> {
    let db = db.lock().unwrap_or_else(PoisonError::into_inner);
    let written = db.in_write_transaction(|db| -> anyhow::Result<bool> {
        let Some(row) = saved.current_row(db)? else {
            return Ok(false);
        };
        let stored = StoredRiRange {
            entry_id: row.id,
            planes_hash: i64::from_ne_bytes(planes_hash.to_ne_bytes()),
            threshold_version: i64::from(range.threshold_version),
            n_low: range.n_low,
            n_high: range.n_high,
            n0_e4: Some(ri_range::n0_key(range.n0)),
        };
        db.put_ri_range_at_stamp(&stored, row.updated_at)
    });
    drop(db);
    match written {
        Ok(true) => Ok(()),
        Ok(false) => Err(ENTRY_CHANGED),
        Err(error) => {
            tracing::warn!("the RI range was not stored: {error:#}");
            Err(STORE_FAILED)
        }
    }
}

/// The cached range of `slot`.
fn cache_get(slot: u64) -> Option<Arc<RiRange>> {
    let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache
        .iter()
        .find(|(key, _)| *key == slot)
        .map(|(_, range)| Arc::clone(range))
}

/// Remembers `range` under `slot`, dropping the oldest beyond [`CACHE_CAPACITY`].
fn cache_put(slot: u64, range: Arc<RiRange>) {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.retain(|(key, _)| *key != slot);
    cache.push((slot, range));
    if cache.len() > CACHE_CAPACITY {
        cache.remove(0);
    }
}

#[cfg(test)]
mod key_tests;
#[cfg(test)]
pub(super) mod tests;
