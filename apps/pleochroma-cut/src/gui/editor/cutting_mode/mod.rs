//! Cutting mode on the desktop: the full-window, one-step-per-page view of the cutting
//! instructions, with a done mark and index ticks per design.
//!
//! The pure model -- the steps in sheet order, their keys and fingerprints, the marks and how
//! they count, the page texts and the index wheel -- is `pleochroma_editor::cutting_mode`. This
//! module is the window side:
//!
//! - **opening** (`CuttingModeModel.open_cutting_mode`, the one entry for every button, menu
//!   item and command, and for a design that was just loaded for cutting): the design is solved
//!   and its steps built on a worker thread ([`preparation`]), then the marks are read from the
//!   library and the page opens at the first step not done. Without steps the screen says why;
//! - **stepping** (arrow keys, buttons): moves the page, and [`picture`] draws the stone after
//!   that step, with its tier highlighted, on a thread of its own and at the size of the page;
//! - **marking** (Space or D, the button, a click on an index chip): stores the change in the
//!   library ([`store`]) on the io worker, and the page shows the marks that are stored once the
//!   write answers, so what the page shows is what is stored;
//! - **design changes** (Undo, Open, an edit made while the screen is up): a change is announced
//!   by [`design_moved`]; the steps are built again, staying on the same tier when it still
//!   exists;
//! - **closing** drops the steps. The editor's viewport was never touched.
//!
//! Everything runs on the UI thread except the solve and the progress I/O: loading, saving and
//! clearing the marks run in order on the one [`io`] worker thread, and their answers land back on
//! the UI thread. The state lives in a thread-local session (the same way the editor's other
//! per-window state does), and no `EditorState` borrow is held across a call into Slint.

mod actions;
mod deliver;
mod gate;
mod io;
mod picture;
mod preparation;
mod push;
mod store;
#[cfg(test)]
mod test_page;

use self::{
    gate::{Observed, RetryGate, Tick, Verdict, judge, resume_key_for, tick},
    io::{Actions, Intent},
    picture::StepStone,
    preparation::prepare_from_library,
};
use super::state::EditorState;
use crate::{
    CuttingModeModel, MainWindow,
    gui::{
        background::{CancelOnDrop, OrderedWorker, run_in_background},
        latest_worker::LatestWorker,
        messages::MessageKind,
        show_toast,
        tutorial_events::raise,
    },
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    cutting_mode::{
        CuttingPlan,
        progress::{Progress, next_position, previous_position},
    },
    guide::viewing_events as events,
};
use pleochroma_vault::{db::sqlite::Database, model::design_key::normalize_design_uuid};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::AtomicBool, atomic::Ordering},
    time::Duration,
};

/// How long a preparation that failed for a passing reason waits before it is tried again.
const RETRY_AFTER: Duration = Duration::from_millis(400);

/// What names the design the steps were built from: if any part differs, the steps are stale.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Watch {
    /// The design's library UUID (normalised).
    uuid: String,
    /// `EditorSession::current_generation`: bumped by every edit, undo and redo.
    generation: u64,
    /// `EditorState::design_epoch`: bumped when a different design replaces this one.
    epoch: u64,
}

/// The editor state and the library, as the callbacks reach them.
type EditorHandles = (Rc<RefCell<EditorState>>, Arc<Mutex<Database>>);

/// The handles the callbacks work through.
struct Handles {
    state: Rc<RefCell<EditorState>>,
    db: Arc<Mutex<Database>>,
}

/// The steps of a preparation while the marks are being read.
struct Loading {
    watch: Watch,
    /// The window holds the only strong reference while the progress job is queued.
    plan: Arc<CuttingPlan>,
    stone: Arc<StepStone>,
}

/// What this window remembers while cutting mode is open.
#[derive(Default)]
struct Session {
    handles: Option<Handles>,
    /// Counts the preparations started; a result for an older one is dropped.
    ticket: u64,
    /// A preparation is running on the worker thread.
    preparing: bool,
    /// Raises the flag of the running solve when it is dropped or replaced.
    solving: Option<CancelOnDrop>,
    /// One tick that tries a failed preparation again.
    retry: Option<Timer>,
    /// The steps that wait for their marks.
    loading: Option<Loading>,
    /// The steps, once built.
    plan: Option<CuttingPlan>,
    /// What the pictures of the steps are drawn from.
    stone: Option<Arc<StepStone>>,
    /// The size of the picture area in logical pixels, as the screen reports it.
    picture_size: Option<(f32, f32)>,
    /// The size and theme of the last request; `None` while this page has asked for none.
    drawn_for: Option<(f32, f32, bool)>,
    /// The thread that draws the pictures, started on first use.
    picture: Option<LatestWorker<picture::Queued>>,
    /// The marks of the design, as stored.
    progress: Progress,
    /// The step showing.
    position: usize,
    /// What the steps were built from.
    watch: Option<Watch>,
    /// The step key to stay on when the steps are rebuilt (a refresh), else the page opens at
    /// the first step not done.
    resume_key: Option<String>,
    /// Bounds the rebuilds of a design whose steps keep failing.
    gate: RetryGate,
    /// The revision token of the marking write in flight.
    actions: Actions,
    /// The thread that reads and writes the marks, started on first use.
    worker: Option<OrderedWorker>,
}

