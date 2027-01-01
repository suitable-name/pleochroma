//! The pairing dialog's driver: makes a one-time code, shows it, waits for the claim.
//!
//! The Slint side (`ui/pair_dialog.slint`, `PairState`) only draws. The decisions (which
//! answer is current, when a code is cancelled, refreshed, paused or given up) are made by the
//! pure state machine in `pair/machine.rs`; this file turns what happens into events, runs the
//! actions the machine returns and keeps the secrets:
//!
//! - **The code shows at once** with a default name ("Phone 1"). The name the owner types on
//!   the paired screen is applied to the device afterwards (`rename`), it is never part of the
//!   code, so the code does not change while the camera is aimed at it.
//! - **Cancel on close.** Closing the dialog, switching tabs, refreshing, pairing and quitting
//!   the program all cancel the code that was live, so no earlier code stays valid. The cancel
//!   goes to the coordinator that issued the code, never to the one that is shown when the
//!   answer arrives (see [`shutdown`] for the quit).
//! - **Refresh only while the dialog has the focus**, and at most five times in a row; then
//!   the dialog says "Code paused" and waits for a click. A code that runs out while the
//!   window is in the background shows "Code expired" and is replaced when the owner returns.
//! - **The phone tab never offers Copy.** The computer tab copies the link with the
//!   clipboard-history exclusion of the platform, and clears the clipboard when the code
//!   expires, is cancelled or is used, if it still holds that link.
//! - **Paired from <address>.** The claim carries only the code, never a name, so the screen
//!   shows the address that claimed it and keeps "Not my device — remove access" one click
//!   away (`revoke`).
//! - **An answer names its target.** Every answer of a helper thread carries the device (or
//!   the code) and the coordinator it was asked about; it is shown only while that is still
//!   what the dialog shows, and dropped otherwise.
//! - **Nothing slow runs on the UI thread.** The device list, the coordinator's name, the
//!   adapter scan and the pending codes are read on helper threads and come back as messages.
//!
//! A token or a pairing link is never logged, never put in a window title and never has a
//! `Debug` output here: no type in this file derives `Debug`, the link is held in a wiping
//! string, and the computer tab shows the link with its code masked.
//!
//! What is wiped, and what is not. Wiped when it is no longer needed: the code and the link
//! of the answer (`IssuedToken` wipes both on drop; `take_secrets` hands them over and the
//! code is wiped at once) and the link this dialog keeps while the code is live (`LiveCode`).
//!
//! `LiveCode` asks the clipboard thread to clear a copied link. The thread's
//! `ClipboardHolder` compares the current clipboard text with the retained secret
//! and clears the system clipboard only on a match. See `gui::util::clipboard` for
//! how both buffers are wiped.
//!
//! The dialog cannot wipe the QR picture (a Slint image: replacing it frees the
//! pixels without zeroing them) or the copies the serializer makes on the way in
//! (the wire and `serde` buffers). Clearing the system clipboard does not wipe its memory.

mod answers;
mod code;
mod helpers;
mod machine;

use crate::{
    blocks::thread_start::spawn_named,
    control::backend::{CoordinatorBackend, CoordinatorState, IssuedToken, PeerRole, TokenId},
    gui::{
        app::{ActiveBackend, AppWindow, PairState},
        util::{
            clock_text,
            code_life::{self, LiveCode, Look, verdict},
        },
    },
};
use helpers::{
    active_from, free_name, link_addresses_with, no_network, show_problem, stop_showing, stopped_by,
};
pub use helpers::{certificate_text, validity_text};
use machine::{Action, Event, Stage, State, step};
use pleochroma_net::{admin::status::PendingToken, netinfo::LanAddress};
use slint::{ComponentHandle, Image, SharedString, Timer, TimerMode};
use std::{
    cell::RefCell,
    rc::{Rc, Weak as RcWeak},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};

/// How often the dialog looks at the clock, the events and the answers of its helper threads.
const TICK: Duration = Duration::from_millis(250);

/// How long quitting waits for the cancel of the live code to reach the coordinator.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// The phases of `PairState.phase`.
mod phase {
    /// A code is being made.
    pub const MAKING: i32 = 0;
    /// A code is on screen and waiting for the device.
    pub const WAITING: i32 = 1;
    /// A device claimed the code.
    pub const PAIRED: i32 = 2;
    /// The code ran out while the window was in the background.
    pub const EXPIRED: i32 = 3;
    /// Five automatic refreshes passed; a click shows a new code.
    pub const PAUSED: i32 = 4;
    /// No code could be made.
    pub const PROBLEM: i32 = 5;
}

