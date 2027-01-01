//! Scenarios: the Plan and Save shortcuts take the size that is still being typed, a rough that
//! cannot be planned is refused before anything is given up, the figures of a new size arrive
//! when a stone is locked before they do, and an import is reported although a stone was locked
//! while its file was read.
//!
//! Ctrl+Enter and Ctrl+S of the Rough Planner are pressed in the planner's window while the
//! keyboard is in the size field, which was not left: the keys must take the typed size over (or
//! refuse it with its message).

use super::{
    Scenario, existing_install,
    planner_held_drag::planned,
    planner_runs::{
        PlanRequest, commit_width, open_ready_planner, save_plan_as, set_block,
    },
    rough_planner::layouts_signature,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    driving, effects::Credit, library_designs, reach,
    waits::WORKER,
};
use pleochroma_cut::{
    MessageModel, RoughPlanModel, RoughPlannerWindow,
    harness_effects::judges::planner::{stored_width_problem, width_problem},
    harness_routes::control::Control,
    harness_support,
};
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughModel,
    saved::fixtures::{plain_block, sample_layout, write},
};
use pleochroma_editor::rough_planner::{axis::stone::ACTION_LOCK, texts::model_text};
use slint::{ComponentHandle, Model, platform::Key};
use std::{
    fs,
    path::Path,
    time::Duration,
};
use uiprobe::AccessibleRole;

/// How long the design library stays held at most.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "planner_shortcuts_commit_the_pending_base",
            seed: existing_install,
            run: shortcuts_take_the_typed_size,
        },
        Scenario {
            name: "planner_plans_a_corrected_size",
            seed: existing_install,
            run: plans_a_corrected_size,
        },
        Scenario {
            name: "planner_refuses_an_impossible_rough_before_it_asks",
            seed: existing_install,
            run: refuses_an_impossible_rough_before_it_asks,
        },
        Scenario {
            name: "the_figures_arrive_when_a_stone_is_locked_meanwhile",
            seed: existing_install,
            run: the_figures_arrive_when_a_stone_is_locked_meanwhile,
        },
        Scenario {
            name: "a_text_that_is_no_number_leaves_the_cut_field_at_once",
            seed: existing_install,
            run: a_text_that_is_no_number_leaves_the_cut_field_at_once,
        },
        Scenario {
            name: "a_typed_depth_and_a_new_cut_are_two_undo_steps",
            seed: existing_install,
            run: a_typed_depth_and_a_new_cut_are_two_undo_steps,
        },
        Scenario {
            name: "an_import_is_reported_after_an_edit",
            seed: existing_install,
            run: an_import_is_reported_after_an_edit,
        },
    ]
}

/// A number field of a cut row in the planner window.
const fn cut_field(label: &str) -> Control<'_> {
    Control::named(label)
        .role(AccessibleRole::TextInput)
        .in_window(SecondaryWindow::RoughPlanner)
}

/// The planner with a 40 x 30 x 25 mm block and one cut of `kind`.
fn block_with_cut(ctx: &mut Ctx<'_>, kind: i32) -> Option<RoughPlannerWindow> {
    let window = ready_planner(ctx)?;
    let model = window.global::<RoughPlanModel>();
    set_block(&window, ["40", "30", "25"]);
    // A closed step builds no controls: the cut rows exist only while Shape Cuts is open.
    model.set_open_step(2);
    model.invoke_add_cut(kind);
    pump(300);
    let added = model.get_cuts().row_count() == 1;
    ctx.expect(added, "cut-added", "the cut was not added to the block")
        .then_some(window)
}

/// Brings `control` of the planner's left column into view; a finding when it cannot be.
fn reveal(ctx: &mut Ctx<'_>, control: Control<'_>) -> bool {
    // The first scroll area of the planner window is its left column.
    let reached = driving::scroll_to(ctx.app, "ScrollView", control);
    ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}"))
}

/// Types `text` over the cut field `label` and leaves the keyboard in it.
fn type_cut(ctx: &mut Ctx<'_>, label: &str, text: &str) -> Option<Credit> {
    if !reveal(ctx, cut_field(label)) {
        return None;
    }
    match driving::type_into(ctx.app, cut_field(label), text) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            None
        }
    }
}

