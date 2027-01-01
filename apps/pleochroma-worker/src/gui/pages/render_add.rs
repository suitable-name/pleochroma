//! The "Add a render computer" dialog of the Render computers page.
//!
//! It makes a one-time worker code (`issue_token(PeerRole::Worker, ..)`) and shows its link and
//! QR code. The link is a secret: it is held in a wiping string, shown with its code masked,
//! copied only with the clipboard-history exclusion (and cleared from the clipboard when the code
//! runs out, is cancelled or is used), and the code is cancelled when the dialog closes. What
//! happens to the code (countdown, claim, expiry, lost events, cancel, clipboard) is the shared
//! [`LiveCode`] of [`crate::gui::util::code_life`]; this file keeps the dialog's own screen and
//! the request for a code.

use crate::{
    blocks::thread_start::spawn_named,
    control::backend::{CoordinatorBackend, IssuedToken, PeerRole},
    gui::{
        app::{ActiveBackend, AppWindow, RenderState},
        qr,
        util::{
            clipboard_thread, clock_text,
            code_life::{
                LiveCode, Look, cancel_in_background, clipboard_line, report_in_window,
                show_in_banner,
            },
            mask_link,
            work::could_not_start,
        },
    },
};
use slint::{ComponentHandle, Image, SharedString};
use std::{cell::RefCell, sync::Arc, time::Duration};

/// The name of the helper thread that cancels a code.
const CANCEL_THREAD: &str = "render-add-cancel";

/// How long quitting waits for the cancel of the live code to be sent.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

thread_local! {
    /// The "Add a render computer" dialog's state.
    static ADD: RefCell<AddState> = const { RefCell::new(AddState::new()) };
}

/// The phases of `RenderState.add-phase`.
mod phase {
    /// A code is being made.
    pub const MAKING: i32 = 0;
    /// A code is on screen and waiting for the computer.
    pub const WAITING: i32 = 1;
    /// A computer used the code.
    pub const CONNECTED: i32 = 2;
    /// The code ran out.
    pub const EXPIRED: i32 = 3;
    /// No code could be made.
    pub const PROBLEM: i32 = 4;
}

/// What the "Add a render computer" dialog remembers between ticks.
struct AddState {
    open: bool,
    /// The number of the newest code request; older answers are cancelled on arrival.
    generation: u64,
    /// The code on screen, with its countdown, events and clipboard state.
    live: Option<LiveCode>,
}

impl AddState {
    const fn new() -> Self {
        Self {
            open: false,
            generation: 0,
            live: None,
        }
    }

    /// Starts a code request and returns its number; an older request's answer no longer fits.
    const fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    /// True when the answer to request `generation` is still wanted: the dialog is open and no
    /// newer request was made since.
    const fn accepts(&self, generation: u64) -> bool {
        self.open && self.generation == generation
    }

    /// Closes the dialog; every answer still on its way is stale from now on.
    const fn close(&mut self) {
        self.open = false;
        self.generation += 1;
    }

    /// Takes the live code, if any: the one to cancel or to forget.
    const fn release(&mut self) -> Option<LiveCode> {
        self.live.take()
    }
}

/// Wires the "Add a render computer" dialog.
pub(super) fn wire_add_dialog(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<RenderState>();
    state.set_add_open(false);
    state.on_add_requested({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            if let Some(window) = weak.upgrade() {
                add_open(&window, &backend);
            }
        }
    });
    state.on_add_close({
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                add_close(&window);
            }
        }
    });
    state.on_add_new_code({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            if let Some(window) = weak.upgrade() {
                add_new_code(&window, &backend);
            }
        }
    });
    state.on_add_copy({
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                add_copy(&window);
            }
        }
    });
}

/// The dialog's part of quitting the program.
///
/// Cancels the live code on the coordinator that issued it (waiting a moment for the cancel to
/// be sent) and clears the clipboard if it still holds the copied link. Call it on the
/// user-interface thread before the program ends.
pub fn shutdown() {
    if let Some(live) = ADD.with(|cell| cell.borrow_mut().release()) {
        live.cancel_before_quit(SHUTDOWN_WAIT);
    }
}

/// Opens the dialog and asks for a worker code.
fn add_open(window: &AppWindow, backend: &ActiveBackend) {
    add_release(window);
    ADD.with(|cell| cell.borrow_mut().open = true);
    let state = window.global::<RenderState>();
    state.set_add_notice(SharedString::new());
    state.set_add_copied(false);
    state.set_add_open(true);
    add_request(window, backend);
}

/// Closes the dialog: the code is cancelled and its link leaves the screen and the clipboard.
fn add_close(window: &AppWindow) {
    add_release(window);
    ADD.with(|cell| cell.borrow_mut().close());
    window.global::<RenderState>().set_add_open(false);
    clear_code_view(window);
}

/// "Show a new code", "Try again" and "Add another": a fresh code.
fn add_new_code(window: &AppWindow, backend: &ActiveBackend) {
    add_release(window);
    window
        .global::<RenderState>()
        .set_add_notice(SharedString::new());
    add_request(window, backend);
}