/// A code that was made, with the address chips its helper thread worked out.
struct Made {
    issued: IssuedToken,
    chips: Vec<String>,
}

/// Why no code could be made, with what the problem text needs to name the cause.
struct Failed {
    error: String,
    state: CoordinatorState,
    no_network: bool,
}

impl Failed {
    /// A failure with only a text (the coordinator is taken to be running).
    fn text(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            state: CoordinatorState::Running,
            no_network: false,
        }
    }
}

/// The answer of a helper thread to the dialog. Each names the coordinator it was asked of
/// and, where it is about one device, that device.
enum Msg {
    /// A code was made (or not) for the request numbered `generation`.
    Issued {
        generation: u64,
        backend: Arc<dyn CoordinatorBackend>,
        result: Result<Made, Failed>,
    },
    /// The answer to "Not my device — remove access" for `fingerprint`.
    Revoked {
        fingerprint: String,
        backend: Arc<dyn CoordinatorBackend>,
        result: Result<(), String>,
    },
    /// The answer to a rename of `fingerprint`.
    Renamed {
        fingerprint: String,
        backend: Arc<dyn CoordinatorBackend>,
        result: Result<(), String>,
    },
    /// The codes the coordinator still lists as waiting (`None`: could not be asked).
    Pending {
        backend: Arc<dyn CoordinatorBackend>,
        pending: Option<Vec<PendingToken>>,
    },
    /// The coordinator's name (empty: could not be asked).
    Named {
        backend: Arc<dyn CoordinatorBackend>,
        name: String,
    },
    /// The coordinator refused the cancel of a code the user ended: the sentence for the
    /// dialog's status line ([`code_life::cancel_failure_text`]).
    CancelFailed { text: String },
}

/// What the dialog remembers between ticks. The decisions are in `machine`.
struct Session {
    machine: State,
    /// The live code: the one [`LiveCode`] of the three code dialogs (its link is wiped, the
    /// cancel goes to the coordinator that issued it, its events say what became of it, and
    /// its copy flag says whether this dialog put the link on the clipboard).
    live: Option<LiveCode>,
    /// The name the device gets until the owner types another.
    live_name: String,
    /// The device that claimed the code (64 hex characters).
    fingerprint: Option<String>,
    /// The name last applied to the paired device.
    applied_name: String,
    removed: bool,
    /// A remove request is on its way; a second click waits for its answer.
    removing: bool,
}

/// What the events since the last look say about the live code `id`.
struct Reading {
    id: TokenId,
    /// Its fate by `verdict`.
    look: Look,
    /// The coordinator stopped (the one thing `verdict` does not cover).
    stopped: Option<CoordinatorState>,
    /// Events were lost: the list of waiting codes decides (`ask_pending`).
    lagged: bool,
}

/// What the actions of one event need besides the machine's state.
#[derive(Default)]
struct Run {
    /// The code that just arrived and the coordinator that made it.
    made: Option<(Arc<dyn CoordinatorBackend>, Made)>,
    /// The problem to show.
    problem: Option<Failed>,
    /// The device that claimed the code and the address it came from.
    claim: Option<(String, String)>,
}

struct Ctx {
    window: slint::Weak<AppWindow>,
    backend: ActiveBackend,
    state: RefCell<Session>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    timer: Timer,
}

thread_local! {
    /// The dialog's driver, for [`shutdown`] (the user-interface thread only).
    static ACTIVE: RefCell<Option<RcWeak<Ctx>>> = const { RefCell::new(None) };
}

