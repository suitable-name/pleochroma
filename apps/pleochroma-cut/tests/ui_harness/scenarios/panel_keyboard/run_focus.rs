//! The end of an Optimize run leaves the keyboard where it is: in the tier table and in a
//! number box, and only from the Cancel button, which the end takes away, it goes to Optimize.

use super::{LAPTOP_WIDTH, OPTIMIZE_TAB, check, is_shown, resize, tab};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    EditorModel, KeyboardHolder, MainWindow, OptimizeModel, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

use super::super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    design_helpers::tier_row,
    dialogs::click_center,
};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_end_of_a_run_leaves_the_keyboard_where_it_is",
            seed: existing_install,
            run: the_end_of_a_run_leaves_the_keyboard_where_it_is,
        },
        Scenario {
            name: "a_number_box_keeps_the_keyboard_through_a_run",
            seed: existing_install,
            run: a_number_box_keeps_the_keyboard_through_a_run,
        },
        Scenario {
            name: "cancel_hands_the_keyboard_to_optimize_once",
            seed: existing_install,
            run: cancel_hands_the_keyboard_to_optimize_once,
        },
    ]
}

/// A new design with the Optimize tab open and a search of `budget` tries.
fn optimize_tab(ctx: &mut Ctx<'_>, budget: &str) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    editor.set_inspector_tab(OPTIMIZE_TAB);
    editor.set_inspector_collapsed(false);
    editor.set_tier_table_collapsed(false);
    editor.set_optimize_budget_text(budget.into());
    ui.global::<OptimizeModel>().invoke_settings_edited();
    resize(ctx, LAPTOP_WIDTH).then_some(ui)
}

fn start(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
}

/// Waits for the run to end and lets the handlers of its end run.
fn ended(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let done = wait_until(Duration::from_mins(20), || !editor.get_optimize_running());
    check(ctx, done, LAPTOP_WIDTH, "the run ends");
    pump(300);
}

/// Whether Space starts a run; a run it starts is cancelled again.
fn space_starts_a_run(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    driving::stroke_for(ui.window(), " ", 60);
    let started = wait_until(Duration::from_secs(2), || editor.get_optimize_running());
    if started {
        editor.invoke_optimize_cancel();
        ended(ctx, ui);
    }
    started
}

/// Clicks the first tier row with the pointer, which hands the table the keyboard. `false` when
/// no row is shown.
fn click_first_row(ctx: &Ctx<'_>, ui: &MainWindow) -> bool {
    let row = tier_row(ctx.app, 1);
    let shown = row.is_some();
    if let Some(row) = row {
        click_center(ui, &row);
        pump(400);
    }
    shown
}

fn the_end_of_a_run_leaves_the_keyboard_where_it_is(ctx: &mut Ctx<'_>) {
    let Some(ui) = optimize_tab(ctx, "40") else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let found = click_first_row(ctx, &ui);
    check(ctx, found, LAPTOP_WIDTH, "the first tier row is shown");
    pump(200);
    start(&ui);
    ended(ctx, &ui);
    driving::stroke_for(ui.window(), Key::DownArrow, 60);
    check(
        ctx,
        editor.get_selected_tier_index() == 1,
        LAPTOP_WIDTH,
        "Down still moves in the tier table after a run",
    );
    ctx.check_health("the keyboard stays in the tier table");
}

/// Opens the Run settings and clicks into the box of the number of candidates.
fn click_candidates(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    if !is_shown(ctx, "Search Budget") {
        match driving::press(ctx.app, Control::named("Run Settings")) {
            Ok(credit) => {
                pump(300);
                credit.judge(is_shown(ctx, "Search Budget"));
            }
            Err(why) => check(
                ctx,
                false,
                LAPTOP_WIDTH,
                &format!("the Run settings open: {why}"),
            ),
        }
    }
    ui.global::<OptimizeModel>().set_candidates(1);
    pump(200);
    let candidates =
        Control::named("Number of Candidates to Keep").role(AccessibleRole::Spinbox);
    match driving::pointer_press(ctx.app, candidates) {
        Ok(credit) => credit.judge(matches!(
            harness_support::keyboard_holder(ui.window()),
            KeyboardHolder::Line | KeyboardHolder::Text
        )),
        Err(why) => check(
            ctx,
            false,
            LAPTOP_WIDTH,
            &format!("the candidates box is shown: {why}"),
        ),
    }
}

fn a_number_box_keeps_the_keyboard_through_a_run(ctx: &mut Ctx<'_>) {
    let Some(ui) = optimize_tab(ctx, "40") else {
        return;
    };
    click_candidates(ctx, &ui);
    start(&ui);
    ended(ctx, &ui);
    driving::stroke_for(ui.window(), Key::UpArrow, 60);
    check(
        ctx,
        ui.global::<OptimizeModel>().get_candidates() == 2,
        LAPTOP_WIDTH,
        "Up still counts in the candidates box after a run",
    );
    ctx.check_health("the keyboard stays in the number box");
}

fn cancel_hands_the_keyboard_to_optimize_once(ctx: &mut Ctx<'_>) {
    let Some(ui) = optimize_tab(ctx, "400") else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    click_candidates(ctx, &ui);
    start(&ui);
    pump(100);
    // Past the Polish row; Optimize is off while the run goes, so Cancel is next.
    tab(&ui);
    tab(&ui);
    ended(ctx, &ui);
    let started = space_starts_a_run(ctx, &ui);
    check(
        ctx,
        started,
        LAPTOP_WIDTH,
        "the keyboard went from Cancel to Optimize",
    );
    let found = click_first_row(ctx, &ui);
    check(ctx, found, LAPTOP_WIDTH, "the first tier row is shown");
    pump(200);
    start(&ui);
    ended(ctx, &ui);
    driving::stroke_for(ui.window(), Key::DownArrow, 60);
    check(
        ctx,
        editor.get_selected_tier_index() == 1,
        LAPTOP_WIDTH,
        "the next run takes the keyboard from nowhere else",
    );
    ctx.check_health("Cancel hands the keyboard over once");
}