/// The base name a new render computer is asked for. The coordinator numbers a name that is
/// already in use ("Render computer 2", the lowest unused number), so the window sends the
/// base only and shows the name the coordinator answers (`IssuedToken::name`); numbering here
/// as well would give "Render computer 2 2".
const DEFAULT_COMPUTER_NAME: &str = "Render computer";

/// Asks the coordinator for a worker code on a helper thread and shows "Making a code…".
fn add_request(window: &AppWindow, backend: &ActiveBackend) {
    let generation = ADD.with(|cell| cell.borrow_mut().next_generation());
    let state = window.global::<RenderState>();
    state.set_add_phase(phase::MAKING);
    clear_code_view(window);
    let worker = backend.clone();
    let weak = window.as_weak();
    let spawned = spawn_named("render-add-code", move || {
        // The coordinator that was shown when the code was asked for is the one that makes
        // it and the one that cancels it, whatever is shown when the answer arrives.
        let issuing = worker.get();
        let result = issuing.issue_token(PeerRole::Worker, DEFAULT_COMPUTER_NAME);
        let _ = weak.upgrade_in_event_loop(move |window| {
            add_issued(&window, &worker, issuing, generation, result);
        });
    });
    if let Err(e) = spawned {
        tracing::warn!("the render computers page could not start its code request: {e}");
        add_problem(
            window,
            backend,
            "The code could not be requested. Try again.",
        );
    }
}

/// A code was made (or not) by `issuing` for the request numbered `generation`.
fn add_issued(
    window: &AppWindow,
    backend: &ActiveBackend,
    issuing: Arc<dyn CoordinatorBackend>,
    generation: u64,
    result: Result<IssuedToken, String>,
) {
    let current = ADD.with(|cell| cell.borrow().accepts(generation));
    match (current, result) {
        (true, Ok(issued)) => add_show(window, backend, issuing, issued),
        (true, Err(error)) => add_problem(window, backend, &error),
        // A code nobody asked for any more: it must not stay valid.
        (false, Ok(issued)) => cancel_in_background(&issuing, issued.id, CANCEL_THREAD),
        (false, Err(_)) => {}
    }
}

/// Shows a code that was just made.
fn add_show(
    window: &AppWindow,
    backend: &ActiveBackend,
    issuing: Arc<dyn CoordinatorBackend>,
    issued: IssuedToken,
) {
    let (live, name) = LiveCode::new(issuing, issued);
    let remaining = live.countdown().left();
    let Some(image) = qr::image(live.link()) else {
        live.cancel(CANCEL_THREAD);
        add_problem(
            window,
            backend,
            "The pairing code is too long to draw. Try again.",
        );
        return;
    };
    let state = window.global::<RenderState>();
    state.set_add_qr(image);
    // The name the coordinator gave, never one numbered here.
    state.set_add_name(SharedString::from(name));
    state.set_add_link_shown(SharedString::from(mask_link(live.link())));
    state.set_add_fraction(1.0);
    state.set_add_remaining(SharedString::from(clock_text(remaining)));
    state.set_add_copied(false);
    state.set_add_clipboard_line(SharedString::from(clipboard_line(false, false)));
    state.set_add_notice(SharedString::new());
    state.set_add_phase(phase::WAITING);
    ADD.with(|cell| cell.borrow_mut().live = Some(live));
}

/// Shows why no code could be made.
fn add_problem(window: &AppWindow, backend: &ActiveBackend, error: &str) {
    let running = backend.get().status().state.is_running();
    let error = error.trim();
    let text = if !running {
        "The coordinator is not running. Start it, then try again."
    } else if error.is_empty() {
        "Something went wrong. Try again."
    } else {
        error
    };
    let state = window.global::<RenderState>();
    clear_code_view(window);
    state.set_add_notice(SharedString::from(text));
    state.set_add_phase(phase::PROBLEM);
}

/// Takes the code off the screen.
fn clear_code_view(window: &AppWindow) {
    let state = window.global::<RenderState>();
    state.set_add_qr(Image::default());
    state.set_add_link_shown(SharedString::new());
    state.set_add_copied(false);
    state.set_add_clipboard_line(SharedString::new());
}

/// Cancels the live code, if any, and clears the clipboard if it still holds its link. The user
/// asked for this (closing the dialog, a new code, opening it again), so a coordinator that
/// refuses the cancel is told to the window: see [`add_cancel_failed`].
fn add_release(window: &AppWindow) {
    if let Some(live) = ADD.with(|cell| cell.borrow_mut().release()) {
        live.cancel_reporting(
            CANCEL_THREAD,
            report_in_window(window.as_weak(), add_cancel_failed),
        );
    }
}

/// Shows why the cancel the user started failed: in the dialog's status line while the dialog
/// is open, else in the window's banner, where the dialog was.
fn add_cancel_failed(window: &AppWindow, text: &str) {
    if ADD.with(|cell| cell.borrow().open) {
        window
            .global::<RenderState>()
            .set_add_notice(SharedString::from(text));
    } else {
        show_in_banner(window, text);
    }
}

