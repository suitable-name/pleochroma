//! Scenarios: presets and a material's pattern are stored while another thread holds the design
//! library, and the Color Pattern gallery's delete bar for presets this build cannot use.
//!
//! The library is seeded with a damaged preset ("Broken") and one a newer Pleochroma wrote
//! ("Future") before the app starts. The gallery lists both as "(unreadable)" tiles that carry
//! their stored name; the delete bar offers Delete for the damaged one and only a refusal for the
//! newer one.

use super::{Scenario, existing_install, vault_held_save::event_loop_marker};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    driving,
    effects::Credit,
};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow, EditorModel, MainWindow, ViewportModel, Zoning,
    harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long the library is held at the longest; only reached when something is wrong.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// How long an answer of the library is waited for.
const ANSWER_BOUND: Duration = Duration::from_secs(15);

/// The material whose pattern is saved.
const MELON: &str = "Harness Melon";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "color_pattern_unreadable_presets",
            seed: existing_install,
            run: unreadable_presets,
        },
        Scenario {
            name: "presets_are_stored_while_the_library_is_held",
            seed: existing_install,
            run: presets_are_stored_while_the_library_is_held,
        },
        Scenario {
            name: "a_refused_preset_name_is_answered_in_the_pattern_window",
            seed: existing_install,
            run: a_refused_preset_name,
        },
        Scenario {
            name: "a_preset_another_window_deleted_is_reported_as_gone",
            seed: existing_install,
            run: a_preset_another_window_deleted,
        },
        Scenario {
            name: "a_pattern_is_saved_while_the_library_is_held",
            seed: existing_install,
            run: a_pattern_is_saved_while_the_library_is_held,
        },
    ]
}

/// Restarts the app on a fresh profile whose library `seed` filled; `false` records the
/// finding.
pub(super) fn restart_seeded(ctx: &mut Ctx<'_>, seed: impl FnOnce() -> Result<(), String>) -> bool {
    ctx.relaunch_seeded("relaunch with a seeded library", |_| seed())
}

/// Holds the design library; `None` records the finding.
fn hold_library(ctx: &mut Ctx<'_>) -> Option<harness_support::DesignLibraryHold> {
    let hold = harness_support::hold_design_library(HOLD_LIMIT);
    ctx.expect(
        hold.is_some(),
        "library-hold",
        "the design library could not be held",
    );
    hold
}

/// The open Color Pattern window; `None` records the finding.
pub(super) fn opened_window(ctx: &mut Ctx<'_>) -> Option<ColorPatternWindow> {
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let window = harness_support::color_pattern_window().filter(|_| opened);
    ctx.expect(
        window.is_some(),
        "pattern-presets-opens",
        "the Color Pattern window did not open",
    );
    window
}

/// The answer to a taken preset name stands in the window it was typed in.
fn a_refused_preset_name(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = opened_window(ctx) else {
        return;
    };
    pump(300);
    let model = window.global::<ColorPatternModel>();
    model.invoke_open_gallery();
    pump(300);
    model.invoke_save_preset();
    pump(200);
    model.invoke_preset_name_committed("Twice".into());
    if !ctx.wait_for("the preset is listed", ANSWER_BOUND, || {
        !model.get_preset_busy() && has_tile(&model, "Twice", "Twice")
    }) {
        return;
    }
    model.invoke_save_preset();
    pump(200);
    let mark = harness_support::message_mark();
    model.invoke_preset_name_committed("Twice".into());
    let taken = "A preset called 'Twice' exists already. Press Replace to overwrite it.";
    if !ctx.wait_for("the taken name is refused", ANSWER_BOUND, || {
        model.get_preset_name_problem() == taken
    }) {
        return;
    }
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.is_empty() && model.get_preset_replaces(),
        "preset-refusal-field",
        format!("the field does not ask to replace; the messages read {said:?}"),
    );
    // One more letter: the question and its sentence are over.
    model.set_preset_name("Twices".into());
    model.invoke_preset_name_edited();
    pump(200);
    ctx.expect(
        model.get_preset_name_problem().is_empty() && !model.get_preset_replaces(),
        "preset-refusal-ends",
        "an edit of the name kept the refusal",
    );
    model.invoke_preset_name_committed("".into());
    if !ctx.wait_for("an empty name is refused", ANSWER_BOUND, || {
        model.get_preset_name_problem() == "Give the preset a name."
    }) {
        return;
    }
    model.invoke_cancel();
    pump(300);
    ctx.check_health("a refused preset name");
}

