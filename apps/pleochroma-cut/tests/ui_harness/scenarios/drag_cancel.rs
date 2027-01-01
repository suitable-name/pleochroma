//! Scenario: a handle drag sample that is still queued when its gesture ends never reaches the
//! next gesture or the next design.
//!
//! `drag_move` only queues a value; the queue hands it over on a timer, which runs when the
//! scenario pumps. A cancel, a new press or a replacement made without pumping therefore happens
//! with the sample still queued.

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, ManipulateModel, TemplateGalleryModel, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;
/// How long the handles may take to be placed.
const HANDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// How far the angle handle is pulled along its own line, in logical pixels.
const PULL: f32 = 70.0;
/// What the cutter reads when another design was opened under a running gesture.
const OTHER_DESIGN: &str = "Another design was opened during the drag, so the drag stopped.";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "drag_queued_sample_dies_with_its_gesture",
        seed: existing_install,
        run: queued_sample_dies,
    }]
}

/// Waits until the angle and depth handles of the selected tier can be dragged.
pub(super) fn handles_ready(ui: &MainWindow) -> bool {
    let model = ui.global::<ManipulateModel>();
    wait_until(HANDLE_TIMEOUT, || {
        model.get_handles_visible()
            && model.get_angle_visible()
            && model.get_depth_visible()
            && harness_support::solved_masts_match_design()
    })
}

/// Presses the angle handle and queues a pull of [`PULL`] pixels, without pumping.
pub(super) fn press_and_pull(ui: &MainWindow) -> bool {
    let model = ui.global::<ManipulateModel>();
    let (tip_x, tip_y) = (model.get_angle_tip_x(), model.get_angle_tip_y());
    let (dx, dy) = (tip_x - model.get_anchor_x(), tip_y - model.get_anchor_y());
    let length = dx.hypot(dy);
    if length < 1.0 {
        return false;
    }
    model.invoke_drag_begin(0, tip_x, tip_y);
    model.invoke_drag_move(
        tip_x + PULL * dx / length,
        tip_y + PULL * dy / length,
        false,
    );
    model.get_dragging()
}

/// Selects a crown tier with index positions, as a click on its row does.
pub(super) fn select_crown(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let Some(row) = editor
        .get_tiers()
        .iter()
        .find(|row| row.block == "Crown" && !row.indices_full.trim().is_empty())
        .map(|row| row.index)
    else {
        return false;
    };
    editor.set_selected_tier_index(row);
    pump(100);
    true
}

/// The design and the number of history steps.
fn state(ui: &MainWindow) -> (Option<String>, i32) {
    (
        harness_support::editor_design_dump(),
        ui.global::<HistoryModel>().get_step_count(),
    )
}

/// Cancel and press another handle within one tick, then deliver: the design,
/// the history and the new gesture are untouched. The control shows the same pull applies when
/// it is delivered to its own gesture. Replacing the design under a queued sample refuses it
/// with the toast and leaves the new design, and Escape after a replacement says the same.
/// Fails if a queued value survives the cancel or the new press (the design or the step count
/// changes), is applied to the replaced design, or the message names Undo.
fn queued_sample_dies(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let ready = select_crown(&ui) && handles_ready(&ui);
    ui.global::<EditorModel>().set_inspector_tab(HISTORY_TAB);
    pump(300);
    if !ctx.expect(ready, "drag-handles", "no handles to drag") {
        return;
    }
    let model = ui.global::<ManipulateModel>();
    let editor = ui.global::<EditorModel>();
    let before = state(&ui);

    let pressed = press_and_pull(&ui);
    model.invoke_drag_cancel();
    model.invoke_drag_begin(1, model.get_depth_tip_x(), model.get_depth_tip_y());
    let restarted = model.get_dragging();
    pump(300);
    if !ctx.expect(pressed && restarted, "drag-restart", "a press was refused") {
        return;
    }
    ctx.expect(
        state(&ui) == before && !editor.get_can_undo(),
        "drag-restart-untouched",
        format!(
            "the cancelled pull changed the design or the history ({} steps)",
            state(&ui).1
        ),
    );
    model.invoke_drag_end();
    pump(100);
    ctx.expect(
        state(&ui) == before,
        "drag-restart-release",
        "releasing the untouched depth handle changed the design",
    );

    // Control: the same pull, delivered to its own gesture, is one step that Undo takes back.
    let pressed = handles_ready(&ui) && press_and_pull(&ui);
    let applied = wait_until(Duration::from_secs(10), || state(&ui).0 != before.0);
    model.invoke_drag_end();
    pump(400);
    ctx.expect(
        pressed && applied && editor.get_can_undo() && state(&ui).1 == before.1 + 1,
        "drag-control",
        format!(
            "the delivered pull is not one step ({} steps)",
            state(&ui).1
        ),
    );
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        state(&ui).0 == before.0,
        "drag-control-undo",
        "Undo did not put the design back",
    );

    replaced_under_a_queued_sample(ctx, &ui);
    replaced_under_an_applied_drag(ctx, &ui);
    ctx.check_health("queued drag samples");
}

/// Opens the New Design dialog and picks another template.
fn choose_template(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_new_template_index(1);
    editor.set_new_dialog_open(true);
    pump(200);
    ui.global::<TemplateGalleryModel>()
        .invoke_template_chosen(1);
    pump(100);
}

/// Creates the picked design over the open one, without pumping, and returns its dump.
fn create_chosen(ui: &MainWindow) -> Option<String> {
    let editor = ui.global::<EditorModel>();
    let gallery = ui.global::<TemplateGalleryModel>();
    // Create is invoked, not pressed: the design is replaced inside this one event-loop turn.
    gallery.invoke_create(
        editor.get_new_template_index(),
        gallery.get_gear_index(),
        gallery.get_material_index(),
        gallery.get_width_text(),
    );
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    harness_support::editor_design_dump()
}

/// Another design arrives while a sample is queued.
fn replaced_under_a_queued_sample(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<ManipulateModel>();
    choose_template(ui);
    let pressed = handles_ready(ui) && press_and_pull(ui);
    if !ctx.expect(pressed, "drag-replace-press", "the press was refused") {
        return;
    }
    let mark = harness_support::message_mark();
    let replaced = create_chosen(ui);
    let refused = wait_until(Duration::from_secs(10), || !model.get_dragging());
    ctx.expect(refused, "drag-replace-stopped", "the drag went on");
    ctx.expect_message(mark, "info", OTHER_DESIGN);
    ctx.expect(
        harness_support::editor_design_dump() == replaced
            && !ui.global::<EditorModel>().get_can_undo(),
        "drag-replace-untouched",
        "the queued value edited the new design or its history",
    );
}

/// Escape after another design arrived under a drag whose value was applied.
fn replaced_under_an_applied_drag(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<ManipulateModel>();
    let ready = select_crown(ui) && handles_ready(ui);
    let before = harness_support::editor_design_dump();
    let pressed = ready && press_and_pull(ui);
    if !ctx.expect(pressed, "drag-escape-press", "the press was refused") {
        return;
    }
    if !ctx.wait_for("drag-escape-applied", Duration::from_secs(10), || {
        harness_support::editor_design_dump() != before
    }) {
        return;
    }
    choose_template(ui);
    let mark = harness_support::message_mark();
    let replaced = create_chosen(ui);
    model.invoke_drag_cancel();
    ctx.expect_message(mark, "info", OTHER_DESIGN);
    ctx.expect(
        harness_support::editor_design_dump() == replaced
            && !ui.global::<EditorModel>().get_can_undo(),
        "drag-escape-untouched",
        "Escape edited the new design or its history",
    );
}
