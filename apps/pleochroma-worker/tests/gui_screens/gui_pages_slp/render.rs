//! Window checks of the Render computers page and the Log search.

use super::support::{click_last, render_page, running, value_of};
use crate::{
    click_label,
    gui_parts::{expect, labelled, until, window},
};
use pleochroma_net::messages::PeerRole;
use pleochroma_worker::{
    control::backend::{CoordinatorState, CoordinatorStatus, DeviceStatus},
    gui::app::{LogState, RenderState, ShellState},
    test_support::gui::FakeBackend,
};
use slint::ComponentHandle;
use std::sync::Arc;
use uiprobe::{ElementHandle, prelude::*};

/// A coordinator whose status lists one allowed render computer.
fn with_allowed_computer(fingerprint: &str) -> Arc<FakeBackend> {
    let fingerprint = fingerprint.to_owned();
    running(move |status| {
        status
            .devices
            .push(DeviceStatus::new("Attic PC", fingerprint, PeerRole::Worker));
    })
}

/// The Add dialog shows a code of the coordinator that was shown when it opened: when the
/// coordinator changes (the switcher moves `ShellState.coordinator-epoch`) the dialog closes and
/// its code is cancelled. Fails when the dialog stops reacting to the epoch.
pub(super) fn add_dialog_closes_when_the_coordinator_changes() -> Result<(), Finding> {
    let backend = running(|_| {});
    backend.set_code_lifetime(180);
    let window = render_page(&backend)?;
    let state = window.global::<RenderState>();
    state.invoke_add_requested();
    until("the dialog shows its code", || {
        state.get_add_open() && state.get_add_phase() == 1
    })?;
    let shell = window.global::<ShellState>();
    shell.set_coordinator_epoch(shell.get_coordinator_epoch() + 1);
    until("the dialog closes with the coordinator", || {
        !state.get_add_open()
    })?;
    until("the code was cancelled", || {
        backend
            .calls()
            .iter()
            .any(|call| call.starts_with("cancel_token:"))
    })
}

/// The allowed render computers have Rename and Remove access. Both address the computer
/// by its fingerprint; Remove access asks first.
pub(super) fn allowed_computer_rename_and_remove() -> Result<(), Finding> {
    let fp = "ef".repeat(32);
    let backend = with_allowed_computer(&fp);
    let window = render_page(&backend)?;
    until("the allowed computer is listed", || {
        !labelled(&window, "Rename Attic PC").is_empty()
    })?;
    let state = window.global::<RenderState>();
    click_label(&window, "Rename Attic PC")?;
    expect(
        state.get_rename_fp().as_str() == fp,
        "Rename did not open for the fingerprint of the row",
    )?;
    click_label(&window, "Save")?;
    until("the backend got the rename", || {
        backend
            .calls()
            .iter()
            .any(|call| call.starts_with("rename:") && call.contains(&fp))
    })?;
    click_label(&window, "Remove access for Attic PC")?;
    expect(
        state.get_remove_fp().as_str() == fp,
        "Remove access did not ask about the computer of the row",
    )?;
    expect(
        !backend
            .calls()
            .iter()
            .any(|call| call.starts_with("revoke:")),
        "Remove access ran before it was confirmed",
    )?;
    click_last(&window, "Remove access")?;
    until("the backend got the removal", || {
        backend.calls().contains(&format!("revoke:{fp}"))
    })
}

/// A monitor session may look and change nothing: the Render computers page offers no Rename,
/// Remove access, Disconnect or Add (the capabilities of `Capabilities::monitor`).
pub(super) fn monitor_cannot_change_render_computers() -> Result<(), Finding> {
    let fp = "ef".repeat(32);
    let backend = Arc::new(FakeBackend::with_capabilities(
        CoordinatorState::Running,
        pleochroma_net::admin::permissions::Capabilities::monitor(),
    ));
    let mut status = CoordinatorStatus::minimal("Garage", "0", 49, CoordinatorState::Running);
    status
        .devices
        .push(DeviceStatus::new("Attic PC", fp, PeerRole::Worker));
    backend.set_status(status);
    let window = render_page(&backend)?;
    until("the allowed computer is listed", || {
        !labelled(&window, "Rename Attic PC").is_empty()
    })?;
    let enabled = |label: &str| {
        labelled(&window, label)
            .first()
            .and_then(ElementHandle::accessible_enabled)
    };
    expect(
        enabled("Rename Attic PC") == Some(false),
        "a monitor session is offered Rename",
    )?;
    expect(
        enabled("Remove access for Attic PC") == Some(false),
        "a monitor session is offered Remove access",
    )
}

/// A dialog about a computer closes when that computer is gone from the list.
pub(super) fn dialogs_close_with_their_computer() -> Result<(), Finding> {
    let fp = "ef".repeat(32);
    let backend = with_allowed_computer(&fp);
    let window = render_page(&backend)?;
    let state = window.global::<RenderState>();
    until("the allowed computer is listed", || {
        !labelled(&window, "Rename Attic PC").is_empty()
    })?;
    state.set_rename_fp(fp.as_str().into());
    state.set_remove_fp(fp.as_str().into());
    backend.set_status(CoordinatorStatus::minimal(
        "Garage",
        "0",
        49,
        CoordinatorState::Running,
    ));
    until("both dialogs close", || {
        state.get_rename_fp().is_empty() && state.get_remove_fp().is_empty()
    })
}

/// The Log search text is kept when the page is left and shown again.
pub(super) fn log_search_survives() -> Result<(), Finding> {
    let window = window(6)?;
    let state = window.global::<LogState>();
    state.set_loaded(true);
    state.set_search("garage".into());
    pump(200);
    let shell = window.global::<ShellState>();
    shell.set_page(0);
    pump(200);
    shell.set_page(6);
    pump(300);
    expect(
        state.get_search().as_str() == "garage",
        "the search text was lost on the page switch",
    )?;
    expect(
        value_of(&window, "Search the log").as_deref() == Some("garage"),
        "the search field does not show the kept text",
    )
}
