//! The Help another coordinator page: this computer lends its render power to another
//! coordinator.
//!
//! The owner pastes the worker link made by "Add a render computer" on the other coordinator
//! (`PairingLink::parse`, worker role only), confirms with Connect (`claim_any` on the link's
//! addresses, then the connection is saved and the certificate goes into the per-user
//! `worker-cert` folder or a chosen one), and the join starts (`crate::join::start`). A timer
//! (every 500 ms, `TICK`; pinned by `the_page_timer_ticks_every_half_second`) carries out the
//! wish about this computer's coordinator, and the status feed shows what the join is doing
//! while the page is shown. What the page decides without the window is in
//! [`super::worker_support`]; the saved choices are in `worker_mode/choices.rs`, and how a join
//! is prepared and given up (Stop, "Run a coordinator here": the newest choice wins) is in
//! `worker_mode/preparation.rs`.
//!
//! The last connection is saved in the settings (`run = "worker"` and the `worker_*` fields), so a
//! program started with that setting rejoins by itself: `gui::app` calls [`resume_if_saved`] after
//! the pages are wired, window shown or not (an auto-start with `--minimized` has none).
//!
//! A join and the coordinator of this computer do not run side by side, and the order is kept:
//! Connect saves `run = "worker"` first, then stops the local coordinator through the shell's
//! Start/Stop button (a wish the timer carries out once the coordinator is not busy), and only
//! when it has stopped the join starts. Stop ends the join, and once the join has really ended
//! and `run` is `here` again (saved), the shell's Start starts the coordinator. A save that is
//! refused starts nothing and shows its problem.
//!
//! Two kinds of problem are kept apart: `WorkerModeState.error` is the join's own (shown inside
//! the status card, written only from the join's status), `page-error` is the page's (a refused
//! save, a missing certificate, a failed claim; shown outside the card with its buttons).
//!
//! A pairing link is a secret: while it is in the field it sits in the Slint `link-text`
//! property and, parsed, in the page's state. A claim that failed before the code was used
//! leaves it in the field so Connect can be pressed again; when the code is used up (even if the
//! save then failed) both are forgotten (window check
//! `pagesb_worker_failed_claim_that_kept_the_code_keeps_the_link_in_the_field`). It is never
//! logged, and no type here derives `Debug`.

mod choices;
mod preparation;

pub use super::worker_join::{Claimer, FolderCheck, JoinStarter, RunningJoin};
#[cfg(any(test, feature = "test-support"))]
pub use super::worker_join::{use_real_joins, use_starter};
#[cfg(any(test, feature = "test-support"))]
use super::worker_support::Outcome;
use super::{
    self as pages,
    render_rows::logical_threads,
    worker_claim::Ticket,
    worker_join,
    worker_support::{
        LinkCheck, LocalWish, StopStep, check_link, chip_text, coordinator_label, coordinator_name,
        hardware_text, join_may_start, local_step, phase_code, status_right, status_text, stop_step,
    },
};
use crate::{
    control::backend::CoordinatorStatus,
    gui::{
        app::{ActiveBackend, AppWindow, ShellState, WorkerModeState},
        util::{
            claims::Claims,
            clipboard_thread, timer,
            work::could_not_start,
            write_queue::{Latest, WriteQueue},
        },
    },
    join::JoinPhase,
    settings::{self, CoordinatorSettings},
};
use pleochroma_net::pairing::PairingLink;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, atomic::AtomicU64},
    time::Duration,
};
use zeroize::Zeroizing;

/// How often a wish about this computer's coordinator is looked at.
const TICK: Duration = Duration::from_millis(500);

/// The status line while the page prepares a join (the claim, the save, the stop of this
/// computer's coordinator).
const PREPARING: &str = "Connecting to the coordinator\u{2026}";

thread_local! {
    /// The page's driver, set by [`wire`]; the helper threads reach it through the event loop.
    static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) };
    /// The tick timer; a `Timer` stops when dropped, so it lives for the UI thread.
    static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

