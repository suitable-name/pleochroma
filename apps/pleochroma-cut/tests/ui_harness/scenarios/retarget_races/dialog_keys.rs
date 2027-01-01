//! Escape, Enter and a press beside the card of the wired Retarget dialog.

use super::super::{
    Scenario,
    drag_gestures::{press_at, release_at, step_count},
    editor::solved_template,
    existing_install,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{MainWindow, RetargetModel};
use slint::ComponentHandle;
use std::time::Duration;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "escape_and_enter_of_the_retarget_dialog",
        seed: existing_install,
        run: escape_and_enter_of_the_retarget_dialog,
    }]
}

/// Opens the dialog and waits until its change is valid.
fn open_valid(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ui.global::<RetargetModel>().invoke_open();
    wait_for_valid(ctx, ui)
}

/// Waits for a valid verdict; the pause lets a delayed check start first.
fn wait_for_valid(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<RetargetModel>();
    pump(300);
    ctx.wait_for("the change is valid", Duration::from_secs(60), || {
        model.get_validity_state() == 2
    })
}

/// Enter applies a changed target as one undo step and closes the dialog.
fn enter_applies(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let steps = step_count(ui);
    let model = ui.global::<RetargetModel>();
    if !open_valid(ctx, ui) {
        return false;
    }
    model.set_target_ri_override_text("2.0".into());
    model.invoke_proposal_changed();
    if !wait_for_valid(ctx, ui) {
        return false;
    }
    ctx.press("Return");
    pump(300);
    let after = step_count(ui);
    ctx.expect(
        !model.get_is_open() && after == steps + 1,
        "retarget-enter-applies",
        format!(
            "open {}, {steps} steps before, {after} after",
            model.get_is_open()
        ),
    )
}

/// While a search runs neither Escape nor a press beside the card closes the dialog.
fn a_search_keeps_the_dialog(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<RetargetModel>();
    if !open_valid(ctx, ui) {
        return;
    }
    model.set_mode_index(1);
    model.invoke_proposal_changed();
    pump(300);
    ctx.wait_for("the Optimize check ends", Duration::from_secs(60), || {
        model.get_validity_state() != 1
    });
    // The longest search, so that it still runs while the keys are pressed.
    model.set_effort_index(2);
    model.invoke_search();
    if !ctx.wait_for("the search runs", Duration::from_secs(10), || {
        model.get_is_busy()
    }) {
        return;
    }
    ctx.press("Escape");
    press_at(ui, 5.0, 5.0);
    release_at(ui, 5.0, 5.0);
    ctx.expect(
        model.get_is_open(),
        "retarget-busy-stays",
        "the dialog closed while its search ran",
    );
    model.invoke_cancel_optimize();
    ctx.wait_for("the search ends", Duration::from_mins(20), || {
        !model.get_is_busy()
    });
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !model.get_is_open(),
        "retarget-escape-closes",
        "Escape did not close the dialog after the search",
    );
}

/// The wired dialog: Enter applies, a search holds it open, Escape leaves the comparison.
fn escape_and_enter_of_the_retarget_dialog(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !enter_applies(ctx, &ui) {
        return;
    }
    a_search_keeps_the_dialog(ctx, &ui);
    let model = ui.global::<RetargetModel>();
    model.set_compare_open(true);
    pump(150);
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !model.get_compare_open(),
        "retarget-compare-escape",
        "Escape did not close the comparison",
    );
    ctx.check_health("Retarget dialog keys");
}