/// Presses the planner button labelled `label`, which leaves the keyboard where it is.
fn press_in_planner(ctx: &mut Ctx<'_>, label: &str) -> Option<Credit> {
    let button = Control::named(label).in_window(SecondaryWindow::RoughPlanner);
    if !reveal(ctx, button) {
        return None;
    }
    match driving::press(ctx.app, button) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            None
        }
    }
}

fn a_text_that_is_no_number_leaves_the_cut_field_at_once(ctx: &mut Ctx<'_>) {
    const FIELD: &str = "Setback A (mm)";
    let Some(window) = block_with_cut(ctx, 0) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    for revision in 1..=2 {
        let Some(credit) = type_cut(ctx, FIELD, "abc") else {
            return;
        };
        driving::stroke(window.window(), Key::Return);
        pump(1);
        let shown = driving::field_text(ctx.app, cut_field(FIELD));
        let row = model.get_cuts().row_data(0);
        let back = row.as_ref().is_some_and(|row| {
            shown.as_deref() == Some(row.a.as_str())
                && row.error.is_empty()
                && row.revision == revision
        });
        credit.judge(back);
        if !ctx.expect(
            back,
            "bad-text-taken-back",
            format!("the field reads {shown:?}, the row is {row:?}"),
        ) {
            return;
        }
    }
    ctx.check_health("a text that is no number in a cut field");
}

/// The depth the first cut row shows.
fn first_depth(window: &RoughPlannerWindow) -> String {
    window
        .global::<RoughPlanModel>()
        .get_cuts()
        .row_data(0)
        .map_or_default(|row| row.depth.to_string())
}

/// Types 4 into the first depth field (a new face cut of this block is 3 deep), presses
/// `button` and undoes twice: first the change of the list, then the typed depth.
fn typed_depth_then(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, button: &str) -> bool {
    let model = window.global::<RoughPlanModel>();
    let old = first_depth(window);
    let rows = model.get_cuts().row_count();
    let Some(typed) = type_cut(ctx, "Depth (mm)", "4") else {
        return false;
    };
    let Some(pressed) = press_in_planner(ctx, button) else {
        typed.failed();
        return false;
    };
    let changed = model.get_cuts().row_count() != rows;
    pressed.judge(changed);
    model.invoke_undo_shape();
    pump(100);
    let list_back = model.get_cuts().row_count() == rows && first_depth(window) == "4";
    model.invoke_undo_shape();
    pump(100);
    let depth_back = first_depth(window) == old;
    typed.judge(list_back && depth_back);
    ctx.expect(
        changed && list_back && depth_back,
        "two-undo-steps",
        format!("'{button}': changed {changed}, first {list_back}, second {depth_back}"),
    )
}

fn a_typed_depth_and_a_new_cut_are_two_undo_steps(ctx: &mut Ctx<'_>) {
    let Some(window) = block_with_cut(ctx, 2) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !typed_depth_then(ctx, &window, "+Face") {
        return;
    }
    model.invoke_add_cut(2);
    pump(300);
    if !typed_depth_then(ctx, &window, "Delete Cut 2: Face") {
        return;
    }
    let rows = model.get_cuts().row_count();
    let mark = harness_support::message_mark();
    let Some(typed) = type_cut(ctx, "Depth (mm)", "abc") else {
        return;
    };
    let Some(pressed) = press_in_planner(ctx, "+Face") else {
        typed.failed();
        return;
    };
    let told = window.global::<MessageModel>().get_text();
    let kept = driving::field_text(ctx.app, cut_field("Depth (mm)"));
    let refused = model.get_cuts().row_count() == rows
        && kept.as_deref() == Some("abc")
        && told.starts_with("Cut 1: ");
    pressed.judge(refused);
    typed.judge(refused);
    if !ctx.expect(
        refused,
        "bad-text-stops-the-add",
        format!("the field reads {kept:?}, the planner says '{told}'"),
    ) {
        return;
    }
    ctx.expect_message(mark, "error", "Cut 1: Depth must be a number in mm.");
    let Some(delete) = press_in_planner(ctx, "Delete Cut 1: Face") else {
        return;
    };
    let removed = model.get_cuts().row_count() + 1 == rows;
    delete.judge(removed);
    ctx.expect(
        removed,
        "bad-row-can-be-deleted",
        "the delete button of the row with the bad text did not remove it",
    );
    ctx.check_health("a typed depth and changes of the cut list");
}

