//! What the Layouts tab shows when a plan has ended.

mod replace;

use super::{
    Scenario, existing_install,
    planner_runs::{PlanRequest, set_block},
    rough_planner::{BLOCK_MM, layouts_signature, open_planner, plan_block_raw},
};
use crate::support::{self, Ctx, WindowView, app::pump};
use pleochroma_cut::{RoughPlanModel, RoughPlannerWindow, harness_effects::PlanEnd, harness_support};
use pleochroma_cut_core::rough_plan::saved::format::{LoadedPlan, parse_and_validate_plan};
use pleochroma_editor::guide::viewing_events::ROUGH_PLAN_FINISHED;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![
        Scenario {
            name: "planner_more_time_after_a_real_stop",
            seed: existing_install,
            run: more_time_after_a_real_stop,
        },
        Scenario {
            name: "planner_limit_field",
            seed: existing_install,
            run: limit_field,
        },
        Scenario {
            name: "planner_cancel_brings_everything_back",
            seed: existing_install,
            run: cancel_brings_everything_back,
        },
        Scenario {
            name: "planner_refresh_leaves_the_question_and_the_selection",
            seed: existing_install,
            run: refresh_leaves_the_question,
        },
        Scenario {
            name: "planner_opening_replaces_the_posed_results",
            seed: existing_install,
            run: opening_replaces_the_posed_results,
        },
        Scenario {
            name: "planner_an_opened_plan_drops_the_skipped_count",
            seed: existing_install,
            run: opened_plan_drops_the_skipped_count,
        },
        Scenario {
            name: "planner_a_failed_format_finishes_no_lesson",
            seed: existing_install,
            run: failed_format_finishes_no_lesson,
        },
    ];
    scenarios.extend(replace::scenarios());
    scenarios
}

