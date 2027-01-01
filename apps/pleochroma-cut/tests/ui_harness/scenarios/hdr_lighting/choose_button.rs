//! Scenario: the drawn "Choose..." button, the dialog's pick, the worker and the settings file.

use super::{Map, WAIT, expect_shown, expect_stored, template, traces, write_map};
use crate::support::{
    Ctx,
    app::pump,
    choose_hdr_map, driving,
};
use pleochroma_cut::{
    MainWindow, ParametersModel, harness_routes::control::Control, harness_support,
};
use slint::ComponentHandle;
use std::fs;
use uiprobe::AccessibleRole;

/// `ParametersModel.panel_tab` while the Lighting tab is open.
const LIGHTING_TAB: i32 = 2;

/// Presses `control` and counts the press once `seen` holds.
fn press_and_see(ctx: &mut Ctx<'_>, control: Control<'_>, seen: impl Fn() -> bool) -> bool {
    match driving::press(ctx.app, control) {
        Ok(credit) => {
            let shown = seen();
            credit.judge(shown);
            ctx.expect(shown, "press-had-its-effect", control.label().to_owned())
        }
        Err(error) => ctx.expect(false, "control-missing", error),
    }
}

/// Opens the side panel's Lighting tab with its rail button or its tab cell.
fn open_lighting_tab(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let panel = ui.global::<ParametersModel>();
    if !panel.get_open() {
        let rail = Control::named("Show the lighting and environment").role(AccessibleRole::Button);
        if !press_and_see(ctx, rail, || panel.get_open()) {
            return false;
        }
    }
    if panel.get_panel_tab() == LIGHTING_TAB {
        return true;
    }
    let cell = Control::named("Lighting")
        .role(AccessibleRole::RadioButton)
        .inside_component("DesignPanel");
    press_and_see(ctx, cell, || panel.get_panel_tab() == LIGHTING_TAB)
}

/// A file that is no map is reported and a cancelled dialog says nothing; both leave `map` in
/// place.
fn keeps_the_map(ctx: &mut Ctx<'_>, ui: &MainWindow, choose: Control<'_>, map: &Map) {
    let bad = ctx.scratch_file("hdr_not_a_map.hdr");
    let written = fs::write(&bad, b"not a map");
    if !ctx.expect(written.is_ok(), "map-written", format!("{written:?}")) {
        return;
    }
    let mark = harness_support::message_mark();
    choose_hdr_map(ui, &bad);
    ctx.expect_message(mark, "error", "Could not load the HDR map");
    expect_shown(ctx, ui, Some(map), "first-map-stays-after-a-bad-file");

    let reached = driving::scroll_to(ctx.app, "ParametersPanel", choose);
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return;
    }
    let mark = harness_support::message_mark();
    harness_support::queue_picker_cancel();
    let credit = match driving::press(ctx.app, choose) {
        Ok(credit) => credit.drives("ViewportModel.env_map_choose"),
        Err(error) => {
            ctx.expect(false, "control-missing", error);
            return;
        }
    };
    pump(300);
    let quiet = harness_support::messages_since(mark).is_empty()
        && harness_support::pending_picker_answers() == 0;
    ctx.expect(
        quiet,
        "cancelled-dialog-says-nothing",
        format!("the message is {:?}", ui.get_toast_message()),
    );
    expect_shown(ctx, ui, Some(map), "cancelled-dialog-changes-nothing");
    credit.judge(quiet);
}

/// Fails when the button does not load the picked file.
pub(super) fn loads_a_map(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(map) = write_map(ctx, "hdr_choose.hdr", 0x40) else {
        return;
    };
    if !open_lighting_tab(ctx, &ui) {
        return;
    }
    let choose = Control::named("Choose...").inside_component("EnvironmentMapSection");
    let reached = driving::scroll_to(ctx.app, "ParametersPanel", choose);
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return;
    }
    harness_support::queue_picker_path(map.path.clone());
    // The press, not `choose_hdr_map`: the button itself is what is tried.
    let credit = match driving::press(ctx.app, choose) {
        Ok(credit) => credit.drives("ViewportModel.env_map_choose"),
        Err(error) => {
            ctx.expect(false, "control-missing", error);
            return;
        }
    };
    let traced = ctx.wait_for("the picked map is traced", WAIT, || traces(&map));
    if traced {
        expect_shown(ctx, &ui, Some(&map), "chosen-map-shown");
    }
    let stored = traced && expect_stored(ctx, Some(&map));
    credit.judge(stored);
    if stored {
        keeps_the_map(ctx, &ui, choose, &map);
    }
    ctx.check_health("a map chosen with the button");
}