/// A join that is ready to start as soon as this computer's coordinator has stopped.
struct Waiting {
    /// The settings the join starts with (the connection is saved already).
    saved: CoordinatorSettings,
    /// The certificate folder it uses.
    folder: PathBuf,
}

/// What the page remembers between ticks.
struct Inner {
    /// The running join, if any.
    handle: Option<Box<dyn RunningJoin>>,
    /// The pasted link when it is a valid worker link (a secret, wiped when dropped).
    link: Option<PairingLink>,
    /// What the page wants done with this computer's coordinator.
    wish: LocalWish,
    /// A stop was asked and the join has not ended yet: the page shows "Stopping…" and allows
    /// no new start until it has.
    stopping: bool,
    /// The join that waits for this computer's coordinator to stop.
    waiting: Option<Waiting>,
    /// The preparation that runs has told this computer's coordinator to stop.
    stop_pressed: bool,
    /// How a pasted code is redeemed.
    claimer: Claimer,
    /// The claims that are on the network, each with the token of its link (a secret, wiped
    /// when dropped).
    claiming: Vec<(Zeroizing<String>, Ticket)>,
    /// How the certificate folder of a join is looked at.
    folder_check: FolderCheck,
}

/// The page's driver.
struct Ctx {
    window: slint::Weak<AppWindow>,
    inner: RefCell<Inner>,
    /// The window's queue of this computer's settings writes.
    writes: WriteQueue,
    /// The claims the quit waits for.
    claims: Claims,
    /// The number of the newest join preparation (`worker_mode/preparation.rs`).
    preparation: Latest,
    /// The number of the newest preparation whose claim is saved.
    newest_saved: Arc<AtomicU64>,
}

/// Connects the Help another coordinator page of `window` to `backend`: shows the saved choices,
/// validates the pasted link, connects, starts and stops the join, and shows its status.
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    let ctx = Rc::new(Ctx {
        window: window.as_weak(),
        inner: RefCell::new(Inner {
            handle: None,
            link: None,
            wish: LocalWish::None,
            stopping: false,
            waiting: None,
            stop_pressed: false,
            claimer: worker_join::network_claimer(),
            claiming: Vec::new(),
            folder_check: worker_join::folder_check(),
        }),
        writes: backend.writes().local().clone(),
        claims: backend.writes().claims().clone(),
        preparation: Latest::default(),
        newest_saved: Arc::default(),
    });
    let state = window.global::<WorkerModeState>();
    state.set_max_threads(logical_threads());
    ctx.load_choices();
    wire_callbacks(&state, &ctx);

    // A wish about this computer's coordinator is carried out whichever page is shown; it reads
    // no status. The join's status and the hardware line come from the one status feed, and
    // only while the page is shown.
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, TICK, {
        let ctx = Rc::clone(&ctx);
        move || ctx.clock()
    });
    TIMER.with(|slot| *slot.borrow_mut() = Some(timer));
    timer::register_page(
        pages::WORKER_MODE,
        Rc::new({
            let ctx = Rc::clone(&ctx);
            move |_status: &CoordinatorStatus| ctx.show()
        }),
    );
    ctx.tick();
    state.set_loaded(true);
    CTX.with(|slot| *slot.borrow_mut() = Some(ctx));
}