/// Connects the dialog to the coordinator behind `backend`.
///
/// `PairState.open-requested(tab)` opens the dialog on a tab (0 phone, 1 another computer);
/// the top bar's "Connect a phone" button and the end of the wizard call it.
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    let ctx = Ctx::new(window.as_weak(), backend);
    ACTIVE.with(|slot| *slot.borrow_mut() = Some(Rc::downgrade(&ctx)));

    let me: RcWeak<Ctx> = Rc::downgrade(&ctx);
    ctx.timer.start(TimerMode::Repeated, TICK, move || {
        if let Some(ctx) = me.upgrade() {
            ctx.tick();
        }
    });

    let pair = window.global::<PairState>();
    pair.set_open(false);
    pair.on_open_requested({
        let ctx = Rc::clone(&ctx);
        move |tab| ctx.open(tab)
    });
    pair.on_close_requested({
        let ctx = Rc::clone(&ctx);
        move || ctx.close()
    });
    pair.on_mode_selected({
        let ctx = Rc::clone(&ctx);
        move |tab| ctx.switch_mode(tab)
    });
    pair.on_new_code({
        let ctx = Rc::clone(&ctx);
        move || ctx.new_code()
    });
    pair.on_copy_link({
        let ctx = Rc::clone(&ctx);
        move || ctx.copy_link()
    });
    pair.on_name_edited({
        let ctx = Rc::clone(&ctx);
        move |name| ctx.commit_name(name.as_str())
    });
    pair.on_remove_device({
        let ctx = Rc::clone(&ctx);
        move || ctx.remove_device()
    });
    pair.on_connect_another({
        let ctx = Rc::clone(&ctx);
        move || ctx.connect_another()
    });
}

/// The dialog's part of quitting the program.
///
/// Cancels the live code on the coordinator that issued it (waiting a moment for the cancel to
/// be sent) and clears the clipboard if it still holds the copied link. Call it on the user-interface thread before the program ends.
pub fn shutdown() {
    let ctx = ACTIVE.with(|slot| slot.borrow().as_ref().and_then(RcWeak::upgrade));
    if let Some(ctx) = ctx {
        ctx.shutdown();
    }
}

/// Records whether the live code's link is on the clipboard because of this dialog.
fn set_copied(copied: bool) {
    let ctx = ACTIVE.with(|slot| slot.borrow().as_ref().and_then(RcWeak::upgrade));
    if let Some(ctx) = ctx
        && let Some(live) = ctx.state.borrow_mut().live.as_mut()
    {
        live.mark_copied(copied);
    }
}

/// Cancels code `id` on `backend` from a helper thread; the caller does not wait.
fn cancel_in_background(backend: &Arc<dyn CoordinatorBackend>, id: TokenId) {
    code_life::cancel_in_background(backend, id, "pair-cancel-code");
}

/// Cancels code `id` on `backend` and waits up to `wait` for it to be sent. Whether it was.
fn cancel_and_wait(backend: &Arc<dyn CoordinatorBackend>, id: TokenId, wait: Duration) -> bool {
    let (done, finished) = mpsc::channel();
    let backend = Arc::clone(backend);
    let started = spawn_named("pair-cancel-code-at-quit", move || {
        let _ = done.send(backend.cancel_token(id));
    });
    started.is_ok() && finished.recv_timeout(wait) == Ok(Ok(()))
}

/// The name a new device gets until the owner types another: the lowest number of "Phone n"
/// or "Computer n" that no device on the list carries yet. Reads the status: helper thread only.
fn default_name(backend: &dyn CoordinatorBackend, mode: i32) -> String {
    let status = backend.status();
    let names: Vec<&str> = status.devices.iter().map(|d| d.name.as_str()).collect();
    free_name(if mode == 1 { "Computer" } else { "Phone" }, &names)
}

/// Makes a code on `backend` (a helper thread's job): the default name, the code, and the
/// address chips, or the cause when it failed.
fn make_code(backend: &dyn CoordinatorBackend, mode: i32, local: bool) -> Result<Made, Failed> {
    make_code_with(backend, mode, local, pleochroma_net::netinfo::lan_ipv4)
}

/// [`make_code`] with the scan of this computer's adapters given.
fn make_code_with(
    backend: &dyn CoordinatorBackend,
    mode: i32,
    local: bool,
    scan: impl FnOnce() -> Vec<LanAddress>,
) -> Result<Made, Failed> {
    let name = default_name(backend, mode);
    match backend.issue_token(PeerRole::Viewer, &name) {
        Ok(issued) => {
            let chips = link_addresses_with(&issued.link, local, scan);
            Ok(Made { issued, chips })
        }
        Err(error) => Err(Failed {
            error,
            state: backend.status().state,
            // This computer's network is only checked when the coordinator runs here.
            no_network: no_network(local, scan),
        }),
    }
}

impl Ctx {
    /// A driver for the window `window`, with its timer not yet started.
    fn new(window: slint::Weak<AppWindow>, backend: &ActiveBackend) -> Rc<Self> {
        let (tx, rx) = mpsc::channel();
        Rc::new(Self {
            window,
            backend: backend.clone(),
            state: RefCell::new(Session {
                machine: State::closed(),
                live: None,
                live_name: String::new(),
                fingerprint: None,
                applied_name: String::new(),
                removed: false,
                removing: false,
            }),
            tx,
            rx,
            timer: Timer::default(),
        })
    }