/// A preset a second connection removed is reported as already gone, in the pattern window, and
/// its tile goes.
fn a_preset_another_window_deleted(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = opened_window(ctx) else {
        return;
    };
    pump(300);
    let model = window.global::<ColorPatternModel>();
    model.invoke_open_gallery();
    pump(300);
    model.invoke_save_preset();
    pump(200);
    model.invoke_preset_name_committed("Elsewhere".into());
    if !ctx.wait_for("the preset is listed", ANSWER_BOUND, || {
        !model.get_preset_busy() && has_tile(&model, "Elsewhere", "Elsewhere")
    }) {
        return;
    }
    let removed = harness_support::delete_color_pattern_preset("Elsewhere");
    ctx.expect(
        removed == Ok(1),
        "fixtures",
        format!("the second connection removed {removed:?}"),
    );
    let mark = harness_support::message_mark();
    model.invoke_preset_delete("Elsewhere".into());
    pump(200);
    model.invoke_preset_delete_confirmed();
    if !ctx.wait_for("the removed preset's tile is gone", ANSWER_BOUND, || {
        !model.get_preset_busy() && !has_tile(&model, "Elsewhere", "Elsewhere")
    }) {
        return;
    }
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter().any(|message| {
            message.window == "ColorPatternWindow"
                && message.text == "The preset 'Elsewhere' was already gone."
        }),
        "preset-gone-told",
        format!("the messages read {said:?}"),
    );
    model.invoke_close_gallery();
    model.invoke_cancel();
    pump(300);
    ctx.check_health("a preset another program deleted");
}

/// Saving and deleting a preset leaves the window alive while the library is held, and lands
/// after the release.
fn presets_are_stored_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = opened_window(ctx) else {
        return;
    };
    pump(300);
    let model = window.global::<ColorPatternModel>();
    model.invoke_open_gallery();
    pump(300);
    model.invoke_save_preset();
    pump(200);

    let mark = harness_support::message_mark();
    let Some(hold) = hold_library(ctx) else {
        return;
    };
    model.invoke_preset_name_committed("Mine".into());
    pump(500);
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held() && model.get_preset_busy() && !has_tile(&model, "Mine", "Mine"),
        "preset-save-window-thread",
        "saving a preset waited for the design library, or did not show it is busy",
    );
    drop(hold);
    if !ctx.wait_for("the saved preset is listed", ANSWER_BOUND, || {
        !model.get_preset_busy() && has_tile(&model, "Mine", "Mine")
    }) {
        return;
    }
    ctx.expect_message(mark, "success", "Saved the preset 'Mine'.");

    let Some(hold) = hold_library(ctx) else {
        return;
    };
    let mark = harness_support::message_mark();
    model.invoke_preset_delete("Mine".into());
    pump(200);
    model.invoke_preset_delete_confirmed();
    pump(500);
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held() && model.get_preset_busy() && has_tile(&model, "Mine", "Mine"),
        "preset-delete-window-thread",
        "deleting a preset waited for the design library, or did not show it is busy",
    );
    drop(hold);
    if !ctx.wait_for("the deleted preset is gone", ANSWER_BOUND, || {
        !model.get_preset_busy() && !has_tile(&model, "Mine", "Mine")
    }) {
        return;
    }
    ctx.expect_message(mark, "info", "Deleted the preset 'Mine'.");
    model.invoke_close_gallery();
    model.invoke_cancel();
    pump(300);
    ctx.check_health("presets with the library held");
}

/// Opens the material editor on [`MELON`].
fn open_material_editor(ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    let opened = crate::support::material_editor::open_on(ui, MELON);
    assert!(opened, "the Material Editor did not open");
    pump(100);
    viewport.invoke_material_name_edited(MELON.into());
    pump(200);
}