/// Imports `file` with the design library held, so that a stone is locked while the import
/// runs; then lets the import go on.
fn import_under_a_lock(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, file: &Path) -> bool {
    let model = window.global::<RoughPlanModel>();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return false;
    };
    harness_support::queue_picker_path(file);
    model.invoke_import_saved();
    if !ctx.wait_for("the import asks about the results", HOLD_LIMIT, || {
        model.get_confirm_replace_open()
    }) {
        return false;
    }
    model.invoke_confirm_replace(true);
    model.invoke_stone_action(0, ACTION_LOCK, "".into());
    pump(100);
    let still_locked = hold.still_held();
    drop(hold);
    ctx.expect(still_locked, "window-stays-free", "the lock waited for the library")
}

fn an_import_is_reported_after_an_edit(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    let good = ctx.scratch_file("later.psrd");
    let bad = ctx.scratch_file("junk.psrd");
    let written = fs::write(&good, write(&plain_block(), &[sample_layout()])).is_ok()
        && fs::write(&bad, "junk").is_ok();
    if !ctx.expect(written, "plan-files", "the plan files could not be written") {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    let messages = window.global::<MessageModel>();
    let shown = model.get_results().row_count();
    if !import_under_a_lock(ctx, &window, &good) {
        return;
    }
    if !ctx.wait_for("the import is told", HOLD_LIMIT, || {
        messages.get_text().starts_with("Imported the plan as")
    }) {
        return;
    }
    ctx.expect(
        model.get_results().row_count() == shown && model.get_loaded_banner().is_empty(),
        "old-layouts-stay",
        "the imported plan replaced the layouts that were edited meanwhile",
    );
    if !import_under_a_lock(ctx, &window, &bad) {
        return;
    }
    ctx.wait_for("the bad file is named", HOLD_LIMIT, || {
        model.get_error_text().contains("junk.psrd")
    });
    ctx.check_health("an import reported after an edit");
}

/// A size committed and a stone locked before its figures arrive: they arrive all the same.
fn the_figures_arrive_when_a_stone_is_locked_meanwhile(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let block = RoughBase::Block {
        x_mm: 50.0,
        y_mm: 30.0,
        z_mm: 25.0,
    };
    let Some(measure) = RoughModel::new(block, Vec::new()).measure().ok() else {
        ctx.expect(false, "block-fixture", "the block of the new size does not measure");
        return;
    };
    // Every readout starts with the volume, whatever the material.
    let volume = model_text(&measure, 0.0, "");
    commit_width(&window, "50");
    model.invoke_stone_action(0, ACTION_LOCK, "".into());
    let named = wait_until(Duration::from_secs(30), || {
        model.get_model_text().starts_with(volume.as_str())
    });
    ctx.expect(
        named,
        "figures-after-a-lock",
        format!(
            "the readout stayed '{}' instead of '{volume}'",
            model.get_model_text()
        ),
    );
    // A plan without a crystal axis lists no stone rows. That the lock took shows in Undo: it
    // takes the lock back and leaves the new size.
    model.invoke_undo_shape();
    ctx.expect(
        model.get_rough_x() == "50",
        "stone-locked",
        "the stone was not locked: Undo took back the size",
    );
    ctx.check_health("a lock while the rough is measured");
}

/// The planner, open with its materials; `None` with a finding.
fn ready_planner(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    match open_ready_planner(ctx.app) {
        Ok(window) => Some(window),
        Err(why) => {
            ctx.expect(false, "planner-opens", why);
            None
        }
    }
}

/// The size field of the rough's X side.
const ROUGH_X: Control<'static> = cut_field("Rough X (mm)");

/// Types `text` over the X size and leaves the keyboard in the field.
fn type_x(ctx: &mut Ctx<'_>, text: &str) -> Option<Credit> {
    match driving::type_into(ctx.app, ROUGH_X, text) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "size-field", why);
            None
        }
    }
}

/// Presses `keys` in the planner's window.
fn chord(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, keys: &str) {
    if let Err(finding) = uiprobe::view::press(window.window(), keys) {
        ctx.expect(false, "chord", finding.detail);
    }
}