    // ---------------------------------------------------------------- the machine

    /// Gives `event` to the machine and returns the actions it asks for.
    fn feed(&self, event: Event) -> Vec<Action> {
        let mut s = self.state.borrow_mut();
        let (next, actions) = step(s.machine.clone(), event);
        s.machine = next;
        actions
    }

    /// Gives `event` to the machine and carries out its actions.
    fn feed_run(&self, win: Option<&AppWindow>, event: Event, mut run: Run) {
        let actions = self.feed(event);
        for action in &actions {
            self.perform(win, action, &mut run);
        }
    }

    fn perform(&self, win: Option<&AppWindow>, action: &Action, run: &mut Run) {
        match action {
            Action::ReleaseCode => self.release_code(false),
            Action::CancelCode => self.release_code(true),
            Action::RequestCode { generation } => self.request_code(win, *generation),
            Action::ShowCode => match (win, run.made.take()) {
                (Some(win), Some((backend, made))) => self.show_code(win, backend, made),
                (_, Some((backend, made))) => cancel_in_background(&backend, made.issued.id),
                _ => {}
            },
            Action::CancelLate => {
                if let Some((backend, made)) = run.made.take() {
                    cancel_in_background(&backend, made.issued.id);
                }
            }
            Action::ShowProblem => {
                if let (Some(win), Some(failed)) = (win, run.problem.take()) {
                    show_problem(win, &failed);
                }
            }
            Action::ClearClipboard => self.clear_clipboard(),
            Action::ShowPaired => {
                if let (Some(win), Some((fingerprint, address))) = (win, run.claim.take()) {
                    self.show_paired(win, &fingerprint, &address);
                }
            }
            Action::ShowExpired => stop_showing(win, phase::EXPIRED),
            Action::ShowPaused => stop_showing(win, phase::PAUSED),
            Action::CloseDialog => self.hide(win),
            Action::ReleaseAtQuit => {
                let live = self.state.borrow_mut().live.take();
                if let Some(mut live) = live {
                    live.clear_clipboard_and_wait(SHUTDOWN_WAIT);
                    let (backend, id) = live.cancel_target();
                    cancel_and_wait(&backend, id, SHUTDOWN_WAIT);
                }
            }
        }
    }

    // ---------------------------------------------------------------- opening and closing

    fn open(&self, tab: i32) {
        let Some(win) = self.window.upgrade() else {
            return;
        };
        // Two overlays never stack: the tray or a timer must not open a live code under
        // "Add a coordinator", the wizard or a confirmation.
        if crate::gui::add_coordinator::other_overlay_open(&win) {
            return;
        }
        let mode = tab.clamp(0, 1);
        {
            let mut s = self.state.borrow_mut();
            s.fingerprint = None;
            s.applied_name.clear();
            s.removed = false;
            s.removing = false;
        }
        let st = win.global::<PairState>();
        st.set_mode(mode);
        st.set_coordinator_name(SharedString::new());
        st.set_removed(false);
        st.set_notice(SharedString::new());
        st.set_copied(false);
        st.set_open(true);
        self.ask_name();
        self.feed_run(Some(&win), Event::Open { mode }, Run::default());
    }

    fn close(&self) {
        let Some(win) = self.window.upgrade() else {
            return;
        };
        let st = win.global::<PairState>();
        if st.get_phase() == phase::PAIRED {
            self.commit_name(st.get_device_name().as_str());
        }
        self.feed_run(Some(&win), Event::Close, Run::default());
    }

    /// Hides the dialog and forgets the device it showed.
    fn hide(&self, win: Option<&AppWindow>) {
        {
            let mut s = self.state.borrow_mut();
            s.fingerprint = None;
        }
        if let Some(win) = win {
            let st = win.global::<PairState>();
            st.set_open(false);
            st.set_qr(Image::default());
            st.set_link_shown(SharedString::new());
            st.set_copied(false);
        }
    }

    /// Quitting: the live code is cancelled where it was issued, the clipboard is cleared.
    fn shutdown(&self) {
        self.feed_run(None, Event::Quit, Run::default());
    }

    fn switch_mode(&self, tab: i32) {
        let Some(win) = self.window.upgrade() else {
            return;
        };
        let tab = tab.clamp(0, 1);
        if self.state.borrow().machine.mode != tab {
            win.global::<PairState>().set_mode(tab);
        }
        self.feed_run(Some(&win), Event::SwitchMode(tab), Run::default());
    }

