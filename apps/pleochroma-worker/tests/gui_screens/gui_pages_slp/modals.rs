//! Window checks of the dialogs the pages open on the shared `Modal`: they close when the shown
//! coordinator changes, and the keyboard focus stays inside them.

use super::support::press;
use crate::{
    dialogs::{jobs_deletable, open_delete_job},
    gui_parts::{expect, labelled, window},
};
use pleochroma_worker::gui::app::{
    AppWindow, JobsState, OverlayProbe, RenderState, SettingsState, ShellState,
};
use slint::{ComponentHandle, platform::Key};
use std::{cell::Cell, rc::Rc};
use uiprobe::prelude::*;

/// Moves the shown coordinator on: the epoch every `Modal` watches.
fn change_coordinator(window: &AppWindow) {
    let shell = window.global::<ShellState>();
    shell.set_coordinator_epoch(shell.get_coordinator_epoch() + 1);
    pump(300);
}

/// Every dialog of Settings (back up, restore, accept any certificate, the access code,
/// the question before Remove access) closes when the coordinator changes.
pub(super) fn settings_dialogs_close_with_the_coordinator() -> Result<(), Finding> {
    for dialog in 1..=3 {
        let window = window(5)?;
        let state = window.global::<SettingsState>();
        state.set_dialog(dialog);
        pump(200);
        expect(state.get_dialog() == dialog, "the dialog did not stay open")?;
        change_coordinator(&window);
        expect(
            state.get_dialog() == 0,
            "a dialog of Settings stayed open after the coordinator changed",
        )?;
    }
    // The access code dialog is closed by the page's `close-code`: the epoch must ask for it.
    let code = window(5)?;
    let state = code.global::<SettingsState>();
    let closes = Rc::new(Cell::new(0_u32));
    state.on_close_code({
        let closes = Rc::clone(&closes);
        move || closes.set(closes.get() + 1)
    });
    state.set_dialog(4);
    pump(200);
    change_coordinator(&code);
    expect(
        closes.get() == 1,
        "the access code dialog did not ask to close when the coordinator changed",
    )?;
    let remove = window(5)?;
    let state = remove.global::<SettingsState>();
    state.set_remove_fp("ab".repeat(32).as_str().into());
    pump(200);
    change_coordinator(&remove);
    expect(
        state.get_remove_fp().is_empty(),
        "the Remove access question stayed open after the coordinator changed",
    )
}

/// The Cancel and Delete questions of Jobs and the Rename and Remove access dialogs of
/// Render computers close when the coordinator changes.
pub(super) fn jobs_and_render_modals_close_with_the_coordinator() -> Result<(), Finding> {
    let window_jobs = window(3)?;
    let jobs = window_jobs.global::<JobsState>();
    jobs.set_cancel_id("0001".into());
    jobs.set_cancel_name("Final render".into());
    pump(200);
    expect(
        !labelled(&window_jobs, "Cancel render").is_empty(),
        "the Cancel question did not open",
    )?;
    change_coordinator(&window_jobs);
    expect(
        jobs.get_cancel_id().is_empty(),
        "the Cancel question stayed open after the coordinator changed",
    )?;

    let deleting = window(3)?;
    jobs_deletable(&deleting);
    pump(300);
    open_delete_job(&deleting, (0, 0))?;
    expect(
        !labelled(&deleting, "Delete job").is_empty(),
        "the Delete question did not open",
    )?;
    change_coordinator(&deleting);
    expect(
        labelled(&deleting, "Delete job").is_empty(),
        "the Delete question stayed open after the coordinator changed",
    )?;

    let render = window(2)?;
    let state = render.global::<RenderState>();
    state.set_rename_fp("ab".repeat(32).as_str().into());
    state.set_remove_fp("cd".repeat(32).as_str().into());
    pump(200);
    change_coordinator(&render);
    expect(
        state.get_rename_fp().is_empty() && state.get_remove_fp().is_empty(),
        "a dialog of Render computers stayed open after the coordinator changed",
    )
}

/// Tab and Shift+Tab go round inside the dialog that is open on `window`: the trap counts the
/// turns, the focus never leaves it backwards, and the page behind stays as it was.
fn focus_stays_inside(window: &AppWindow, dialog: &str) -> Result<(), Finding> {
    let probe = window.global::<OverlayProbe>();
    let (wraps, turns, escapes) = (probe.get_wraps(), probe.get_turns(), probe.get_escapes());
    let page = window.global::<ShellState>().get_page();
    for _ in 0..12 {
        press(window, Key::Tab);
    }
    expect(
        probe.get_wraps() > wraps,
        &format!("Tab never went round inside {dialog}"),
    )?;
    for _ in 0..12 {
        press(window, Key::Backtab);
    }
    expect(
        probe.get_turns() > turns,
        &format!("Shift+Tab never went round inside {dialog}"),
    )?;
    expect(
        probe.get_escapes() == escapes,
        &format!("the focus left {dialog} backwards"),
    )?;
    expect(
        window.global::<ShellState>().get_page() == page,
        &format!("a key pressed in {dialog} changed the page behind it"),
    )
}

/// The keyboard focus is trapped in a dialog of Settings and in one of Jobs, like in the
/// whole-window dialogs.
pub(super) fn page_dialogs_trap_the_focus() -> Result<(), Finding> {
    let settings = window(5)?;
    settings.global::<SettingsState>().set_dialog(3);
    pump(300);
    focus_stays_inside(&settings, "the certificate question of Settings")?;
    let jobs = window(3)?;
    let state = jobs.global::<JobsState>();
    state.set_cancel_id("0001".into());
    state.set_cancel_name("Final render".into());
    pump(300);
    focus_stays_inside(&jobs, "the Cancel question of Jobs")
}
