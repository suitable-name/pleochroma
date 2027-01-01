//! Scenario: the answers to the stone buttons of the Rough Planner, with the real worker.
//!
//! A Re-Fit answers in its row although another step of the left column is open, and still does
//! after a design row and a weighed carat were set while it ran. A turn by hand goes on when a
//! design is chosen and ends when the stone is locked.
//!
//! By callback: opening the planner, the form, Plan, Re-Fit, Free Orientation, Lock and the
//! design row.

use super::{
    Scenario, coverage::planner_axis::design_selected_with_axis, existing_install,
    secondary_windows::wait_open,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    library_designs,
};
use pleochroma_cut::{RoughPlanModel, RoughPlannerWindow, harness_support};
use pleochroma_editor::rough_planner::axis::stone::{
    ACTION_FREE, ACTION_LOCK, ACTION_REFIT, FITTED_AGAIN_NOTE, FITTING_AGAIN_NOTE, NO_FIT_NOTE,
    TURN_NOTE,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a stone job may take here.
const JOB_WAIT: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "planner_stone_button_answers_in_its_row",
            seed: existing_install,
            run: answer_in_the_row,
        },
        Scenario {
            name: "planner_weight_typed_during_a_refit_leaves_no_note_behind",
            seed: existing_install,
            run: weight_during_a_refit,
        },
        Scenario {
            name: "planner_turn_survives_a_chosen_design",
            seed: existing_install,
            run: turn_and_lock,
        },
    ]
}

/// A planned sapphire layout with its crystal axis set, so the stone rows are listed. With
/// `max_stones`, no layout holds more stones than that.
fn planned_with_rows(ctx: &mut Ctx<'_>, max_stones: Option<i32>) -> Option<RoughPlannerWindow> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    ctx.app.ui().global::<RoughPlanModel>().invoke_open();
    let opened = wait_open(SecondaryWindow::RoughPlanner, true, 10);
    let window = harness_support::rough_planner_window().filter(|_| opened);
    ctx.expect(
        window.is_some(),
        "planner-opens",
        "the Rough Planner did not open",
    );
    let window = window?;
    let model = window.global::<RoughPlanModel>();
    if !ctx.wait_for("the materials are listed", JOB_WAIT, || {
        model.get_materials().row_count() > 0
    }) {
        return None;
    }
    if let Some(most) = max_stones {
        model.set_max_stones(most);
    }
    let made = design_selected_with_axis(&model);
    if !ctx.expect(
        made.is_ok(),
        "planner-axis-layout",
        made.err().unwrap_or_default(),
    ) {
        return None;
    }
    ctx.wait_for("the stone rows are listed", JOB_WAIT, || {
        model.get_stone_rows().row_count() > 0
    })
    .then_some(window)
}

/// The note of the first stone row and whether it is still worked on.
fn row_note(model: &RoughPlanModel<'_>) -> (String, bool) {
    model
        .get_stone_rows()
        .row_data(0)
        .map_or_default(|row| (row.note.to_string(), row.working))
}

/// Whether the text is on screen in the planner.
fn on_screen(text: &str) -> bool {
    Ctx::secondary_view(SecondaryWindow::RoughPlanner)
        .is_some_and(|view| view.by_label(text).into_iter().next().is_some())
}

fn ended(note: &str) -> bool {
    note == FITTED_AGAIN_NOTE || note == NO_FIT_NOTE
}

fn answer_in_the_row(ctx: &mut Ctx<'_>) {
    let Some(window) = planned_with_rows(ctx, None) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    // The Crystal Axis step is folded: the answer has to stand at the stone.
    model.set_open_step(3);
    pump(200);
    let axis_note = model.get_axis_note();
    model.invoke_stone_action(0, ACTION_REFIT, "".into());
    let (note, working) = row_note(&model);
    ctx.expect(
        working && note == FITTING_AGAIN_NOTE,
        "the-row-says-it-works",
        format!("{note:?}, working {working}"),
    );
    if !ctx.wait_for("the re-fit ends", JOB_WAIT, || !row_note(&model).1) {
        return;
    }
    let (note, _) = row_note(&model);
    ctx.expect(ended(&note), "the-row-says-how-it-ended", note.clone());
    ctx.expect(
        model.get_axis_note() == axis_note,
        "the-axis-step-keeps-its-note",
        model.get_axis_note().to_string(),
    );
    if let Some(view) = Ctx::secondary_view(SecondaryWindow::RoughPlanner)
        && let Some(fold) = view
            .by_label("Stones and the Crystal Axis")
            .into_iter()
            .next()
    {
        fold.invoke_accessible_default_action();
        pump(300);
    }
    ctx.expect(on_screen(&note), "the-note-is-on-screen", note.clone());
}

fn weight_during_a_refit(ctx: &mut Ctx<'_>) {
    let Some(window) = planned_with_rows(ctx, None) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.invoke_stone_action(0, ACTION_REFIT, "".into());
    model.invoke_select_group(0, 0);
    model.set_weighed_ct("8".into());
    model.invoke_base_field_committed();
    if !ctx.wait_for("the re-fit ends", JOB_WAIT, || !row_note(&model).1) {
        return;
    }
    let (note, _) = row_note(&model);
    ctx.expect(ended(&note), "no-note-is-left-behind", note);
}

fn turn_and_lock(ctx: &mut Ctx<'_>) {
    // One stone per layout, so it can be turned by hand, and an axis, so it has a row.
    let Some(window) = planned_with_rows(ctx, Some(1)) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.invoke_stone_action(0, ACTION_FREE, "".into());
    if !ctx.wait_for("the stone can be turned", JOB_WAIT, || {
        model.get_free_stone() == 0
    }) {
        return;
    }
    model.invoke_select_group(0, 0);
    pump(200);
    ctx.expect(
        model.get_free_stone() == 0,
        "a-chosen-design-keeps-the-turn",
        "the turn ended",
    );
    let (turning_note, _) = row_note(&model);
    ctx.expect(
        turning_note == TURN_NOTE,
        "the-row-says-how-to-turn",
        turning_note,
    );
    model.invoke_stone_action(0, ACTION_LOCK, "".into());
    let over = wait_until(JOB_WAIT, || model.get_free_stone() == -1);
    let (note, _) = row_note(&model);
    ctx.expect(
        over && note.is_empty(),
        "a-lock-ends-the-turn",
        format!("free stone {}, note {note:?}", model.get_free_stone()),
    );
}
