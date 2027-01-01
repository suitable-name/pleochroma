//! A plan asked for over unsaved layouts, and the ends of a run: what is planned when the
//! question is answered, a cancel while the rows are prepared, a refused row thread and the
//! limit of Plan Again with More Time.

use super::{
    super::{
        Scenario, existing_install,
        planner_runs::{PlanRequest, SaveRequest},
        rough_planner::{BLOCK_MM, layouts_signature, open_planner, plan_block_raw},
    },
    open_saved_plan, save_as,
};
use crate::support::{self, Ctx, SecondaryWindow, app::pump, driving};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow, harness_effects::PlanEnd,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::rough_plan::{PlacedStone, RoughBase, saved::convert::locked_tail};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The refusal of a plan while a mesh is read or changed.
const MESH_BUSY: &str = "The rough is still being read or changed. Wait for it to finish first.";

/// A closed cube of 10 units.
const CUBE_OBJ: &str = "\
v 0 0 0
v 10 0 0
v 10 10 0
v 0 10 0
v 0 0 10
v 10 0 10
v 10 10 10
v 0 10 10
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 2 6
f 1 6 5
f 4 8 7
f 4 7 3
f 1 5 8
f 1 8 4
f 2 3 7
f 2 7 6
";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "planner_replace_plans_the_rough_on_screen",
            seed: existing_install,
            run: replace_plans_the_rough_on_screen,
        },
        Scenario {
            name: "planner_replace_checks_again",
            seed: existing_install,
            run: replace_checks_again,
        },
        Scenario {
            name: "planner_replace_after_an_edit",
            seed: existing_install,
            run: replace_after_an_edit,
        },
        Scenario {
            name: "planner_cancel_while_the_results_are_prepared",
            seed: existing_install,
            run: cancel_while_prepared,
        },
        Scenario {
            name: "planner_a_refused_row_thread_keeps_the_list",
            seed: existing_install,
            run: refused_row_thread_keeps_the_list,
        },
    ]
}

/// The planner with a plan of the block; `None` when a step did not happen.
fn planned_block(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return None;
    }
    let window = open_planner(ctx)?;
    if let Err(message) = plan_block_raw(&window, BLOCK_MM, 3, 0) {
        ctx.expect(
            false,
            "plan-runs",
            format!("planning a block failed: {message}"),
        );
        return None;
    }
    Some(window)
}