    /// A click on "Show a new code" or "Try again": a fresh code and a fresh count.
    fn new_code(&self) {
        self.feed_run(
            self.window.upgrade().as_ref(),
            Event::NewCode,
            Run::default(),
        );
    }

    /// "Connect another" on the paired screen: the name is applied, then a new code shows.
    fn connect_another(&self) {
        let Some(win) = self.window.upgrade() else {
            return;
        };
        let st = win.global::<PairState>();
        self.commit_name(st.get_device_name().as_str());
        {
            let mut s = self.state.borrow_mut();
            s.fingerprint = None;
            s.removed = false;
            s.removing = false;
        }
        st.set_removed(false);
        st.set_notice(SharedString::new());
        self.new_code();
    }

    // ---------------------------------------------------------------- the clock
    // (the code half of the driver is in `pair/code.rs`)

    fn tick(&self) {
        self.drain_messages();
        let Some(win) = self.window.upgrade() else {
            return;
        };
        if !self.state.borrow().machine.open {
            return;
        }
        self.drain_events(&win);
        let st = win.global::<PairState>();
        let left = self.state.borrow().live.as_ref().map(|live| {
            let count = live.countdown();
            let remaining = count.left();
            (remaining, count.fraction(remaining))
        });
        let ran_out = left.is_none_or(|(remaining, _)| remaining.is_zero());
        if let Some((remaining, fraction)) =
            left.filter(|_| self.state.borrow().machine.stage == Stage::Waiting && !ran_out)
        {
            st.set_fraction(fraction);
            st.set_remaining_text(SharedString::from(clock_text(remaining)));
        }
        let focused = window_is_active(&win);
        self.feed_run(Some(&win), Event::Tick { ran_out, focused }, Run::default());
    }

    /// What the live code's events since the last look say about it, or `None` with no live
    /// code. The code's fate is `verdict`'s: used (by its id; the role is the code's), ended by
    /// an event or by the clock. The list of waiting codes after lost events is read on a
    /// helper thread (`ask_pending`), so it is not asked here.
    fn read_events(&self) -> Option<Reading> {
        let s = self.state.borrow();
        let live = s.live.as_ref()?;
        let (events, lagged) = live.take_events();
        let stopped = stopped_by(&events);
        let id = live.id();
        let look = verdict(id, events, false, Vec::new, live.countdown().left());
        Some(Reading {
            id,
            look,
            stopped,
            lagged,
        })
    }

    fn drain_events(&self, win: &AppWindow) {
        let win = Some(win);
        let Some(Reading {
            id,
            look,
            stopped,
            lagged,
        }) = self.read_events()
        else {
            return;
        };
        match look {
            Look::Claimed(claim) => {
                let run = Run {
                    claim: Some((claim.fingerprint, claim.address)),
                    ..Run::default()
                };
                self.feed_run(win, Event::Claimed, run);
                return;
            }
            Look::Ended => {
                let focused = is_focused(win);
                self.feed_run(win, Event::CodeEnded { id, focused }, Run::default());
            }
            Look::Running(_) => {}
        }
        if let Some(state) = stopped {
            let run = Run {
                problem: Some(Failed {
                    error: String::new(),
                    state,
                    no_network: false,
                }),
                ..Run::default()
            };
            self.feed_run(win, Event::CoordinatorStopped, run);
        }
        if lagged {
            // Events were lost, so the code's end may have been one of them: ask the
            // coordinator (on a helper thread) whether it is still waiting to be used; the
            // answer is judged by `verdict` too (`on_pending`).
            self.ask_pending();
        }
    }
}

// -------------------------------------------------------------------- what the screen shows

/// Whether the window has the focus (a missing window has not).
fn is_focused(win: Option<&AppWindow>) -> bool {
    win.is_some_and(window_is_active)
}

/// Whether the operating system gives `win` the keyboard focus.
///
/// The window itself is asked: no control inside it stands in for it, so Tab to a button or a
/// click into a field does not count as the window losing the focus. A backend without an operating system window (the
/// testing backend) counts as active.
#[must_use]
pub fn window_is_active(win: &AppWindow) -> bool {
    use slint::winit_030::WinitWindowAccessor;
    active_from(
        win.window()
            .with_winit_window(slint::winit_030::winit::window::Window::has_focus),
    )
}

#[cfg(test)]
mod tests;