crate::gui::window_local::window_local! {
    /// The window's session. Slint callbacks and the editor run on one thread, so a
    /// thread-local needs no lock.
    static SESSION: Session, holds: |session| session.handles.is_some();
}

fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> R {
    SESSION.with_mut(f)
}

fn handles() -> Option<EditorHandles> {
    with_session(|session| {
        session
            .handles
            .as_ref()
            .map(|h| (Rc::clone(&h.state), Arc::clone(&h.db)))
    })
}

/// Wires the cutting mode screen's callbacks and remembers the handles it works through.
/// Called once, when the editor is set up.
pub(super) fn setup_cutting_mode(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    db: &Arc<Mutex<Database>>,
) {
    with_session(|session| {
        session.handles = Some(Handles {
            state: Rc::clone(state),
            db: Arc::clone(db),
        });
        session.picture = Some(picture::worker(ui.as_weak()));
    });
    let model = ui.global::<CuttingModeModel>();

    let weak = ui.as_weak();
    model.on_stone_resized(move |width, height| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let high_contrast = crate::gui::preferences::high_contrast_enabled();
        let new = with_session(|session| {
            session.picture_size = Some((width, height));
            picture::is_new(session.drawn_for, (width, height), high_contrast)
        });
        if new {
            picture::ask(&ui);
        }
    });

    let weak = ui.as_weak();
    model.on_open_requested(move || {
        if let Some(ui) = weak.upgrade() {
            open(&ui);
        }
    });
    let weak = ui.as_weak();
    model.on_closed(move || {
        if let Some(ui) = weak.upgrade() {
            closed(&ui);
        }
    });
    let weak = ui.as_weak();
    model.on_previous(move || {
        if let Some(ui) = weak.upgrade() {
            let target = with_session(|session| previous_position(session.position));
            go_to(&ui, target);
        }
    });
    let weak = ui.as_weak();
    model.on_next(move || {
        if let Some(ui) = weak.upgrade() {
            go_to(&ui, next_step());
        }
    });
    let weak = ui.as_weak();
    model.on_jump_to(move |step| {
        if let (Some(ui), Ok(step)) = (weak.upgrade(), usize::try_from(step)) {
            let last = with_session(|session| session.plan.as_ref().map(|plan| plan.steps.len()));
            if last.is_some_and(|count| step < count) {
                go_to(&ui, Some(step));
            }
        }
    });
    let weak = ui.as_weak();
    model.on_toggle_done(move || {
        if let Some(ui) = weak.upgrade() {
            actions::press(&ui, Intent::ToggleDone);
        }
    });
    let weak = ui.as_weak();
    model.on_mark_done_and_next(move || {
        if let Some(ui) = weak.upgrade() {
            actions::press(&ui, Intent::MarkDoneNext);
        }
    });
    let weak = ui.as_weak();
    model.on_chip_clicked(move |chip| {
        let (Some(ui), Ok(chip)) = (weak.upgrade(), usize::try_from(chip)) else {
            return;
        };
        actions::press(&ui, Intent::Chip(chip));
    });
    let weak = ui.as_weak();
    model.on_reset_confirmed(move || {
        if let Some(ui) = weak.upgrade() {
            actions::press(&ui, Intent::Reset);
        }
    });
}

// ---------------------------------------------------------------------------------------
// Opening and rebuilding.
// ---------------------------------------------------------------------------------------

/// The design as the editor holds it right now, or why it cannot be read.
enum Snapshot {
    /// The editor state is in use by something else this instant.
    Busy,
    /// No design is open.
    NoDesign,
    /// The design has no library identity to file marks under.
    Unidentified,
    /// A copy of the design and what names it.
    Ready(Box<Design>, Watch),
}

fn snapshot(state: &RefCell<EditorState>) -> Snapshot {
    let Ok(st) = state.try_borrow() else {
        return Snapshot::Busy;
    };
    if !st.has_design {
        return Snapshot::NoDesign;
    }
    let Some(uuid) = normalize_design_uuid(st.design_uuid()) else {
        return Snapshot::Unidentified;
    };
    let watch = Watch {
        uuid,
        generation: st.current_generation(),
        epoch: st.design_epoch.load(Ordering::Relaxed),
    };
    Snapshot::Ready(Box::new(st.design.clone()), watch)
}