/// One look at the live code, once a second while the page is shown: its events, the clock.
pub(super) fn add_tick(window: &AppWindow) {
    if !ADD.with(|cell| cell.borrow().open) {
        return;
    }
    let look = ADD.with(|cell| cell.borrow().live.as_ref().map(LiveCode::look));
    let state = window.global::<RenderState>();
    match look {
        Some(Look::Claimed(claim)) => add_claimed(window, &claim.address),
        Some(Look::Ended) => add_expire(window),
        Some(Look::Running(left)) if state.get_add_phase() == phase::WAITING => {
            let fraction = ADD.with(|cell| {
                cell.borrow()
                    .live
                    .as_ref()
                    .map_or(0.0, |live| live.countdown().fraction(left))
            });
            state.set_add_fraction(fraction);
            state.set_add_remaining(SharedString::from(clock_text(left)));
        }
        Some(Look::Running(_)) | None => {}
    }
}

/// The live code was used from `address`.
fn add_claimed(window: &AppWindow, address: &str) {
    let Some(live) = ADD.with(|cell| cell.borrow_mut().release()) else {
        // A claim with no live code: not ours to show.
        return;
    };
    live.release_claimed();
    let state = window.global::<RenderState>();
    clear_code_view(window);
    state.set_add_from(SharedString::from(address));
    state.set_add_phase(phase::CONNECTED);
}

/// The live code ran out.
fn add_expire(window: &AppWindow) {
    let state = window.global::<RenderState>();
    // The sentence "The clipboard was cleared." is true only if a copy was taken back.
    let had_copy = ADD
        .with(|cell| cell.borrow_mut().release())
        .is_some_and(|mut live| {
            let had = live.expire();
            live.cancel(CANCEL_THREAD);
            had
        });
    clear_code_view(window);
    state.set_add_clipboard_line(SharedString::from(clipboard_line(true, had_copy)));
    state.set_add_phase(phase::EXPIRED);
}

/// Records whether the live code's link is on the clipboard because of this dialog.
fn set_copied(copied: bool) {
    ADD.with(|cell| {
        if let Some(live) = cell.borrow_mut().live.as_mut() {
            live.mark_copied(copied);
        }
    });
}

/// Copies the link of the live code with the platform's clipboard-history exclusion.
///
/// The clipboard is used on the clipboard thread; the handler returns first and the notice
/// appears when the copy has happened.
fn add_copy(window: &AppWindow) {
    let Some(link) = ADD.with(|cell| cell.borrow().live.as_ref().and_then(LiveCode::copy_source))
    else {
        return;
    };
    // Marked before the copy happens, so a close in between still clears the clipboard.
    set_copied(true);
    let started = clipboard_thread::copy_secret(&window.as_weak(), link, |window, result| {
        let state = window.global::<RenderState>();
        match result {
            Ok(()) => {
                state.set_add_copied(true);
                state.set_add_notice(SharedString::new());
            }
            Err(error) => {
                set_copied(false);
                state.set_add_notice(SharedString::from(error.to_string()));
            }
        }
    });
    if let Err(e) = started {
        set_copied(false);
        window
            .global::<RenderState>()
            .set_add_notice(SharedString::from(could_not_start(&e)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{control::backend::CoordinatorState, test_support::gui::FakeBackend};

    /// The coordinator numbers a name in use; the window asks with a base that ends in no number.
    #[test]
    fn the_requested_name_is_a_base_the_coordinator_can_number() {
        assert!(!DEFAULT_COMPUTER_NAME.ends_with(|c: char| c.is_ascii_digit()));
        assert_eq!(DEFAULT_COMPUTER_NAME, "Render computer");
    }

    /// An answer is accepted only for the newest request of an open dialog. Fails if the
    /// generation is not bumped by a request or by closing, or if a closed dialog accepts.
    #[test]
    fn only_the_newest_request_of_an_open_dialog_is_accepted() {
        let mut add = AddState::new();
        add.open = true;
        let first = add.next_generation();
        assert!(add.accepts(first));
        let second = add.next_generation();
        assert!(!add.accepts(first), "an older answer was accepted");
        assert!(add.accepts(second));
        add.close();
        assert!(!add.accepts(second), "the closed dialog accepted an answer");
        assert!(!add.open);
    }

    /// The code to cancel is the one on screen, once. Fails if release leaves the code
    /// in place (a second cancel) or names another code.
    #[test]
    fn the_cancel_target_is_the_live_code_and_only_once() {
        let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
        let backend: Arc<dyn CoordinatorBackend> = fake;
        let issued = backend
            .issue_token(PeerRole::Worker, DEFAULT_COMPUTER_NAME)
            .expect("issued");
        let (live, _) = LiveCode::new(backend, issued);
        let mut add = AddState::new();
        add.live = Some(live);
        let taken = add.release().expect("the live code");
        assert_eq!(taken.id().0, 1);
        assert!(add.release().is_none());
        assert!(AddState::new().release().is_none());
    }
}