/// Presses Plan over the unsaved layouts and leaves the question open.
fn ask_to_plan(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> bool {
    model.invoke_plan();
    pump(100);
    ctx.expect(
        model.get_confirm_replace_open(),
        "replace-question",
        "Plan did not ask about the unsaved layouts",
    )
}

/// Waits for the end of the run of `request`.
fn plan_ended(ctx: &mut Ctx<'_>, request: &PlanRequest) -> bool {
    ctx.wait_for("the new plan ends", Duration::from_secs(60), || {
        request.is_over()
    })
}

/// The rough is changed under the question: the plan is of the rough on screen.
fn replace_plans_the_rough_on_screen(ctx: &mut Ctx<'_>) {
    let Some(window) = planned_block(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !ask_to_plan(ctx, &model) {
        return;
    }
    model.set_rough_x("20".into());
    model.invoke_base_field_committed();
    pump(250);
    let request = PlanRequest::send(&window, || model.invoke_confirm_replace(true));
    if !plan_ended(ctx, &request) {
        return;
    }
    ctx.expect(
        request.ended() == Some(PlanEnd::Finished),
        "replace-plan-end",
        "the confirmed plan did not finish",
    );
    let plan = save_as(ctx, &model, "Planned at the answer");
    let asked = RoughBase::Block {
        x_mm: 20.0,
        y_mm: 30.0,
        z_mm: 25.0,
    };
    let narrow = plan.is_some_and(|plan| plan.model.base == asked);
    ctx.expect(
        narrow,
        "replace-plan-rough",
        "the plan is not of the rough that was on screen at the answer",
    );
}

/// A mesh that is being read when Replace is pressed stops the plan. The read cannot end
/// before the answer: its landing needs the event loop, which is not run in between.
fn replace_checks_again(ctx: &mut Ctx<'_>) {
    let Some(window) = planned_block(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let path = ctx.scratch_file("late.obj");
    if std::fs::write(&path, CUBE_OBJ).is_err() {
        ctx.expect(false, "scan-file", "the scratch OBJ could not be written");
        return;
    }
    if !ask_to_plan(ctx, &model) {
        return;
    }
    let rows = model.get_results().row_count();
    harness_support::queue_picker_path(&path);
    model.invoke_import_obj();
    let busy = model.get_mesh_busy();
    model.invoke_confirm_replace(true);
    ctx.expect(busy, "replace-mesh-busy", "the mesh file is not being read");
    ctx.expect(
        model.get_error_text() == MESH_BUSY,
        "replace-mesh-refusal",
        format!("Replace during a mesh read says: {}", model.get_error_text()),
    );
    ctx.expect(
        !model.get_running() && model.get_results().row_count() == rows,
        "replace-mesh-kept",
        "Replace during a mesh read started a plan or dropped the layouts",
    );
    ctx.wait_for("the mesh is read", Duration::from_secs(30), || {
        !model.get_mesh_busy()
    });
}

const LOCK_REASON: &str = "Keep the original piece under the question";

fn plan_block_for_lock(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return None;
    }
    let window = open_planner(ctx)?;
    let model = window.global::<RoughPlanModel>();
    if let Err(why) = super::super::coverage::planner_axis::axis_set(&model) {
        ctx.expect(false, "replace-axis", why);
        return None;
    }
    model.set_max_designs(3);
    model.set_max_stones(0);
    let planned = PlanRequest::send(&window, || model.invoke_plan()).finish();
    if !ctx.expect(planned.is_ok(), "replace-source-plan", format!("{planned:?}")) {
        return None;
    }
    Some(window)
}

fn lock_first_stone(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> Option<PlacedStone> {
    model.invoke_select_result(0);
    let stone = || model.get_stone_rows().iter().find(|row| row.stone == 0);
    if !ctx.wait_for("the first layout shows its unlocked stone 0", Duration::from_secs(10), || {
        model.get_selected_result() == 0 && stone().is_some_and(|row| !row.locked)
    }) {
        return None;
    }
    let original = harness_support::planner_plan_contents()
        .and_then(|plan| plan.layouts.first()?.stones.first().copied());
    if !ctx.expect(original.is_some(), "replace-source-stone", "layout 0 had no placed stone")
        || !ask_to_plan(ctx, model)
    {
        return None;
    }
    model.invoke_stone_action(0, harness_support::stone_menu::LOCK, "".into());
    model.invoke_stone_action(0, harness_support::stone_menu::REASON, LOCK_REASON.into());
    let locked = ctx.wait_for("stone 0 is locked while the question is open", Duration::from_secs(10), || {
        model.get_confirm_replace_open() && model.get_selected_result() == 0
            && stone().is_some_and(|row| row.locked && row.reason == LOCK_REASON)
    });
    original.filter(|_| locked)
}

fn saved_lock(original: &PlacedStone) -> Result<(), String> {
    let save = SaveRequest::send(Some("Locked under the question"))?;
    if save.wait_answer()? {
        save.answer_replace(true)?;
    }
    let (plan, receipt) = save.finish()?;
    let path = harness_support::database_path();
    let path = path.to_str().ok_or("the library path is not valid UTF-8")?;
    let db = Database::new(Some(path)).map_err(|why| why.to_string())?;
    let choices = db.stone_choices(receipt.plan_id).map_err(|why| why.to_string())?;
    if plan.layouts.is_empty() || choices.len() != plan.layouts.len() {
        return Err(format!("expected one locked stone in every layout, got {choices:?}"));
    }
    for (layout_index, layout) in plan.layouts.iter().enumerate() {
        let stone = layout.stones.last().ok_or("the layout contains no stones")?;
        // The run weighs the kept piece in the current material, preserving its actual placement.
        let expected = PlacedStone { carat: stone.carat, ..*original };
        let matching_choice = choices.iter().any(|choice| {
            choice.layout_index as usize == layout_index
                && choice.stone_index as usize + 1 == layout.stones.len()
                && choice.locked
                && choice.reason == LOCK_REASON
        });
        if locked_tail(layout) != 1 || *stone != expected || !matching_choice {
            return Err(format!("layout {layout_index}: kept {stone:?}, expected {expected:?}; choices {choices:?}"));
        }
    }
    Ok(())
}

/// The button itself starts the plan after a stone was locked under the question.
fn replace_after_an_edit(ctx: &mut Ctx<'_>) {
    let Some(window) = plan_block_for_lock(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let Some(original) = lock_first_stone(ctx, &model) else {
        return;
    };
    let control = Control::named("Replace").in_window(SecondaryWindow::RoughPlanner);
    let mut pressed = None;
    let request = PlanRequest::send(&window, || pressed = Some(driving::press(ctx.app, control)));
    let credit = match pressed {
        Some(Ok(credit)) => credit,
        Some(Err(why)) => {
            ctx.expect(false, "replace-button", why);
            return;
        }
        None => return,
    };
    let ended = plan_ended(ctx, &request);
    let finished = ended && request.ended() == Some(PlanEnd::Finished);
    credit.judge(finished);
    ctx.expect(
        finished,
        "replace-after-edit",
        "one press of Replace did not plan after a stone was locked",
    );
    if !finished {
        return;
    }
    let locked = saved_lock(&original);
    ctx.expect(
        locked.is_ok(),
        "replace-after-edit-lock",
        locked.err().unwrap_or_default(),
    );
}

/// Cancel the Plan while the rows of a finished search are formatted.
fn cancel_while_prepared(ctx: &mut Ctx<'_>) {
    let Some(window) = planned_block(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let rows = layouts_signature(&window);
    if !ask_to_plan(ctx, &model) {
        return;
    }
    let hold = harness_support::PLAN_FORMAT_WORKERS.block();
    let request = PlanRequest::send(&window, || model.invoke_confirm_replace(true));
    if !ctx.wait_for("the run reaches Preparing and waits before formatting", Duration::from_secs(60), || {
        model.get_running()
            && model.get_stage() == "Preparing the layouts..."
            && hold.waiting() == 1
    }) {
        return;
    }
    model.invoke_cancel();
    drop(hold);
    if !ctx.wait_for("the cancel ends the plan", Duration::from_secs(60), || {
        request.is_over()
    }) {
        return;
    }
    ctx.expect(
        request.ended() == Some(PlanEnd::Cancelled),
        "cancel-prepared-end",
        "the plan was not cancelled",
    );
    ctx.expect(
        layouts_signature(&window) == rows,
        "cancel-prepared-rows",
        "the rows changed after the cancel",
    );
    ctx.expect(
        model.get_status_text() == "Planning cancelled.",
        "cancel-prepared-status",
        format!("the status line says: {}", model.get_status_text()),
    );
}

/// An opening whose row thread the system refuses says why and leaves the list; the next
/// opening works.
fn refused_row_thread_keeps_the_list(ctx: &mut Ctx<'_>) {
    const NAME: &str = "Refused rows";
    let Some(window) = planned_block(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if save_as(ctx, &model, NAME).is_none() {
        return;
    }
    if let Err(message) = plan_block_raw(&window, ["36", "28", "22"], 3, 0) {
        ctx.expect(false, "plan-runs", format!("planning failed: {message}"));
        return;
    }
    let rows = layouts_signature(&window);
    model.set_results_tab(1);
    let find = || {
        let plans = model.get_saved_plans();
        (0..plans.row_count())
            .filter_map(|at| plans.row_data(at))
            .find(|row| row.name == NAME)
            .map(|row| row.id)
    };
    if !ctx.wait_for("the saved plan is listed", Duration::from_secs(10), || {
        find().is_some()
    }) {
        return;
    }
    let Some(id) = find() else {
        return;
    };
    let fault = harness_support::refuse_next_thread("rough-plan-rows");
    model.invoke_open_saved(id);
    if !ctx.wait_for("the replace question opens", Duration::from_secs(5), || {
        model.get_confirm_replace_open()
    }) {
        return;
    }
    model.invoke_confirm_replace(true);
    if !ctx.wait_for("the refusal is shown", Duration::from_secs(10), || {
        !model.get_error_text().is_empty()
    }) {
        return;
    }
    ctx.expect(
        fault.reached()
            && model
                .get_error_text()
                .starts_with("The layouts could not be shown"),
        "refused-rows-text",
        format!("a refused row thread says: {}", model.get_error_text()),
    );
    ctx.expect(
        layouts_signature(&window) == rows
            && model.get_rough_x().parse::<f64>() == Ok(36.0)
            && model.get_loaded_banner().is_empty(),
        "refused-rows-list",
        "a refused row thread changed the list, the form or the banner",
    );
    if !open_saved_plan(ctx, &model, NAME, true) {
        return;
    }
    ctx.expect(
        model.get_error_text().is_empty(),
        "refused-rows-again",
        format!("the next opening says: {}", model.get_error_text()),
    );
}

/// Plan Again with More Time on a stopped list: Keep changes no limit, Replace plans with twice
/// the limit that stopped the list and keeps it.
pub(super) fn more_time_keeps_the_limit(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    let stored = |text: &str| {
        std::fs::read_to_string(harness_support::settings_path())
            .is_ok_and(|file| file.contains(text))
    };
    let press = |ctx: &mut Ctx<'_>| {
        let control = Control::named("Plan Again with More Time")
            .in_window(SecondaryWindow::RoughPlanner);
        match driving::press(ctx.app, control) {
            Ok(credit) => {
                let asked = model.get_confirm_replace_open();
                credit.drives("RoughPlanModel.plan_more_time").judge(asked);
                ctx.expect(asked, "more-time-question", "the button did not ask")
            }
            Err(why) => ctx.expect(false, "control-missing", why),
        }
    };

    if !press(ctx) {
        return;
    }
    model.invoke_confirm_replace(false);
    pump(250);
    ctx.expect(
        model.get_time_limit_secs() == "120"
            && !stored("plan_time_limit_secs = 240")
            && !model.get_running(),
        "more-time-keep",
        "Keep after Plan Again with More Time changed the limit or started a plan",
    );

    model.set_time_limit_secs("500".into());
    if !press(ctx) {
        return;
    }
    let fault = harness_support::end_next_plan_at_the_limit();
    let request = PlanRequest::send(window, || model.invoke_confirm_replace(true));
    if !ctx.wait_for("the longer plan ends", Duration::from_secs(180), || {
        request.is_over()
    }) {
        return;
    }
    ctx.expect(
        fault.reached()
            && model.get_time_limit_secs() == "240"
            && model.get_summary().contains("(240 s)"),
        "more-time-replace",
        format!(
            "the longer plan shows the field {} and: {}",
            model.get_time_limit_secs(),
            model.get_summary()
        ),
    );
    ctx.wait_for(
        "the settings file holds the limit 240",
        Duration::from_secs(5),
        || stored("plan_time_limit_secs = 240"),
    );
}
