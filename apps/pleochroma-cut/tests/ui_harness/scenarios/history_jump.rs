//! Scenario: a click on a History row goes to the design the row shows, and is refused only when
//! the history no longer holds it.
//!
//! The panel refreshes on a timer, and the harness's clock only moves when the scenario pumps, so
//! an edit made without pumping leaves the list as it was drawn. The click goes through the
//! production `HistoryModel.jump` callback.

use super::{
    Scenario, dialogs,
    editor::{Card, template_design},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, ManipulateModel, SettingsModel, ViewportModel,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "history_jump_refuses_a_replaced_step",
            seed: existing_install,
            run: stale_row_is_refused,
        },
        Scenario {
            name: "history_jump_over_an_effect_draft_keeps_redo",
            seed: existing_install,
            run: jump_over_a_draft,
        },
        Scenario {
            name: "window_closed_mid_drag_leaves_nothing_for_the_next",
            seed: existing_install,
            run: closed_mid_drag,
        },
    ]
}

/// The design's every field.
fn dump() -> String {
    harness_support::editor_design_dump().unwrap_or_default()
}

/// Nudges tier `tier` and waits until the design changed.
fn edit(ui: &MainWindow, tier: i32) -> bool {
    let before = dump();
    ui.global::<EditorModel>().invoke_nudge_angle(tier, 0.5);
    wait_until(Duration::from_secs(10), || dump() != before)
}

/// Toggles the girdle's frosted finish, an edit that waits for its debounce.
fn draft_frosting(ui: &MainWindow, frosted: bool) {
    let settings = ui.global::<SettingsModel>();
    settings.set_girdle_frosted(frosted);
    settings.invoke_stone_effects_edited();
}

/// A jump clicked while an effect draft is pending first commits the draft and then goes to the
/// design of the row, and redoing brings back every step with every field of the design. Fails
/// if the draft is lost, if the click is refused, if the jump drops the steps ahead of it, or
/// if any field differs after the redo (full design dumps are compared).
fn jump_over_a_draft(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>().set_inspector_tab(HISTORY_TAB);
    pump(200);
    let editor = ui.global::<EditorModel>();
    let history = ui.global::<HistoryModel>();
    let start = dump();
    let first = edit(&ui, 0).then(dump);
    let second = edit(&ui, 2).then(dump);
    let frosted = ui.global::<SettingsModel>().get_girdle_frosted();
    // The control: the draft alone, settled, is the revision the flush must produce.
    draft_frosting(&ui, !frosted);
    let settled = wait_until(Duration::from_secs(10), || {
        !editor.get_live_effect_edit_pending() && Some(dump()) != second
    });
    let third = dump();
    editor.invoke_undo();
    let listed = wait_until(Duration::from_secs(10), || history.get_step_count() == 3);
    let (Some(first), Some(second)) = (first, second) else {
        ctx.expect(false, "history-edits", "an edit made no step");
        return;
    };
    let undone = dump() == second;
    if !ctx.expect(
        settled && listed && undone && third != second && first != start,
        "history-draft-setup",
        format!(
            "the draft or its undo did not behave: draft committed {settled} (still pending {}, \
             editor's design on the picture {}, design changed {}, toast {:?}), {} steps listed \
             at {}, undo gives the step back {undone}, first edit changed the design {}",
            editor.get_live_effect_edit_pending(),
            ui.global::<ViewportModel>().get_shows_editor_design(),
            third != second,
            ui.get_toast_message(),
            history.get_step_count(),
            history.get_current_position(),
            first != start
        ),
    ) {
        return;
    }
    pump(300);

    // No pump between the draft and the click: the draft is still pending.
    draft_frosting(&ui, !frosted);
    history.invoke_jump(1);
    pump(400);
    ctx.expect(
        dump() == first && history.get_step_count() == 3,
        "history-draft-jump",
        format!(
            "the click did not show step 1 with the committed draft kept: step {} of {}",
            history.get_current_position(),
            history.get_step_count()
        ),
    );
    for (step, wanted) in [(2, &second), (3, &third)] {
        editor.invoke_redo();
        pump(300);
        ctx.expect(
            dump() == *wanted && history.get_current_position() == step,
            "history-draft-redo",
            format!("redo to step {step} does not give that design back"),
        );
    }
    ctx.check_health("history jump over a pending draft");
}

/// Selects a crown tier and waits for its angle handle.
fn handle_ready(ui: &MainWindow) -> bool {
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
    let model = ui.global::<ManipulateModel>();
    wait_until(Duration::from_secs(30), || {
        model.get_handles_visible()
            && model.get_angle_visible()
            && harness_support::solved_masts_match_design()
    })
}