/// The folded line of the Rough step.
fn rough_line(model: &RoughPlanModel<'_>) -> String {
    model
        .get_step_summary()
        .row_data(0)
        .map_or_default(|text| text.to_string())
}

/// A text that is no size is refused by Save and by Plan, and the layouts stay.
fn refuses_a_text(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let model = window.global::<RoughPlanModel>();
    let rows = layouts_signature(window);
    let Some(typed) = type_x(ctx, "abc") else {
        return false;
    };
    model.set_error_text("".into());
    chord(ctx, window, "Ctrl+S");
    pump(200);
    let save_refused = !model.get_save_name_open() && !model.get_error_text().is_empty();
    ctx.expect(
        save_refused,
        "save-refuses-pending-invalid-size",
        "Save opened the name row (or said nothing) while a size field held no number",
    );
    model.set_error_text("".into());
    chord(ctx, window, "Ctrl+Return");
    pump(300);
    let plan_refused = !model.get_running()
        && !model.get_error_text().is_empty()
        && layouts_signature(window) == rows;
    ctx.expect(
        plan_refused,
        "plan-refuses-pending-invalid-size",
        "Plan started, said nothing or replaced the layouts while a size field held no number",
    );
    typed.judge(save_refused && plan_refused);
    save_refused && plan_refused
}

/// Ctrl+S takes the typed 42 over as one undo step and stores the rough the layouts were planned
/// for.
fn save_takes_the_size(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let model = window.global::<RoughPlanModel>();
    let Some(typed) = type_x(ctx, "42") else {
        return false;
    };
    model.set_error_text("".into());
    chord(ctx, window, "Ctrl+S");
    pump(200);
    let opened = model.get_save_name_open() && model.get_error_text().is_empty();
    ctx.expect(
        opened,
        "save-commits-pending-size",
        format!("Save refused a valid typed size: {}", model.get_error_text()),
    );
    let taken = width_shows(ctx, &model, "save-takes-the-typed-size", "Save", "42");
    typed.judge(opened && taken);
    if !(opened && taken) {
        return false;
    }
    model.invoke_undo_shape();
    let undone = width_shows(ctx, &model, "typed-size-is-one-step", "Undo", "40");
    model.invoke_redo_shape();
    pump(200);
    let stored = save_plan_as(Some("Pending size")).map(|plan| {
        stored_width_problem("Save", plan.model.base.bounding_box_extents()[0], 40.0)
    });
    let problem = stored.unwrap_or_else(Some);
    ctx.expect(
        problem.is_none(),
        "save-keeps-the-planned-size",
        problem.unwrap_or_default(),
    ) && undone
}

/// Waits for the folded line of the Rough step to show `wanted` mm; the finding `check` says
/// what it reads instead.
fn width_shows(
    ctx: &mut Ctx<'_>,
    model: &RoughPlanModel<'_>,
    check: &str,
    step: &str,
    wanted: &str,
) -> bool {
    let wait_result = reach("the typed width", WORKER, || {
        width_problem(step, &rough_line(model), wanted).is_none()
    });
    let problem = width_problem(step, &rough_line(model), wanted).or_else(|| wait_result.err());
    ctx.expect(problem.is_none(), check, problem.unwrap_or_default())
}

/// Ctrl+Enter plans the typed 44.
fn plan_takes_the_size(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let Some(typed) = type_x(ctx, "44") else {
        return false;
    };
    let request = PlanRequest::send(window, || chord(ctx, window, "Ctrl+Return"));
    let ran = request.finish();
    typed.judge(ran.is_ok());
    if !ctx.expect(ran.is_ok(), "plan-runs-with-the-typed-size", format!("{ran:?}")) {
        return false;
    }
    let stored = save_plan_as(Some("Planned size")).map(|plan| {
        stored_width_problem("Plan", plan.model.base.bounding_box_extents()[0], 44.0)
    });
    let problem = stored.unwrap_or_else(Some);
    ctx.expect(
        problem.is_none(),
        "plan-takes-the-typed-size",
        problem.unwrap_or_default(),
    )
}