/// Hooks every callback of the page to the driver.
fn wire_callbacks(state: &WorkerModeState<'_>, ctx: &Rc<Ctx>) {
    state.on_link_edited({
        let ctx = Rc::clone(ctx);
        move |text| ctx.link_edited(text.as_str())
    });
    state.on_page_left({
        let ctx = Rc::clone(ctx);
        move || ctx.forget_link()
    });
    state.on_paste({
        let ctx = Rc::clone(ctx);
        move || ctx.paste()
    });
    state.on_connect({
        let ctx = Rc::clone(ctx);
        move || ctx.connect()
    });
    state.on_stop({
        let ctx = Rc::clone(ctx);
        move || ctx.stop()
    });
    state.on_cancel_preparation({
        let ctx = Rc::clone(ctx);
        move || {
            let _ = ctx.cancel_preparation();
        }
    });
    state.on_start_saved({
        let ctx = Rc::clone(ctx);
        move || ctx.begin_join()
    });
    state.on_retry({
        let ctx = Rc::clone(ctx);
        move || ctx.begin_join()
    });
    state.on_run_here({
        let ctx = Rc::clone(ctx);
        move || ctx.run_here()
    });
    state.on_choose_folder({
        let ctx = Rc::clone(ctx);
        move || ctx.choose_folder()
    });
    state.on_reset_folder({
        let ctx = Rc::clone(ctx);
        move || ctx.change_folder(None)
    });
    state.on_set_slots({
        let ctx = Rc::clone(ctx);
        move |slots| ctx.set_slots(slots)
    });
    state.on_set_mode({
        let ctx = Rc::clone(ctx);
        move |index| ctx.set_mode(index)
    });
    state.on_set_threads({
        let ctx = Rc::clone(ctx);
        move |threads| ctx.set_threads(threads)
    });
}

/// Rejoins the saved coordinator when the settings say this computer helps another one
/// (`run = "worker"` with a saved connection); does nothing otherwise.
///
/// Call it once on the UI thread after [`wire`] (`gui::app::run_with_instance`, after
/// `wire_pages`), whether the window is shown or the program started hidden in the tray. A
/// problem (the certificate folder is gone) shows on the page instead of failing the start.
pub fn resume_if_saved(_window: &AppWindow) {
    if !settings::current().resumes_worker() {
        return;
    }
    with_ctx(|ctx| {
        tracing::info!("this computer is set to help another coordinator: rejoining it");
        ctx.begin_join();
    });
}

/// Shows a claim that failed as if the helper thread had just ended it (`spent`: the code was
/// redeemed). The window checks use it to feed the page a failed claim without a coordinator.
#[cfg(any(test, feature = "test-support"))]
pub fn show_claim_failed(spent: bool, reason: &str) {
    with_ctx(|ctx| {
        let outcome = Outcome {
            spent,
            result: Err(reason.to_owned()),
        };
        ctx.claimed(ctx.preparation.take(), None, outcome);
    });
}

/// Makes `claimer` redeem the codes of this window's page from now on (for the window checks,
/// which answer a claim when they like).
#[cfg(any(test, feature = "test-support"))]
pub fn use_claimer(claimer: Claimer) {
    with_ctx(|ctx| ctx.inner.borrow_mut().claimer = claimer);
}

/// Shows a certificate folder that cannot be used as if the check at the start of a join had
/// just found it (for the window checks, like `show_claim_failed`).
#[cfg(any(test, feature = "test-support"))]
pub fn show_join_check_failed(reason: &str) {
    with_ctx(|ctx| {
        ctx.join_checked(
            ctx.preparation.take(),
            Some(reason.to_owned()),
            &settings::current(),
            PathBuf::new(),
        );
    });
}

/// Carries on as if the check at the start of a join had found the certificate folder in order.
///
/// For the window checks: the connection is saved, this computer's coordinator stops, and the
/// join starts through the starter in place ([`use_starter`]).
#[cfg(any(test, feature = "test-support"))]
pub fn show_join_check_passed() {
    with_ctx(|ctx| {
        let number = ctx.preparation.take();
        ctx.join_checked(number, None, &settings::current(), PathBuf::new());
    });
}

/// Answers the folder dialog with `folder` as if the owner had chosen it (for the window
/// checks, which have no dialog).
#[cfg(any(test, feature = "test-support"))]
pub fn show_folder_chosen(folder: PathBuf) {
    with_ctx(|ctx| ctx.change_folder(Some(folder)));
}

/// Shows the saved choices again (after a restore replaced the settings and the certificates).
pub fn reload_choices() {
    with_ctx(|ctx| ctx.load_choices());
}

