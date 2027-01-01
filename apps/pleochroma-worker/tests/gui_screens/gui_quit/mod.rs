//! Window check of the quit sequence (`gui::app::session_end::shut_down`, which the window runs
//! after its event loop ends). It runs in the `gui_screens` harness (`cargo test -p
//! pleochroma-worker --test gui_screens -- quit_`).

use super::gui_parts::{Check, expect, thread_names, until, window};
use pleochroma_worker::{
    control::backend::CoordinatorState,
    gui::{
        app::{
            ActiveBackend, PairState, RenderState, SettingsState, session_end,
            tray_wire::{CloseEnv, install_close_handler_with},
            wire_pages,
        },
        local::LocalBackend,
        pages::{pair, render, settings},
        util::write_queue::WindowWrites,
    },
    platform::tray::TrayReach,
    test_support::gui::FakeBackend,
};
use slint::{ComponentHandle, platform::WindowEvent};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
    thread,
    time::Duration,
};
use uiprobe::prelude::*;

/// Every check, in the order it runs.
pub const CHECKS: [Check; 4] = [
    (
        "quit_cancels_the_live_codes_of_the_add_computer_and_access_dialogs",
        quit_cancels_the_other_codes,
    ),
    (
        "quit_cancels_the_live_pairing_code_at_the_coordinator_that_issued_it",
        quit_cancels_the_live_code,
    ),
    (
        "quit_first_close_to_the_tray_returns_before_the_note_marker_is_written",
        close_returns_before_the_marker_is_written,
    ),
    (
        "quit_joins_the_window_owned_render_page_helper",
        quit_joins_the_render_page_helper,
    ),
];

/// Quitting with a pairing code live cancels it on the coordinator that issued it, and the cancel
/// has been sent when the quit sequence returns. The window wires the real pairing page to a
/// fake coordinator; the sequence is the one the program runs after its event loop. Fails if
/// the sequence stops cancelling the live code.
fn quit_cancels_the_live_code() -> Result<(), Finding> {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    backend.set_code_lifetime(180);
    let window = window(0)?;
    let active = ActiveBackend::new(Arc::clone(&backend) as _);
    pair::wire(&window, &active);
    let state = window.global::<PairState>();
    state.invoke_open_requested(0);
    until("the pairing dialog waits for the phone", || {
        state.get_phase() == 1
    })?;
    let cancelled = |backend: &FakeBackend| {
        backend
            .calls()
            .iter()
            .any(|call| call.starts_with("cancel_token:"))
    };
    if cancelled(&backend) {
        return Err(Finding::simple(
            "quit",
            "the code was cancelled before the program quit".to_owned(),
        ));
    }
    session_end::shut_down(None, &LocalBackend::new(), active.writes());
    if cancelled(&backend) {
        Ok(())
    } else {
        Err(Finding::simple(
            "quit",
            "quitting did not cancel the live pairing code on its coordinator".to_owned(),
        ))
    }
}

/// The Add a render computer dialog and the Settings access code dialog hold a code of their
/// own: quitting with both live cancels each on the coordinator that issued it, and the cancel
/// has been sent when the quit sequence returns. Fails if the sequence leaves either dialog's
/// code alive.
fn quit_cancels_the_other_codes() -> Result<(), Finding> {
    let adding = Arc::new(FakeBackend::new(CoordinatorState::Running));
    adding.set_code_lifetime(180);
    let access = Arc::new(FakeBackend::new(CoordinatorState::Running));
    access.set_code_lifetime(180);
    let render_window = window(2)?;
    render::wire(
        &render_window,
        &ActiveBackend::new(Arc::clone(&adding) as _),
    );
    let add = render_window.global::<RenderState>();
    add.invoke_add_requested();
    until("the Add dialog waits for the computer", || {
        add.get_add_phase() == 1
    })?;
    let settings_window = window(5)?;
    settings::wire(
        &settings_window,
        &ActiveBackend::new(Arc::clone(&access) as _),
    );
    let page = settings_window.global::<SettingsState>();
    page.invoke_create_code(0, "".into());
    until("the access code dialog opens", || page.get_dialog() == 4)?;
    let cancelled = |backend: &FakeBackend| {
        backend
            .calls()
            .iter()
            .any(|call| call.starts_with("cancel_token:"))
    };
    session_end::shut_down(None, &LocalBackend::new(), &WindowWrites::new());
    expect(
        cancelled(&adding),
        "quitting did not cancel the code of the Add a render computer dialog",
    )?;
    expect(
        cancelled(&access),
        "quitting did not cancel the code of the access code dialog",
    )
}

/// Quitting stops and joins the helper thread the Render computers
/// page's window owns, also while the window object is still alive when the event loop has
/// ended (the program keeps its window until `run_with_instance` returns). The window is wired
/// through the production [`wire_pages`] on a fake coordinator. Fails when the quit sequence
/// leaves the window-owned `render-page` helper running.
fn quit_joins_the_render_page_helper() -> Result<(), Finding> {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let window = window(2)?;
    let active = ActiveBackend::new(Arc::clone(&backend) as _);
    wire_pages(&window, &active);
    let running = |name: &str| {
        thread_names().is_some_and(|names| names.iter().any(|known| known.as_str() == name))
    };
    if thread_names().is_some() {
        until("the Render page's helper thread runs", || {
            running("render-page")
        })?;
    }
    let joined_before = render::joined_helpers_for_test();
    session_end::shut_down(None, &LocalBackend::new(), active.writes());
    expect(
        render::joined_helpers_for_test() > joined_before,
        "quitting did not join the Render page's helper thread",
    )?;
    if thread_names().is_some() {
        expect(
            !running("render-page"),
            "a render-page helper thread survived the quit sequence",
        )?;
    }
    Ok(())
}

/// The first close to the tray shows the note and returns; the file that remembers the note
/// runs on a helper thread. The write is held shut: the close has returned while it is inside the
/// gate, and it runs on another thread than the window's. A write in the handler would run on
/// the window's thread (and wait there for the ten seconds of the gate).
fn close_returns_before_the_marker_is_written() -> Result<(), Finding> {
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    let window = window(0)?;
    let tray = TrayReach::following(Arc::new(AtomicBool::new(true)));
    let env = CloseEnv {
        close_to_tray: || true,
        noted: false,
        marker: PathBuf::from("tray-note-marker-under-test"),
        write_marker: Arc::new(move |_| {
            let _ = pleochroma_worker::blocks::lock::lock(&entered_tx).send(thread::current().id());
            let _ = pleochroma_worker::blocks::lock::lock(&release_rx)
                .recv_timeout(Duration::from_secs(10));
        }),
    };
    install_close_handler_with(&window, tray, env);
    window.window().dispatch_event(WindowEvent::CloseRequested);
    let writer = entered
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| Finding::simple("quit", "the marker was never written".to_owned()));
    let _ = release.send(());
    expect(
        writer? != thread::current().id(),
        "the close handler wrote the marker on the window's thread",
    )
}