/// The pattern window of [`MELON`] with one change to save.
fn changed_pattern(ctx: &mut Ctx<'_>, ui: &MainWindow, softness: f32) -> Option<ColorPatternWindow> {
    open_material_editor(ui);
    ui.global::<Zoning>().invoke_edit_pattern();
    let window = opened_window(ctx)?;
    pump(500);
    window
        .global::<ColorPatternModel>()
        .invoke_softness_changed(softness);
    pump(300);
    Some(window)
}

/// The pattern of a material is written off the window thread, also when its editor is closed
/// meanwhile; an editor closed while the pattern is read opens nothing.
fn a_pattern_is_saved_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    if !restart_seeded(ctx, || harness_support::seed_patterned_material(MELON)) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !save_with_the_editor_open(ctx, &ui) || !save_with_the_editor_closed(ctx, &ui) {
        return;
    }
    open_for_a_closed_editor(ctx, &ui);
    ask_removal_for_a_closed_editor(ctx, &ui);
    ctx.check_health("a material's pattern with the library held");
}

fn save_with_the_editor_open(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(window) = changed_pattern(ctx, ui, 0.6) else {
        return false;
    };
    let before = harness_support::stored_pattern_record(MELON);
    let mark = harness_support::message_mark();
    let Some(hold) = hold_library(ctx) else {
        return false;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_save();
    pump(500);
    // Cancel waits for the answer of the save.
    model.invoke_cancel();
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker
            && hold.still_held()
            && model.get_saving()
            && harness_support::is_window_open(SecondaryWindow::ColorPattern),
        "pattern-save-window-thread",
        "saving the pattern waited for the design library, or the window did not stay",
    );
    drop(hold);
    if !ctx.wait_for("the saved pattern closes its window", ANSWER_BOUND, || {
        !harness_support::is_window_open(SecondaryWindow::ColorPattern)
    }) {
        return false;
    }
    let after = harness_support::stored_pattern_record(MELON);
    ctx.expect(
        after.is_ok() && after != before,
        "pattern-save-stored",
        format!("the row holds {after:?}"),
    );
    ctx.expect_message(mark, "success", "Saved the color pattern of 'Harness Melon'.")
}

fn save_with_the_editor_closed(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ui.global::<ViewportModel>().set_material_editor_open(false);
    let Some(window) = changed_pattern(ctx, ui, 0.2) else {
        return false;
    };
    let before = harness_support::stored_pattern_record(MELON);
    let Some(hold) = hold_library(ctx) else {
        return false;
    };
    window.global::<ColorPatternModel>().invoke_save();
    ui.global::<ViewportModel>().set_material_editor_open(false);
    pump(300);
    let swatches = ui.global::<Zoning>().get_pattern_swatches();
    drop(hold);
    if !ctx.wait_for("the save lands without its dialog", ANSWER_BOUND, || {
        !window.global::<ColorPatternModel>().get_saving()
    }) {
        return false;
    }
    pump(300);
    ctx.expect(
        ui.global::<Zoning>().get_pattern_swatches() == swatches,
        "pattern-save-closed-dialog-lists",
        "the save filled the color strip of the closed material editor",
    );
    let after = harness_support::stored_pattern_record(MELON);
    ctx.expect(
        after.is_ok() && after != before,
        "pattern-save-closed-editor",
        format!("the row holds {after:?}"),
    )
}

fn open_for_a_closed_editor(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    open_material_editor(ui);
    let Some(hold) = hold_library(ctx) else {
        return;
    };
    let zoning = ui.global::<Zoning>();
    zoning.invoke_edit_pattern();
    pump(300);
    ctx.expect(
        zoning.get_pattern_opening()
            && !harness_support::is_window_open(SecondaryWindow::ColorPattern),
        "pattern-open-waits",
        "Edit Pattern did not wait for the design library off the window thread",
    );
    ui.global::<ViewportModel>().set_material_editor_open(false);
    drop(hold);
    if !ctx.wait_for("the read for the closed editor lands", ANSWER_BOUND, || {
        !zoning.get_pattern_opening()
    }) {
        return;
    }
    pump(500);
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::ColorPattern),
        "pattern-open-dropped",
        "the window opened for a material that is not selected",
    );
}