/// Makes `check` look at the certificate folder of every join of this window's page from now on
/// (for the window checks, which hold the preparation there).
#[cfg(any(test, feature = "test-support"))]
pub fn use_folder_check(check: FolderCheck) {
    with_ctx(|ctx| ctx.inner.borrow_mut().folder_check = check);
}

/// Stops the join, if one runs (the window is closing for good).
///
/// Does not change the settings, so the next start rejoins. A claim on the network is left to
/// finish: the quit waits for it ([`crate::gui::util::claims`]).
pub fn shutdown() {
    with_ctx(|ctx| {
        let mut inner = ctx.inner.borrow_mut();
        inner.waiting = None;
        if let Some(handle) = inner.handle.take() {
            handle.stop();
        }
    });
}

/// Runs `f` with the page's driver, if the page is wired.
fn with_ctx(f: impl FnOnce(&Rc<Ctx>)) {
    let ctx = CTX.with(|slot| slot.borrow().clone());
    if let Some(ctx) = ctx {
        f(&ctx);
    }
}

impl Ctx {
    // ---------------------------------------------------------------- the link

    /// The Paste button: reads the clipboard into the field.
    fn paste(&self) {
        // The clipboard is read on its own thread; this handler returns first.
        let started = clipboard_thread::read_text(&self.window, |window, result| match result {
            Ok(text) if !text.trim().is_empty() => {
                let text = text.trim().to_owned();
                window
                    .global::<WorkerModeState>()
                    .set_link_text(SharedString::from(text.as_str()));
                with_ctx(|ctx| ctx.link_edited(&text));
            }
            _ => Self::show_link(
                window,
                &LinkCheck::Problem(
                    "The clipboard has no text. Copy the link on the other coordinator first."
                        .to_owned(),
                ),
            ),
        });
        if let Err(e) = started {
            self.show_page_error(could_not_start(&e));
        }
    }

    /// Forgets the pasted link: the held code (wiped as it is dropped) and the field. Called
    /// when the code is spent and when the page is left.
    fn forget_link(&self) {
        self.inner.borrow_mut().link = None;
        let Some(window) = self.window.upgrade() else {
            return;
        };
        window
            .global::<WorkerModeState>()
            .set_link_text(SharedString::new());
        Self::show_link(&window, &LinkCheck::Empty);
    }

    /// The field changed: validates the text and shows who the link is for.
    fn link_edited(&self, text: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let check = check_link(text);
        Self::show_link(&window, &check);
        self.inner.borrow_mut().link = match check {
            LinkCheck::Worker(link) => Some(*link),
            LinkCheck::Empty | LinkCheck::Problem(_) => None,
        };
    }

    fn show_link(window: &AppWindow, check: &LinkCheck) {
        let state = window.global::<WorkerModeState>();
        match check {
            LinkCheck::Empty => {
                state.set_link_state(0);
                state.set_link_message(SharedString::new());
                state.set_link_coordinator(SharedString::new());
            }
            LinkCheck::Worker(link) => {
                state.set_link_state(1);
                state.set_link_message("link valid".into());
                state.set_link_coordinator(coordinator_label(link).into());
            }
            LinkCheck::Problem(text) => {
                state.set_link_state(2);
                state.set_link_message(text.as_str().into());
                state.set_link_coordinator(SharedString::new());
            }
        }
    }

    // ---------------------------------------------------------------- the clock

    /// Carries out the wish about this computer's coordinator once it is not busy, and starts
    /// the join that waited for the coordinator to stop.
    fn follow_wish(&self, window: &AppWindow) {
        let shell = window.global::<ShellState>();
        let (running, busy) = (shell.get_running(), shell.get_busy());
        let wish = self.inner.borrow().wish;
        let (press, rest) = local_step(wish, running, busy);
        self.inner.borrow_mut().wish = rest;
        if press {
            if wish == LocalWish::Stop {
                self.inner.borrow_mut().stop_pressed = true;
            }
            shell.invoke_stop_start();
        }
        // A Stop pressed on this look has not taken effect yet: the join waits for the next.
        let waiting = !press && self.inner.borrow().waiting.is_some();
        if join_may_start(waiting, rest, running, busy) {
            self.start_waiting_join(&window.global::<WorkerModeState>());
        }
    }