/// With a size typed into its field and not left, Ctrl+S and Ctrl+Enter refuse a text that is no
/// size and take a valid one over.
fn shortcuts_take_the_typed_size(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = ready_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    set_block(&window, ["40", "30", "25"]);
    model.set_max_designs(3);
    let first = PlanRequest::send(&window, || model.invoke_plan()).finish();
    if !ctx.expect(first.is_ok(), "plan-runs", format!("the first plan failed: {first:?}")) {
        return;
    }
    if !(refuses_a_text(ctx, &window)
        && save_takes_the_size(ctx, &window)
        && plan_takes_the_size(ctx, &window))
    {
        return;
    }
    ctx.check_health("planner shortcuts take the typed size");
}

/// A size refused once and corrected in its field is planned without leaving the field.
fn plans_a_corrected_size(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = ready_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    set_block(&window, ["40", "30", "25"]);
    let Some(wrong) = type_x(ctx, "abc") else {
        return;
    };
    chord(ctx, &window, "Ctrl+Return");
    pump(300);
    let refused = !model.get_running() && !model.get_error_text().is_empty();
    wrong.judge(refused);
    if !ctx.expect(refused, "plan-refuses-a-text", "Plan accepted a size that is no number") {
        return;
    }
    let Some(corrected) = type_x(ctx, "42") else {
        return;
    };
    let request = PlanRequest::send(&window, || chord(ctx, &window, "Ctrl+Return"));
    let ran = request.finish();
    corrected.judge(ran.is_ok());
    ctx.expect(ran.is_ok(), "plan-takes-the-correction", format!("{ran:?}"));
    ctx.check_health("planner plans a corrected size");
}

/// Presses the Plan button of the planner window.
fn press_plan(ctx: &mut Ctx<'_>) -> Option<Credit> {
    let button = Control::named("Plan").in_window(SecondaryWindow::RoughPlanner);
    match driving::press(ctx.app, button) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            None
        }
    }
}

/// Types `text` as the first cut's setback, applies it and waits until the model is judged:
/// with an error when `broken`, without one otherwise.
fn set_setback(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, text: &str, broken: bool) -> bool {
    let model = window.global::<RoughPlanModel>();
    let Some(typed) = type_cut(ctx, "Setback A (mm)", text) else {
        return false;
    };
    driving::stroke(window.window(), Key::Return);
    let judged = ctx.wait_for("the cut is judged", WORKER, || {
        model.get_model_error().is_empty() != broken
    });
    typed.judge(judged);
    judged
}

/// A rough its cut leaves nothing of is refused before the question about the unsaved layouts,
/// and planned once it is corrected.
fn refuses_an_impossible_rough_before_it_asks(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = ready_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    set_block(&window, ["40", "30", "25"]);
    model.set_max_designs(3);
    let first = PlanRequest::send(&window, || model.invoke_plan()).finish();
    if !ctx.expect(first.is_ok(), "plan-runs", format!("the first plan failed: {first:?}")) {
        return;
    }
    model.set_open_step(2);
    model.invoke_add_cut(0);
    pump(300);
    if !set_setback(ctx, &window, "1000", true) {
        return;
    }
    let rows = model.get_results().row_count();
    let mut pressed = None;
    let request = PlanRequest::send(&window, || pressed = press_plan(ctx));
    pump(300);
    let refused = !model.get_confirm_replace_open()
        && request.ended().is_none()
        && !model.get_error_text().is_empty()
        && model.get_error_text() == model.get_model_error()
        && model.get_results().row_count() == rows;
    let Some(pressed) = pressed else {
        return;
    };
    pressed.judge(refused);
    if !ctx.expect(
        refused,
        "impossible-rough-is-refused",
        format!(
            "replace question {}, error {:?}, model error {:?}",
            model.get_confirm_replace_open(),
            model.get_error_text(),
            model.get_model_error()
        ),
    ) || !set_setback(ctx, &window, "2", false)
    {
        return;
    }
    let mut pressed = None;
    let request = PlanRequest::send(&window, || pressed = press_plan(ctx));
    let ran = request.replace().and_then(|()| request.finish());
    if let Some(pressed) = pressed {
        pressed.judge(ran.is_ok());
    }
    ctx.expect(ran.is_ok(), "corrected-rough-is-planned", format!("{ran:?}"));
    ctx.check_health("planner refuses an impossible rough before it asks");
}
