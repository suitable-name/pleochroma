//! Window checks of the layout at the minimum window, a dialog that closes with its coordinator and
//! the masked pairing link.

use super::support::settings_page;
use crate::{
    click_label,
    gui_parts::{expect, labelled, window},
    model, s,
};
use pleochroma_worker::gui::app::{DeviceRowData, DevicesState, ShellState, WorkerModeState};
use slint::ComponentHandle;
use uiprobe::{prelude::*, screenshot};

/// The Settings section tabs lie inside the page at the window's minimum width (640 px:
/// a 56 px sidebar, then the page with 24 px of padding), none is pushed out to the right.
pub(super) fn tabs_fit_the_minimum_window() -> Result<(), Finding> {
    let (window, _, _) = settings_page(0)?;
    screenshot::set_window_size(window.window(), (640, 480), crate::SCALE);
    pump(300);
    let limit = 640.0 - 24.0;
    for name in [
        "General",
        "Network",
        "Security",
        "Performance",
        "Storage",
        "Advanced",
    ] {
        let found = labelled(&window, name);
        expect(
            !found.is_empty(),
            "a section tab is not drawn at the minimum size",
        )?;
        for tab in found {
            let right = tab.absolute_position().x + tab.size().width;
            expect(
                right <= limit,
                "a section tab reaches past the page at the minimum window size",
            )?;
        }
    }
    Ok(())
}

/// At the minimum width the Devices table drops its address column instead of
/// clipping it; in a wide window an address longer than the column is still read whole by the
/// accessibility tree (the cell elides its text, it does not lose it).
pub(super) fn address_column_does_not_clip() -> Result<(), Finding> {
    let longest = "2001:0db8:85a3:0000:0000:8a2e:0370:7334";
    let window = window(1)?;
    window
        .global::<DevicesState>()
        .set_devices(model(vec![DeviceRowData {
            name: s("Phone"),
            addr: s(longest),
            ..DeviceRowData::default()
        }]));
    screenshot::set_window_size(window.window(), (640, 480), crate::SCALE);
    pump(300);
    expect(
        labelled(&window, "ADDRESS").is_empty(),
        "the address column is still drawn at the minimum window size",
    )?;
    screenshot::set_window_size(window.window(), (1800, 900), crate::SCALE);
    pump(300);
    let found = labelled(&window, "ADDRESS");
    expect(!found.is_empty(), "a wide window has no address column")?;
    expect(
        found
            .iter()
            .all(|head| head.absolute_position().x + head.size().width <= 1800.0),
        "the address column reaches past the window",
    )?;
    expect(
        !labelled(&window, longest).is_empty(),
        "the full address is not available to the accessibility tree",
    )
}

/// A dialog of a page closes when the coordinator that is shown changes.
pub(super) fn devices_dialog_closes() -> Result<(), Finding> {
    let window = window(1)?;
    let state = window.global::<DevicesState>();
    state.set_rename_fp("ab".repeat(32).as_str().into());
    pump(200);
    expect(
        !state.get_rename_fp().is_empty(),
        "the dialog did not stay open",
    )?;
    let shell = window.global::<ShellState>();
    shell.set_coordinator_epoch(shell.get_coordinator_epoch() + 1);
    pump(300);
    expect(
        state.get_rename_fp().is_empty(),
        "the dialog stayed open after the coordinator changed",
    )
}

/// A pasted pairing link that parses is masked, with a Show button; shown on request;
/// hidden again once the field is empty (the code is spent).
pub(super) fn pairing_link_is_masked() -> Result<(), Finding> {
    let window = window(7)?;
    let state = window.global::<WorkerModeState>();
    state.set_link_text("pleochroma://worker?code=GW1-secret".into());
    state.set_link_state(1);
    pump(200);
    expect(
        !labelled(&window, "Show").is_empty() && labelled(&window, "Hide").is_empty(),
        "a valid link is not masked",
    )?;
    click_label(&window, "Show")?;
    expect(
        !labelled(&window, "Hide").is_empty(),
        "Show did not reveal the link",
    )?;
    state.set_link_text("".into());
    state.set_link_state(0);
    pump(200);
    state.set_link_text("pleochroma://worker?code=GW1-other".into());
    state.set_link_state(1);
    pump(200);
    expect(
        !labelled(&window, "Show").is_empty() && labelled(&window, "Hide").is_empty(),
        "a new link was shown in clear text after the old one was spent",
    )
}