/// "Remove Pattern" reads off the window thread too, and asks nothing about a material that is no
/// longer selected when the answer lands.
fn ask_removal_for_a_closed_editor(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    open_material_editor(ui);
    let Some(hold) = hold_library(ctx) else {
        return;
    };
    let zoning = ui.global::<Zoning>();
    zoning.invoke_remove_pattern();
    pump(300);
    ctx.expect(
        zoning.get_pattern_opening(),
        "pattern-remove-waits",
        "Remove Pattern did not wait for the design library off the window thread",
    );
    ui.global::<ViewportModel>().set_material_editor_open(false);
    drop(hold);
    if !ctx.wait_for("the read for the removal lands", ANSWER_BOUND, || {
        !zoning.get_pattern_opening()
    }) {
        return;
    }
    pump(500);
    ctx.expect(
        !ui.global::<EditorModel>().get_write_confirm_open(),
        "pattern-remove-dropped",
        "the removal was asked about for a material that is not selected",
    );
}

/// Whether the gallery lists a preset tile with this label and stored name.
pub(super) fn has_tile(model: &ColorPatternModel<'_>, label: &str, key: &str) -> bool {
    model
        .get_preset_tiles()
        .iter()
        .any(|tile| tile.label.as_str() == label && tile.key.as_str() == key)
}

/// A damaged preset is listed, asks before it is deleted and is then gone; a newer one is listed,
/// refused with its own sentence and stays.
fn unreadable_presets(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("relaunch with unreadable presets", |_| {
        harness_support::seed_color_pattern_presets()
    }) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = opened_window(ctx) else {
        return;
    };
    pump(300);
    let model = window.global::<ColorPatternModel>();
    let credit = Credit::callback("ColorPatternModel.open_gallery");
    model.invoke_open_gallery();
    pump(400);
    let listed = ctx.expect(
        has_tile(&model, "Broken (unreadable)", "Broken")
            && has_tile(&model, "Future (unreadable)", "Future"),
        "pattern-unreadable-listed",
        "the gallery did not list the damaged and the newer preset as unreadable tiles",
    );
    credit.judge(listed);

    damaged_preset_asks_and_goes(ctx, &model);
    newer_preset_is_refused(ctx, &model);
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "unreadable presets gallery");
    close_the_gallery_window(ctx, &model);
    ctx.check_health("Color Pattern unreadable presets");
}

/// Closes the gallery, then the window: after an edit Cancel asks about it, and the confirmed
/// discard closes the window that was still open.
fn close_the_gallery_window(ctx: &mut Ctx<'_>, model: &ColorPatternModel<'_>) {
    let close = Control::named("Close the gallery")
        .inside_component("PatternGallery")
        .in_window(SecondaryWindow::ColorPattern);
    let credit = match driving::press(ctx.app, close) {
        Ok(credit) => credit.drives("ColorPatternModel.close_gallery"),
        Err(why) => {
            ctx.expect(false, "pattern-gallery-closes", why);
            return;
        }
    };
    pump(200);
    let closed = ctx.expect(
        !model.get_gallery_open(),
        "pattern-gallery-closes",
        "Close left the preset gallery open",
    );
    credit.judge(closed);

    // An unsaved edit keeps the window open for the question, so the discard has one to close.
    let softness = if model.get_softness() > 0.5 { 0.2 } else { 0.8 };
    model.invoke_softness_changed(softness);
    pump(200);

    let credit = Credit::callback("ColorPatternModel.cancel");
    model.invoke_cancel();
    pump(200);
    let answered = ctx.expect(
        model.get_confirm_discard()
            || !harness_support::is_window_open(SecondaryWindow::ColorPattern),
        "pattern-cancel-answers",
        "Cancel neither asked about unsaved edits nor closed the Color Pattern window",
    );
    credit.judge(answered);

    let credit = Credit::callback("ColorPatternModel.discard_confirmed");
    let open = harness_support::is_window_open(SecondaryWindow::ColorPattern);
    model.invoke_discard_confirmed();
    pump(300);
    let gone = ctx.expect(
        open && !harness_support::is_window_open(SecondaryWindow::ColorPattern),
        "pattern-discard-closes",
        "the discard did not close an open Color Pattern window",
    );
    credit.judge(gone);
}