    /// The clock of the page that runs whichever page is shown: it only carries out a wish
    /// about this computer's coordinator (no status is read).
    fn clock(&self) {
        if self.inner.borrow().stopping {
            // A stop that was asked ends whichever page is shown.
            self.tick();
            return;
        }
        let idle = {
            let inner = self.inner.borrow();
            inner.wish == LocalWish::None && inner.waiting.is_none()
        };
        if idle {
            return;
        }
        if let Some(window) = self.window.upgrade() {
            self.follow_wish(&window);
        }
    }

    /// The page is shown (or a handler changed the join): shows what the join is doing.
    fn tick(&self) {
        self.show();
    }

    /// Finishes a stop that was asked once the join has ended: the page is free again and the
    /// coordinator of this computer starts. `true` while the stop is still going on.
    fn finish_stop(&self, state: &WorkerModeState<'_>) -> bool {
        let (stopping, finished) = {
            let inner = self.inner.borrow();
            (
                inner.stopping,
                inner
                    .handle
                    .as_ref()
                    .is_none_or(|handle| handle.is_finished()),
            )
        };
        match stop_step(stopping, finished) {
            StopStep::NotStopping => false,
            StopStep::Wait => {
                state.set_busy(true);
                state.set_phase(0);
                state.set_status_text("Stopping\u{2026}".into());
                state.set_status_right(SharedString::new());
                true
            }
            StopStep::Done => {
                {
                    let mut inner = self.inner.borrow_mut();
                    inner.handle = None;
                    inner.stopping = false;
                }
                state.set_busy(false);
                state.set_status_text(SharedString::new());
                self.run_here();
                true
            }
        }
    }

    /// Shows what the join is doing and the graphics card it renders on (named by the join
    /// itself, so no coordinator is needed). Called by the status feed while the page is shown
    /// and by every handler that changes the join.
    fn show(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        self.follow_wish(&window);
        let state = window.global::<WorkerModeState>();
        if self.finish_stop(&state) {
            return;
        }
        let status = self
            .inner
            .borrow()
            .handle
            .as_ref()
            .map(|handle| handle.status());
        let adapter = status.as_ref().map_or("", |s| s.adapter.as_str());
        state.set_hardware(hardware_text(adapter, state.get_max_threads()).into());
        let Some(status) = status else {
            state.set_phase(0);
            state.set_error(SharedString::new());
            if !state.get_busy() {
                state.set_status_text(SharedString::new());
            }
            state.set_status_right(SharedString::new());
            state.set_slot_chips(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
            return;
        };
        if status.phase == JoinPhase::Stopped {
            // It ended by itself (the certificate could not be used): the page shows why, with
            // the ways forward, and lets go of the join.
            self.inner.borrow_mut().handle = None;
            state.set_error(SharedString::new());
            state.set_page_error(status.error.as_str().into());
            state.set_phase(0);
            state.set_status_text(SharedString::new());
            state.set_slot_chips(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
            return;
        }
        let name = coordinator_name(&settings::current());
        state.set_phase(phase_code(status.phase));
        state.set_status_text(status_text(status.phase, &name).into());
        state.set_status_right(status_right(&status).into());
        state.set_error(status.error.as_str().into());
        state.set_slot_chips(ModelRc::new(VecModel::from(
            status
                .slots
                .iter()
                .enumerate()
                .map(|(i, phase)| SharedString::from(chip_text(i, *phase)))
                .collect::<Vec<_>>(),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The module doc says the page timer ticks every 500 ms. Fails when `TICK`
    /// changes without the sentence.
    #[test]
    fn the_page_timer_ticks_every_half_second() {
        assert_eq!(TICK, Duration::from_millis(500));
        assert!(
            include_str!("worker_mode.rs").contains("every 500 ms, `TICK`"),
            "the module doc names another interval"
        );
    }
}