/// What the editor holds now: busy, no identified design (the UUID is absent), or the design's
/// [`Watch`].
fn observe(state: &RefCell<EditorState>) -> Observed {
    let Ok(st) = state.try_borrow() else {
        return Observed::Busy;
    };
    if !st.has_design {
        return Observed::Absent;
    }
    let Some(uuid) = normalize_design_uuid(st.design_uuid()) else {
        return Observed::Absent;
    };
    Observed::Now(Watch {
        uuid,
        generation: st.current_generation(),
        epoch: st.design_epoch.load(Ordering::Relaxed),
    })
}

/// Whether an action on the steps may run now: the open design must be exactly the one they
/// were built from (UUID, epoch and revision). Says why not on the screen when it may not.
fn action_allowed(ui: &MainWindow) -> bool {
    let Some((state, _)) = handles() else {
        return false;
    };
    let built_from = with_session(|session| session.watch.clone());
    match judge(built_from.as_ref(), &observe(&state)) {
        Verdict::Go => true,
        Verdict::Stale => {
            check_for_change(ui);
            show_toast(
                ui,
                "The design changed, so these steps are being rebuilt. Nothing was changed; try again in a moment.",
                MessageKind::Info,
            );
            false
        }
        Verdict::Unknown => {
            show_toast(
                ui,
                "The editor is busy right now. Try again in a moment.",
                MessageKind::Info,
            );
            false
        }
    }
}

/// Shows `message` on the screen in place of a page.
fn fail(ui: &MainWindow, message: &str) {
    let model = ui.global::<CuttingModeModel>();
    model.set_error(message.into());
    model.set_busy(false);
}

/// The screen has just opened: apply what was typed, then build the steps.
fn open(ui: &MainWindow) {
    if handles().is_none() {
        fail(ui, "Cutting mode is not ready yet. Try again in a moment.");
        return;
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        // The reason is marked on the field: the screen gives way to it.
        ui.global::<CuttingModeModel>().invoke_close();
        return;
    }
    with_session(|session| {
        session.resume_key = None;
        session.plan = None;
        session.stone = None;
        session.picture_size = None;
        session.drawn_for = None;
        session.progress = Progress::default();
        session.position = 0;
        session.watch = None;
        session.actions.invalidate();
    });
    prepare_steps(ui);
}

/// Takes the waiting retry out of the session and drops it once the borrow has ended.
fn drop_retry() {
    let retry = with_session(|session| session.retry.take());
    drop(retry);
}

/// Starts a preparation: its ticket, and the flag that ends its solve. The one before is
/// cancelled.
fn begin_preparation(session: &mut Session) -> (u64, Arc<AtomicBool>) {
    session.ticket += 1;
    session.loading = None;
    session.preparing = true;
    session.retry = None;
    let flag = CancelOnDrop::new();
    let shared = flag.shared();
    session.solving = Some(flag);
    (session.ticket, shared)
}

/// Nobody waits for the steps any more: no ticket is current, and a solve in progress is
/// cancelled.
fn end_work(session: &mut Session) {
    session.ticket += 1;
    session.loading = None;
    session.solving = None;
    session.retry = None;
    session.preparing = false;
}

/// Tries the same design once more after [`RETRY_AFTER`]: a failure that nothing reports the
/// end of.
fn try_again_soon(ui: &MainWindow) {
    let weak = ui.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::SingleShot, RETRY_AFTER, move || {
        if let Some(ui) = weak.upgrade() {
            check_for_change(&ui);
        }
    });
    let old = with_session(|session| session.retry.replace(timer));
    drop(old);
}

/// Builds the steps of the design now open, on a worker thread, and shows the page when they
/// are ready. A result that a newer request or the closing screen has overtaken is dropped.
fn prepare_steps(ui: &MainWindow) {
    let Some((state, db)) = handles() else {
        fail(ui, "Cutting mode is not ready yet. Try again in a moment.");
        return;
    };
    let (design, watch) = match snapshot(&state) {
        Snapshot::Ready(design, watch) => (design, watch),
        Snapshot::Busy => {
            fail(
                ui,
                "The editor is busy right now. The steps follow in a moment.",
            );
            try_again_soon(ui);
            return;
        }
        Snapshot::NoDesign => {
            fail(ui, "Open or create a design first.");
            return;
        }
        Snapshot::Unidentified => {
            fail(
                ui,
                "This design has no library identity yet, so its progress could not be kept. Save it once and try again.",
            );
            return;
        }
    };
    drop_retry();
    let (ticket, cancel) = with_session(begin_preparation);
    let work = move || prepare_from_library(&db, &design, &cancel);
    run_in_background("cutting-mode-steps", ui, work, move |ui, answer| {
        deliver::prepared(ui, ticket, watch, answer);
    });
}