/// The damaged preset asks before it is deleted: Cancel keeps it, the confirmed delete removes it
/// and leaves the newer preset listed.
fn damaged_preset_asks_and_goes(ctx: &mut Ctx<'_>, model: &ColorPatternModel<'_>) {
    // The damaged preset asks first, and Cancel keeps it.
    let credit = Credit::callback("ColorPatternModel.preset_delete");
    model.invoke_preset_delete("Broken".into());
    pump(300);
    let asked = ctx.expect(
        model
            .get_preset_delete_prompt()
            .as_str()
            .contains("unreadable")
            && model.get_preset_delete_allowed(),
        "pattern-damaged-asks",
        format!(
            "the delete bar for the damaged preset reads '{}' (Delete offered: {})",
            model.get_preset_delete_prompt(),
            model.get_preset_delete_allowed()
        ),
    );
    credit.judge(asked);
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "damaged preset delete bar");
    let credit = Credit::callback("ColorPatternModel.preset_delete_cancelled");
    model.invoke_preset_delete_cancelled();
    pump(200);
    let kept = ctx.expect(
        model.get_preset_delete_prompt().is_empty()
            && has_tile(model, "Broken (unreadable)", "Broken"),
        "pattern-damaged-cancel",
        "Cancel on the delete bar did not close it with the damaged preset kept",
    );
    credit.judge(kept);

    // Confirmed, the damaged preset goes and the newer one stays listed.
    let asking = Credit::callback("ColorPatternModel.preset_delete");
    model.invoke_preset_delete("Broken".into());
    let asked_again = ctx.wait_for("Broken's delete question opens again", ANSWER_BOUND, || {
        !model.get_preset_busy()
            && model.get_preset_delete_allowed()
            && model.get_preset_delete_prompt().contains("Broken")
            && has_tile(model, "Broken (unreadable)", "Broken")
    });
    asking.judge(asked_again);
    if !asked_again {
        return;
    }
    let mark = harness_support::message_mark();
    let confirming = Credit::callback("ColorPatternModel.preset_delete_confirmed");
    model.invoke_preset_delete_confirmed();
    let deleted = ctx.wait_for("the stored Broken preset is deleted and Future is kept", ANSWER_BOUND, || {
        !model.get_preset_busy()
            && model.get_preset_delete_prompt().is_empty()
            && !has_tile(model, "Broken (unreadable)", "Broken")
            && has_tile(model, "Future (unreadable)", "Future")
            && harness_support::messages_since(mark).iter().any(|message| {
                message.kind == "info" && message.text == "Deleted the preset 'Broken'."
            })
    });
    confirming.judge(deleted);
}

/// The newer preset is refused with its own sentence, offers no Delete and stays listed.
fn newer_preset_is_refused(ctx: &mut Ctx<'_>, model: &ColorPatternModel<'_>) {
    // The newer preset is refused: its sentence, no Delete, and Cancel closes the bar.
    let credit = Credit::callback("ColorPatternModel.preset_delete");
    if !ctx.wait_for("the previous delete finishes", ANSWER_BOUND, || !model.get_preset_busy()) {
        credit.judge(false);
        return;
    }
    model.invoke_preset_delete("Future".into());
    pump(300);
    let refused = ctx.expect(
        model
            .get_preset_delete_prompt()
            .as_str()
            .contains("newer Pleochroma")
            && !model.get_preset_delete_allowed(),
        "pattern-newer-refused",
        format!(
            "the delete bar for the newer preset reads '{}' (Delete offered: {})",
            model.get_preset_delete_prompt(),
            model.get_preset_delete_allowed()
        ),
    );
    credit.judge(refused);
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "newer preset delete bar");
    let close = Control::element("PatternGallery::question_close")
        .in_window(SecondaryWindow::ColorPattern);
    let credit = match driving::press(ctx.app, close) {
        Ok(credit) => credit.drives("ColorPatternModel.preset_delete_cancelled"),
        Err(why) => {
            ctx.expect(false, "pattern-newer-kept", why);
            return;
        }
    };
    pump(200);
    let kept = ctx.expect(
        model.get_preset_delete_prompt().is_empty()
            && has_tile(model, "Future (unreadable)", "Future"),
        "pattern-newer-kept",
        "Close on the refusal did not close the bar with the newer preset kept",
    );
    credit.judge(kept);
}
