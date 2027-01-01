//! Scenario: "Nearest Variant" and "Save as Variant..." read the library away from the window.
//!
//! `suggesting_and_converting_read_no_library_on_the_window_thread` presses both buttons, also
//! while another thread holds the library.

use super::{
    super::{Scenario, coverage::rows_color::legacy_on_sapphire, existing_install},
    matched, press_any, press_role, reveal_in_sidebar, stone_tab,
};
use crate::support::{Ctx, app::wait_until};
use pleochroma_cut::{BodyColorEditorModel, EditorModel, MainWindow, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long the library is held at the longest; only reached when something is wrong.
const HOLD_LIMIT: Duration = Duration::from_secs(20);
/// The label of the button that names a new variant.
const SAVE_AS: &str = "Save as Variant...";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "suggesting_and_converting_read_no_library_on_the_window_thread",
        seed: existing_install,
        run: suggesting_and_converting_read_no_library_on_the_window_thread,
    }]
}

/// Opens the color editor from the Custom tile when it is not open, and waits for its match.
fn editor_ready(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let options = ui.global::<EditorModel>().get_body_color_options();
    let Some(custom) = options.row_data(options.row_count().saturating_sub(1)) else {
        return ctx.expect(false, "color-editor-ready", "the Body Color list is empty");
    };
    let shown = ctx.app.main_view().has(SAVE_AS)
        || (reveal_in_sidebar(ctx.app, custom.as_str()) && press_any(ctx.app, custom.as_str()));
    let solved = matched(&ui.global::<BodyColorEditorModel>());
    ctx.expect(
        shown && solved,
        "color-editor-ready",
        format!("shown {shown}, solved {solved}"),
    )
}

/// Closes the color editor with its "Cancel"; the legacy note and its buttons are hidden while
/// it is open.
fn close_editor(ctx: &mut Ctx<'_>) -> bool {
    let pressed = reveal_in_sidebar(ctx.app, "Cancel")
        && press_role(ctx.app, "Cancel", AccessibleRole::Button);
    let closed = !ctx.app.main_view().has(SAVE_AS);
    ctx.expect(
        pressed && closed,
        "color-editor-closed",
        format!("pressed {pressed}, closed {closed}"),
    )
}

/// Presses "Nearest Variant" and waits for the legacy note to go; whether the window thread did
/// no blocking work meanwhile.
fn press_nearest(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let _ = harness_support::take_window_thread_work();
    let pressed = reveal_in_sidebar(ctx.app, "Nearest Variant")
        && press_role(ctx.app, "Nearest Variant", AccessibleRole::Button);
    let landed = wait_until(Duration::from_secs(30), || {
        !editor.get_body_color_legacy_note()
    });
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        pressed && landed && work.is_empty(),
        "nearest-reads-away-from-the-window",
        format!("pressed {pressed}, landed {landed}, work {work:?}"),
    )
}

/// Presses "Save as Variant..." and waits for the name row; whether the window thread did no
/// blocking work meanwhile.
fn press_save_as(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let colour = ui.global::<BodyColorEditorModel>();
    let _ = harness_support::take_window_thread_work();
    let pressed =
        reveal_in_sidebar(ctx.app, SAVE_AS) && press_role(ctx.app, SAVE_AS, AccessibleRole::Button);
    let named = wait_until(Duration::from_secs(30), || colour.get_naming());
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        pressed && named && work.is_empty(),
        "suggestion-reads-away-from-the-window",
        format!("pressed {pressed}, named {named}, work {work:?}"),
    )
}

/// Both buttons in the wired window, then both again while the library is held.
fn suggesting_and_converting_read_no_library_on_the_window_thread(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let legacy = legacy_on_sapphire(&ui);
    if !ctx.expect(legacy.is_ok(), "legacy-color", format!("{legacy:?}")) {
        return;
    }
    if !(press_nearest(ctx, &ui) && editor_ready(ctx, &ui) && press_save_as(ctx, &ui)) {
        return;
    }

    ui.global::<BodyColorEditorModel>().set_naming(false);
    if !close_editor(ctx) {
        return;
    }
    let legacy = legacy_on_sapphire(&ui);
    if !ctx.expect(legacy.is_ok(), "legacy-color-again", format!("{legacy:?}")) {
        return;
    }
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    let both = press_nearest(ctx, &ui) && editor_ready(ctx, &ui) && press_save_as(ctx, &ui);
    let still_locked = hold.still_held();
    drop(hold);
    ctx.expect(
        both && still_locked,
        "both-end-while-the-library-is-held",
        format!("both {both}, held {still_locked}"),
    );
    ctx.check_health("color actions and the library");
}