/// The open design is another one now. Called by `design_moved` with no borrow held.
pub(super) fn design_moved(ui: &MainWindow) {
    check_for_change(ui);
}

/// What the steps, or the marks still being read, were built from, and the key of the step
/// showing; `None` while a solve runs.
fn standing(session: &Session) -> Option<(Option<Watch>, Option<String>)> {
    if let Some(loading) = &session.loading {
        return Some((Some(loading.watch.clone()), session.resume_key.clone()));
    }
    if session.preparing {
        return None;
    }
    let key = session
        .plan
        .as_ref()
        .and_then(|plan| plan.steps.get(session.position))
        .map(|step| step.key.clone());
    Some((session.watch.clone(), key))
}

/// When the design is not the one the steps were built from (an Undo, an Open, an edit),
/// builds them again, staying on the same tier when it still exists.
fn check_for_change(ui: &MainWindow) {
    if !ui.global::<CuttingModeModel>().get_open() {
        return;
    }
    let Some((built_from, key)) = with_session(|session| standing(session)) else {
        return;
    };
    let Some((state, _)) = handles() else {
        return;
    };
    let seen = observe(&state);
    match with_session(|session| tick(built_from.as_ref(), seen, &session.gate)) {
        Tick::Nothing => {}
        Tick::Later => try_again_soon(ui),
        // The design went away (closed, or it has no identity now): its steps and marks
        // describe nothing, so they are dropped instead of staying on screen.
        Tick::Gone => invalidate(ui),
        Tick::Rebuild(now) => {
            with_session(|session| {
                session.resume_key = resume_key_for(built_from.as_ref(), &now, key);
            });
            // No old controls while the new steps are built: marks are refused until they land.
            ui.global::<CuttingModeModel>().set_busy(true);
            prepare_steps(ui);
        }
    }
}

/// Drops the steps, the marks and the page of a design that is no longer open, and says so.
fn invalidate(ui: &MainWindow) {
    drop_retry();
    with_session(|session| {
        end_work(session);
        session.plan = None;
        session.stone = None;
        session.progress = Progress::default();
        session.position = 0;
        session.watch = None;
        session.resume_key = None;
        session.actions.invalidate();
    });
    ui.global::<CuttingModeModel>().set_saving(false);
    push::clear_page(ui);
    fail(
        ui,
        "The design these steps were built for is no longer open.",
    );
}

// ---------------------------------------------------------------------------------------
// Stepping and marking.
// ---------------------------------------------------------------------------------------

/// How many steps are marked done: what the page's progress line counts.
fn done_count() -> usize {
    with_session(|session| {
        session
            .plan
            .as_ref()
            .map_or(0, |plan| session.progress.done_count(&plan.steps))
    })
}

/// Tells an open tutorial that a step was marked done, when the last change raised the number
/// of done steps above `before`. Taking a mark back or ticking one index of several does not.
fn report_marked(ui: &MainWindow, before: usize) {
    if done_count() > before {
        raise(ui, events::CUTTING_STEP_MARKED);
    }
}

/// The step after the one showing, if there is one.
fn next_step() -> Option<usize> {
    with_session(|session| {
        session
            .plan
            .as_ref()
            .and_then(|plan| next_position(session.position, plan.steps.len()))
    })
}

/// Moves to step `target` (when there is one) and shows it.
fn go_to(ui: &MainWindow, target: Option<usize>) {
    if let Some(target) = target {
        with_session(|session| session.position = target);
        show_current(ui);
    }
}

/// Pushes the page of the step showing and draws its stone.
fn show_current(ui: &MainWindow) {
    let name = ui.get_loaded_design_name();
    SESSION.with(|session| {
        let Some(plan) = &session.plan else {
            return;
        };
        push::push_page(ui, plan, &session.progress, session.position, name.as_str());
    });
    picture::ask(ui);
}

// ---------------------------------------------------------------------------------------
// Closing.
// ---------------------------------------------------------------------------------------

/// The screen closed (Esc, the Close button, the menu): ends the session's work and clears the
/// page. The editor's viewport was never touched.
fn closed(ui: &MainWindow) {
    drop_retry();
    with_session(|session| {
        end_work(session);
        session.plan = None;
        session.stone = None;
        session.picture_size = None;
        session.drawn_for = None;
        session.progress = Progress::default();
        session.position = 0;
        session.watch = None;
        session.resume_key = None;
        session.gate.reset();
        session.actions.invalidate();
    });
    push::clear_page(ui);
    let model = ui.global::<CuttingModeModel>();
    model.set_error("".into());
    model.set_busy(false);
    model.set_saving(false);
}

/// Ends the thread that reads and writes the marks, so the next job starts a new one.
#[cfg(feature = "ui-harness")]
pub fn harness_end_cutting_worker() {
    let worker = with_session(|session| session.worker.take());
    drop(worker);
}

#[cfg(test)]
mod tests;