/// The window goes while a handle drag holds a queued sample. The next window
/// opens the same design at the same generation: the old window and its holders are gone, no
/// gesture is running, the sample never arrives and a release without a press edits nothing.
/// Fails if a capture keeps the old window or its session alive (`live_holders`, the weak
/// window) or if the old gesture reaches the new design.
fn closed_mid_drag(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !ctx.expect(handle_ready(&ui), "history-handles", "no handle to drag") {
        return;
    }
    let generation = harness_support::editor_generation();
    let design = dump();
    {
        let model = ui.global::<ManipulateModel>();
        let (x, y) = (model.get_angle_tip_x(), model.get_angle_tip_y());
        let (dx, dy) = (x - model.get_anchor_x(), y - model.get_anchor_y());
        model.invoke_drag_begin(0, x, y);
        model.invoke_drag_move(x + dx, y + dy, false);
        if !ctx.expect(
            model.get_dragging(),
            "history-press",
            "the press was refused",
        ) {
            return;
        }
    }
    let window = ui.as_weak();
    harness_support::release_window_state();
    pump(400);
    let holders = harness_support::live_holders();
    ctx.expect(
        holders.is_empty(),
        "history-release-holders",
        format!("a released window still has holders: {holders:?}"),
    );
    drop(ui);
    if let Err(reason) = ctx.app.relaunch(ctx.profile, &ctx.seed) {
        ctx.expect(false, "history-reopen", reason);
        return;
    }
    pump(400);
    ctx.expect(
        window.upgrade().is_none(),
        "history-old-window",
        "a capture keeps the old window alive",
    );
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !ctx.expect(
        handle_ready(&ui),
        "history-reopened",
        "no handle in the new window",
    ) {
        return;
    }
    ctx.expect(
        harness_support::editor_generation() == generation && dump() == design,
        "history-same-generation",
        "the new session is not the same design at the same generation",
    );
    let model = ui.global::<ManipulateModel>();
    ctx.expect(
        !model.get_dragging(),
        "history-no-gesture",
        "the old gesture is running in the new window",
    );
    // What is left of the old gesture: a move and a release with no press in this window.
    model.invoke_drag_move(
        model.get_angle_tip_x() + 40.0,
        model.get_angle_tip_y(),
        false,
    );
    model.invoke_drag_end();
    pump(400);
    ctx.expect(
        dump() == design && !ui.global::<EditorModel>().get_can_undo(),
        "history-old-input",
        "input of the old gesture edited the new design",
    );
    ctx.check_health("window reopened after a drag was cut off");
}

/// Two edits make steps 1 and 2 and the panel lists them. Then, without the panel getting a
/// tick, Undo goes back one step and a different edit replaces the redo branch: step 2 is now
/// another design. A click on row 2 of the list as it was drawn names the replaced design; it is
/// refused, the history stays and the panel shows the true list. After one more change, again
/// without a tick, a click on row 1 still goes to step 1: its design is held.
fn stale_row_is_refused(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>().set_inspector_tab(HISTORY_TAB);
    pump(200);
    let history = ui.global::<HistoryModel>();
    if !ctx.expect(
        dialogs::nudge_first_tier(&ui),
        "history-first-edit",
        "the first edit made no step",
    ) {
        return;
    }
    ui.global::<EditorModel>().invoke_nudge_angle(2, 0.5);
    let listed = wait_until(Duration::from_secs(10), || history.get_step_count() >= 2);
    if !ctx.expect(
        listed,
        "history-two-steps",
        "the panel never listed two steps",
    ) {
        return;
    }
    pump(300);

    // No pump from here to the click: the panel keeps the list it drew.
    let editor = ui.global::<EditorModel>();
    editor.invoke_undo();
    editor.invoke_nudge_angle(2, -0.5);
    let mark = harness_support::message_mark();
    history.invoke_jump(2);

    pump(400);
    ctx.expect(
        history.get_current_position() == 2 && history.get_step_count() == 2,
        "history-stale-click-refused",
        format!(
            "a click on a replaced step moved the history to step {} of {}",
            history.get_current_position(),
            history.get_step_count()
        ),
    );
    ctx.expect(
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text == "The history changed. Choose the step again."),
        "history-stale-click-told",
        "a refused click says nothing",
    );

    // Again no pump: the list is one change behind, but row 1 still names step 1's design.
    editor.invoke_nudge_angle(0, 0.5);
    history.invoke_jump(1);
    pump(400);
    ctx.expect(
        history.get_current_position() == 1 && history.get_step_count() == 3,
        "history-held-row-click",
        format!(
            "a click on a row whose design is held went to step {} of {}",
            history.get_current_position(),
            history.get_step_count()
        ),
    );
    ctx.check_health("stale History row clicked");
}