/// Makes the block of 40 x 30 x 25 mm with a sphere of 2 mm in the far corner and waits for the
/// inclusion row; `false` when it never appeared.
fn block_with_a_sphere(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> bool {
    model.invoke_set_base(0);
    model.set_rough_x(BLOCK_MM[0].into());
    model.set_rough_y(BLOCK_MM[1].into());
    model.set_rough_z(BLOCK_MM[2].into());
    model.set_max_designs(3);
    model.set_max_stones(0);
    model.set_use_filter(false);
    model.invoke_base_field_committed();
    pump(250);
    // A sphere of 2 mm in the far corner gives the block a mesh, so the limit is armed.
    model.set_inclusion_kind_index(1);
    model.set_inclusion_size_x_mm("2".into());
    model.set_inclusion_x_mm("36".into());
    model.set_inclusion_y_mm("26".into());
    model.set_inclusion_z_mm("21".into());
    model.invoke_add_inclusion();
    ctx.wait_for(
        "the sphere is listed as an inclusion",
        Duration::from_secs(10),
        || model.get_inclusion_rows().row_count() == 1,
    )
}

fn has_stored_limit(seconds: u32) -> bool {
    std::fs::read_to_string(harness_support::settings_path()).is_ok_and(|file| {
        file.lines().filter_map(|line| line.split_once('=')).any(|(key, value)| {
            key.trim() == "plan_time_limit_secs" && value.trim().parse::<u32>() == Ok(seconds)
        })
    })
}

/// The time limit field appears with an inclusion, a wrong text stops Plan, and the typed limit
/// is the one the plan runs with and the one stored.
fn limit_field(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let shown = || {
        !WindowView::of("RoughPlannerWindow", &window)
            .by_label("Scan Plan Time Limit (s)")
            .is_empty()
    };
    model.invoke_set_base(0);
    model.set_rough_x(BLOCK_MM[0].into());
    model.set_rough_y(BLOCK_MM[1].into());
    model.set_rough_z(BLOCK_MM[2].into());
    model.invoke_base_field_committed();
    model.set_open_step(3);
    pump(250);
    ctx.expect(
        !shown() && !model.get_time_limit_applies(),
        "limit-field-without-mesh",
        "a plain block shows the time limit field",
    );
    if !block_with_a_sphere(ctx, &model) {
        return;
    }
    model.set_open_step(3);
    pump(250);
    ctx.expect(
        shown(),
        "limit-field-with-inclusion",
        "a block with an inclusion shows no time limit field",
    );
    model.set_time_limit_secs("abc".into());
    model.invoke_plan();
    pump(250);
    ctx.expect(
        model.get_error_text()
            == "Scan Plan Time Limit must be a whole number of seconds (0 = no limit)."
            && !model.get_running()
            && !model.get_confirm_replace_open(),
        "limit-field-wrong-text",
        format!("a wrong limit gives: {}", model.get_error_text()),
    );
    model.set_time_limit_secs("600".into());
    let fault = harness_support::end_next_plan_at_the_limit();
    model.invoke_plan();
    if !ctx.wait_for("the plan ends at its limit", Duration::from_secs(180), || {
        !model.get_running()
            && (model.get_results().row_count() > 0 || !model.get_error_text().is_empty())
    }) {
        return;
    }
    ctx.expect(
        fault.reached()
            && model.get_summary().contains("Stopped at the time limit (600 s)"),
        "limit-field-typed",
        format!("the typed limit was not used: {}", model.get_summary()),
    );
    if !ctx.wait_for("the settings file holds the limit 600", Duration::from_secs(5), || {
        has_stored_limit(600)
    }) {
        return;
    }
    plan_without_a_limit(ctx, &window);
}

/// A plan with the limit 0 runs, stores the 0 and keeps it in the field after a cancel.
fn plan_without_a_limit(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    model.set_time_limit_secs("0".into());
    let hold = harness_support::PLAN_WORKERS.block();
    let request = PlanRequest::send(window, || model.invoke_plan());
    if let Err(why) = request.replace() {
        ctx.expect(false, "limit-field-replace", why);
        return;
    }
    if !ctx.wait_for(
        "the plan without a limit starts its worker",
        Duration::from_secs(10),
        || model.get_running() && hold.waiting() == 1,
    ) {
        return;
    }
    if !ctx.wait_for(
        "the settings file holds the limit 0",
        Duration::from_secs(5),
        || has_stored_limit(0),
    ) {
        return;
    }
    model.invoke_cancel();
    drop(hold);
    if !ctx.wait_for(
        "the cancel ends the plan",
        Duration::from_secs(60),
        || request.is_over(),
    ) {
        return;
    }
    ctx.expect(
        request.ended() == Some(PlanEnd::Cancelled) && model.get_time_limit_secs() == "0",
        "limit-field-zero",
        format!("the plan ended {:?} and its field reads {}", request.ended(), model.get_time_limit_secs()),
    );
}

/// After a cancel the list from before is on screen complete: the same rows, the star and a
/// Save that works.
fn cancel_brings_everything_back(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if let Err(message) = plan_block_raw(&window, BLOCK_MM, 3, 0) {
        ctx.expect(
            false,
            "plan-runs",
            format!("planning a block failed: {message}"),
        );
        return;
    }
    let star = model.get_results().row_count() > 1;
    if star {
        model.invoke_toggle_keep(1);
    }
    model.invoke_stone_action(0, harness_support::stone_menu::POSE, "2".into());
    pump(500);
    let rows = layouts_signature(&window);
    model.invoke_select_group(0, 0);
    pump(250);
    let line = model.get_summary();
    let request = PlanRequest::send(&window, || model.invoke_plan());
    if let Err(why) = request.replace() {
        ctx.expect(false, "cancel-replace", why);
        return;
    }
    model.invoke_cancel();
    if !ctx.wait_for("the cancelled plan ends", Duration::from_secs(60), || {
        request.is_over()
    }) {
        return;
    }
    model.invoke_begin_save(false);
    pump(150);
    ctx.expect(
        request.ended() == Some(PlanEnd::Cancelled),
        "cancel-end",
        "the plan was not cancelled",
    );
    ctx.expect(
        layouts_signature(&window) == rows,
        "cancel-rows",
        "the rows changed after the cancel",
    );
    ctx.expect(
        model.get_selected_group() == 0,
        "cancel-design-row",
        "the selected design row is gone",
    );
    ctx.expect(
        model.get_summary() == line,
        "cancel-summary",
        format!("the summary became: {}", model.get_summary()),
    );
    ctx.expect(
        model.get_status_text() == "Planning cancelled.",
        "cancel-status",
        format!("the status line says: {}", model.get_status_text()),
    );
    ctx.expect(
        !star
            || model
                .get_results()
                .row_data(1)
                .is_some_and(|row| row.keep),
        "cancel-star",
        "the star of row 1 is gone",
    );
    ctx.expect(
        model.get_save_name_open() && model.get_error_text().is_empty(),
        "cancel-save",
        format!("Save says: {}", model.get_error_text()),
    );
}

/// A stone is turned, Plan is pressed, then the refreshed rows land: the replace question, the
/// selected design row and the line of the plan stay.
fn refresh_leaves_the_question(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if let Err(message) = plan_block_raw(&window, BLOCK_MM, 3, 0) {
        ctx.expect(
            false,
            "plan-runs",
            format!("planning a block failed: {message}"),
        );
        return;
    }
    model.invoke_select_group(0, 0);
    pump(250);
    let line = model.get_summary();
    let pictured = || {
        let rows = model.get_results();
        rows.row_count() > 0
            && (0..rows.row_count())
                .all(|at| rows.row_data(at).is_some_and(|row| row.has_thumbnail))
    };
    if !ctx.wait_for(
        "every layout has its picture",
        Duration::from_secs(30),
        pictured,
    ) {
        return;
    }
    let hold = harness_support::PLANNER_ROWS.hold_next();
    model.invoke_stone_action(0, harness_support::stone_menu::POSE, "2".into());
    if !ctx.wait_for("the rows wait at the gate", Duration::from_secs(30), || {
        hold.parked() == 1
    }) {
        return;
    }
    model.invoke_plan();
    pump(100);
    ctx.expect(
        model.get_confirm_replace_open(),
        "refresh-question",
        "Plan did not ask about the unsaved layouts",
    );
    hold.release();
    if !ctx.wait_for("the rows land", Duration::from_secs(10), || {
        !hold.kept().is_empty()
    }) {
        return;
    }
    ctx.expect(
        pictured(),
        "refresh-pictures",
        "a picture of a layout disappeared with the refresh",
    );
    ctx.expect(
        hold.kept() == [true],
        "refresh-kept",
        "the refreshed rows were dropped",
    );
    ctx.expect(
        model.get_confirm_replace_open(),
        "refresh-question-stays",
        "the refresh closed the replace question",
    );
    ctx.expect(
        model.get_selected_group() == 0,
        "refresh-design-row",
        "the refresh dropped the selected design row",
    );
    ctx.expect(
        model.get_summary() == line,
        "refresh-summary",
        format!("the summary became: {}", model.get_summary()),
    );
    let request = PlanRequest::send(&window, || model.invoke_confirm_replace(true));
    if !ctx.wait_for("the plan runs", Duration::from_secs(60), || {
        request.ended().is_some()
    }) {
        return;
    }
    ctx.expect(
        request.ended() == Some(PlanEnd::Finished),
        "refresh-plan",
        "the confirmed plan did not finish",
    );
}

/// A plan whose rows cannot be formatted keeps the list from before, says why and finishes no
/// lesson step.
fn failed_format_finishes_no_lesson(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if let Err(message) = plan_block_raw(&window, BLOCK_MM, 3, 0) {
        ctx.expect(
            false,
            "plan-runs",
            format!("planning a block failed: {message}"),
        );
        return;
    }
    let rows = layouts_signature(&window);
    let events = || {
        harness_support::tutorial_events()
            .iter()
            .filter(|name| *name == ROUGH_PLAN_FINISHED)
            .count()
    };
    let before = events();
    let fault = harness_support::fail_next_plan_format();
    let request = PlanRequest::send(&window, || model.invoke_plan());
    if let Err(why) = request.replace() {
        ctx.expect(false, "format-replace", why);
        return;
    }
    if !ctx.wait_for(
        "the plan with the failed format ends",
        Duration::from_secs(60),
        || request.is_over(),
    ) {
        return;
    }
    ctx.expect(
        fault.reached(),
        "format-fault",
        "the plan did not take the failing format",
    );
    ctx.expect(
        events() == before,
        "format-lesson",
        "a plan without layouts finished a lesson step",
    );
    ctx.expect(
        request.ended() == Some(PlanEnd::Failed),
        "format-end",
        "the plan did not end as failed",
    );
    ctx.expect(
        layouts_signature(&window) == rows,
        "format-rows",
        "the rows from before did not come back",
    );
    ctx.expect(
        model.get_error_text() == "Could not format the layouts.",
        "format-error",
        format!("the error line says: {}", model.get_error_text()),
    );
}

/// The saved plan `name` as the library stores it.
fn stored(name: &str) -> Option<LoadedPlan> {
    let library = rusqlite::Connection::open(harness_support::database_path()).ok()?;
    let payload: String = library
        .query_row(
            "SELECT payload FROM saved_rough_plans WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .ok()?;
    parse_and_validate_plan(&payload).ok()
}

/// Saves every result as `name` (a plan of that name left by an earlier scenario is replaced)
/// and returns it as stored.
fn save_as(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>, name: &str) -> Option<LoadedPlan> {
    model.invoke_begin_save(false);
    pump(150);
    model.set_save_name(name.into());
    model.invoke_confirm_save();
    if !ctx.wait_for("the plan is stored", Duration::from_secs(15), || {
        if model.get_confirm_overwrite_open() {
            model.invoke_confirm_overwrite(true);
        }
        !model.get_results_unsaved() && stored(name).is_some()
    }) {
        return None;
    }
    stored(name)
}

/// Opens the saved plan `name`, answering the replace question when `asks`, and waits for its
/// banner; `false` when a step did not happen.
fn open_saved_plan(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>, name: &str, asks: bool) -> bool {
    model.set_results_tab(1);
    let find = || {
        let plans = model.get_saved_plans();
        (0..plans.row_count())
            .filter_map(|at| plans.row_data(at))
            .find(|row| row.name == name)
            .map(|row| row.id)
    };
    if !ctx.wait_for("the saved plan is listed", Duration::from_secs(10), || {
        find().is_some()
    }) {
        return false;
    }
    let Some(id) = find() else {
        return false;
    };
    model.invoke_open_saved(id);
    if asks {
        if !ctx.wait_for("the replace question opens", Duration::from_secs(5), || {
            model.get_confirm_replace_open()
        }) {
            return false;
        }
        model.invoke_confirm_replace(true);
    }
    ctx.wait_for("the saved plan opens", Duration::from_secs(15), || {
        !model.get_loaded_banner().is_empty()
    })
}

/// Turns stone 0 of the first layout into the box pose 2; `false` when a step did not happen.
fn turn_first_stone(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> bool {
    model.invoke_select_result(0);
    let stone = || model.get_stone_rows().iter().find(|row| row.stone == 0);
    if !ctx.wait_for(
        "A's first layout lists stone 0 and offers its pose",
        Duration::from_secs(10),
        || model.get_selected_result() == 0 && stone().is_some_and(|row| row.can_pose),
    ) {
        return false;
    }
    let initial_pose = stone().map(|row| row.pose);
    if !ctx.expect(
        initial_pose.is_some_and(|pose| pose != 2),
        "open-initial-pose",
        format!("stone 0 started at pose {initial_pose:?}"),
    ) {
        return false;
    }
    model.invoke_stone_action(0, harness_support::stone_menu::POSE, "2".into());
    ctx.wait_for("stone 0 has the box pose 2", Duration::from_secs(10), || {
        model.get_selected_result() == 0 && stone().is_some_and(|row| row.pose == 2)
    })
}

fn plan_a_with_axis(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    set_block(window, ["36", "28", "22"]);
    let model = window.global::<RoughPlanModel>();
    if !ctx.wait_for("A's rough offers a crystal axis", Duration::from_secs(10), || {
        model.get_axis_available()
    }) {
        return false;
    }
    model.invoke_axis_fit_length();
    if !ctx.wait_for("the axis is set before planning A", Duration::from_secs(10), || {
        model.get_axis_set()
    }) {
        return false;
    }
    let ran = PlanRequest::send(window, || model.invoke_plan()).finish();
    ctx.expect(ran.is_ok(), "plan-runs", format!("planning A failed: {ran:?}"))
}

/// A saved plan opened over results with a posed stone is the plan that is shown, stays shown
/// and is saved.
fn opening_replaces_the_posed_results(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let sapphire = model.get_materials().iter()
        .position(|name| name.to_lowercase().contains("sapphire"));
    let Some(sapphire) = sapphire else {
        ctx.expect(false, "open-material", "the planner lists no Sapphire");
        return;
    };
    model.set_material_index(i32::try_from(sapphire).expect("a material position fits in i32"));
    if let Err(message) = plan_block_raw(&window, BLOCK_MM, 3, 0) {
        ctx.expect(false, "plan-runs", format!("planning B failed: {message}"));
        return;
    }
    let rows_b = layouts_signature(&window);
    let plan_b = save_as(ctx, &model, "Opened over posed B");
    if !ctx.expect(
        plan_b.as_ref().is_some_and(|plan| plan.model.orientation.is_none()),
        "open-b-saved", "plan B was not stored without an axis",
    ) || !plan_a_with_axis(ctx, &window) {
        return;
    }
    let rows_a = layouts_signature(&window);
    ctx.expect(
        rows_a != rows_b,
        "open-plans-differ",
        "the two plans cannot be told apart",
    );
    if !turn_first_stone(ctx, &model) {
        return;
    }
    if !open_saved_plan(ctx, &model, "Opened over posed B", true) {
        return;
    }
    ctx.expect(
        layouts_signature(&window) == rows_b,
        "open-rows",
        "the rows are not the opened plan's",
    );
    let stays = support::stays(
        "the opened plan stays on screen",
        Duration::from_secs(2),
        || layouts_signature(&window) == rows_b && !model.get_loaded_banner().is_empty(),
    );
    ctx.expect(stays.is_ok(), "open-stays", "the opened plan was replaced");
    ctx.expect(
        model.get_rough_x().parse::<f64>() == Ok(40.0)
            && model.get_rough_y().parse::<f64>() == Ok(30.0)
            && model.get_rough_z().parse::<f64>() == Ok(25.0),
        "open-size",
        "the size fields are not the opened plan's",
    );
    ctx.expect(
        !model.get_axis_set() && model.get_stone_rows().row_count() == 0,
        "open-pose",
        "the reopened axisless plan still shows the axis or stones of A",
    );
    let again = save_as(ctx, &model, "Opened over posed, saved again");
    let same = again
        .zip(plan_b)
        .is_some_and(|(again, b)| again.layouts == b.layouts && again.model == b.model);
    ctx.expect(same, "open-save", "the save does not hold the opened plan");
}

/// The note of an opened plan does not name the designs of another run.
fn opened_plan_drops_the_skipped_count(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if let Err(message) = plan_block_raw(&window, BLOCK_MM, 3, 0) {
        ctx.expect(
            false,
            "plan-runs",
            format!("planning a block failed: {message}"),
        );
        return;
    }
    if save_as(ctx, &model, "Skipped none").is_none() {
        return;
    }
    // The figure a run with twelve unusable designs leaves in the window.
    model.set_skipped_count(12);
    if !open_saved_plan(ctx, &model, "Skipped none", false) {
        return;
    }
    ctx.expect(
        model.get_skipped_count() == 0,
        "open-skipped",
        "the opened plan names skipped designs of another run",
    );
}

/// A plan that reaches its time limit after its first layouts lists them, says that it was
/// stopped and offers Plan Again with More Time.
fn more_time_after_a_real_stop(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&support::library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !block_with_a_sphere(ctx, &model) {
        return;
    }
    let fault = harness_support::end_next_plan_at_the_limit();
    model.invoke_plan();
    if !ctx.wait_for("the plan ends at its limit", Duration::from_secs(180), || {
        !model.get_running()
            && (model.get_results().row_count() > 0 || !model.get_error_text().is_empty())
    }) {
        return;
    }
    model.set_results_tab(0);
    pump(250);
    ctx.expect(
        fault.reached(),
        "plan-limit-fault",
        "the plan did not take the clock that ends it at its limit",
    );
    ctx.expect(
        model.get_error_text().is_empty(),
        "stopped-plan-error",
        format!("a stopped plan says: {}", model.get_error_text()),
    );
    ctx.expect(
        model.get_results().row_count() > 0,
        "stopped-plan-rows",
        "a stopped plan lists no layout",
    );
    ctx.expect(
        model.get_stopped_at_limit(),
        "stopped-plan-flag",
        "a stopped plan is not marked as stopped at the limit",
    );
    ctx.expect(
        model.get_summary().contains("Stopped at the time limit ("),
        "stopped-plan-summary",
        format!("the summary does not name the stop: {}", model.get_summary()),
    );
    ctx.expect(
        !WindowView::of("RoughPlannerWindow", &window)
            .by_label("Plan Again with More Time")
            .is_empty(),
        "stopped-plan-more-time",
        "Plan Again with More Time is not on screen",
    );
    replace::more_time_keeps_the_limit(ctx, &window);
    ctx.check_health("Rough Planner, a plan stopped at its limit");
}
