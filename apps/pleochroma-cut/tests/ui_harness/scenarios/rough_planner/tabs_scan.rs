//! The Rough Planner's tabs, menus and legend, the scan report and the click-everything pass.

use super::{
    BLOCK_MM, layouts_signature, open_planner, open_planner_raw, plan_block, plan_block_raw,
    save_all,
    steps::{on_screen, step_summary},
};
use crate::{
    scenarios::planner_runs::PlanRequest,
    support::{
        Ctx, HarnessApp, Profile, SecondaryWindow, app::pump, driving, effects::Credit,
        library_designs, relaunch_on_designs,
    },
};
use pleochroma_cut::{
    LibraryModel, RoughPlanModel, RoughPlannerWindow,
    harness_effects::judges::planner_runs::{
        CancelledPlan, MoreTime, cancel_problem, frames_asked, more_time_problem, placed_repair,
    },
    harness_routes::control::Control,
    harness_support,
};
use pleochroma_cut_core::rough_plan::mesh_io::fixtures::{bar_with_cavity_and_hole, obj_of};
use pleochroma_editor::rough_planner::library_link::label_for_result;
use slint::{ComponentHandle, Model};
use std::{collections::BTreeSet, fs, time::Duration};

mod pick;
mod saved_menu;
mod scan_card;
pub(super) use saved_menu::{
    an_open_delete_question_stays_with_its_plan_in_the_window,
    the_menu_of_a_saved_plan_keeps_its_plan_when_the_list_changes,
};
use saved_menu::{save_as, use_the_saved_plan_menu};
pub(super) use scan_card::scenarios as scan_card_scenarios;
use scan_card::scan_card_choose_file;

/// A planned and saved block: the legend picks a design and picking it again clears it, the
/// saved plan's menu renames, exports, opens (which also brings the Layouts tab back) and
/// deletes, and Plan Again with More Time doubles the time limit.
pub(super) fn planner_tabs_menus_legend(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) {
        return;
    }
    let model = window.global::<RoughPlanModel>();

    // The legend: a pick lights a design, the same pick clears it.
    model.invoke_select_result(0);
    pump(400);
    let before = model.get_legend_selected();
    let credit = Credit::callback("RoughPlanModel.legend_picked");
    model.invoke_legend_picked(0);
    let picked = ctx.wait_for("the legend picks a design", Duration::from_secs(5), || {
        model.get_legend_selected() != before
    });
    if picked {
        credit.judge(ctx.expect(
            model.get_legend_selected() == model.get_selected_group(),
            "legend-matches-design-row",
            format!(
                "the legend shows design {} but the design row {}",
                model.get_legend_selected(),
                model.get_selected_group()
            ),
        ));
        model.invoke_legend_picked(0);
        ctx.wait_for(
            "the second legend pick puts it back",
            Duration::from_secs(5),
            || model.get_legend_selected() == before,
        );
    } else {
        credit.failed();
    }

    pick::the_legend_and_the_filter_count_follow_at_once(ctx, &window);

    // The tabs and the saved plan's menu.
    if !save_all(ctx, &window) {
        return;
    }
    model.set_results_tab(1);
    pump(250);
    use_the_saved_plan_menu(ctx, &window);
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "saved plans tab");

    cancel_a_running_plan(ctx, &window);
    plan_again_with_more_time(ctx, &window);
    a_layout_shows_its_designs_in_the_library(ctx, &window);
    ctx.check_health("planner tabs, menus and legend");
}

/// The link "Show in Library" of the first layout narrows the main window's library to the
/// layout's designs; the menu of a design card selects one design and leaves the banner.
fn a_layout_shows_its_designs_in_the_library(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    model.set_results_tab(0);
    model.invoke_select_result(0);
    pump(400);
    let Some(layout) = model.get_results().row_data(0) else {
        ctx.expect(false, "planner-layout", "the plan has no layout");
        return;
    };
    let ids: BTreeSet<i32> = layout.groups.iter().map(|group| group.entry_id).collect();
    let ids: Vec<i32> = ids.into_iter().collect();
    let Some(first) = layout.groups.row_data(0) else {
        ctx.expect(false, "planner-layout", "the first layout has no design");
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();

    let credit = ctx.press_or_drive(
        Control::named("Show in Library: Layout 1").in_window(SecondaryWindow::RoughPlanner),
        |_| model.invoke_show_result_in_library(0),
    );
    let label = label_for_result(None, 1, ids.len());
    let seen = ctx.wait_for(
        "the library shows the designs of the first layout",
        Duration::from_secs(5),
        || library.get_id_filter_label().as_str() == label,
    );
    if let Some(credit) = credit {
        credit
            .drives("RoughPlanModel.show_result_in_library")
            .judge(seen);
    }
    ctx.expect(
        library.get_recent_import_filter().iter().collect::<Vec<i32>>() == ids,
        "layout-library-ids",
        "the library should show exactly the designs of the layout",
    );

    let menu = format!("Menu of {}", first.name);
    let item = format!("Show in Library: {}", first.name);
    let opened = ctx.press_or_drive(
        Control::named(&menu).in_window(SecondaryWindow::RoughPlanner),
        |_| {},
    );
    let chosen = ctx.press_or_drive(
        Control::named(&item).in_window(SecondaryWindow::RoughPlanner),
        |_| model.invoke_select_design(first.entry_id),
    );
    let selected = ctx.wait_for(
        "the card's menu selects its design",
        Duration::from_secs(5),
        || library.get_requested_entry_id() == first.entry_id,
    );
    for credit in [opened, chosen].into_iter().flatten() {
        credit.judge(selected);
    }
    ctx.expect(
        library.get_id_filter_label().as_str() == label,
        "layout-library-banner",
        "selecting one design should leave the banner of the layout",
    );
    if selected && let Err(why) = pick::design_card_menu_actions(ctx, window, &first) {
        ctx.expect(false, "planner-design-card-menu", why);
    }
}

/// Holds the plan worker, presses "Cancel the Plan" while it waits and lets it go: the run ends
/// as cancelled, without an error, and the layouts of the plan before stay.
fn cancel_a_running_plan(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    let layouts = layouts_signature(window);
    if !ctx.expect(
        !layouts.is_empty(),
        "cancel-setup",
        "there is no layout before the run",
    ) {
        return;
    }
    let hold = harness_support::PLAN_WORKERS.block();
    let request = PlanRequest::send(window, || model.invoke_plan());
    if model.get_confirm_replace_open()
        && let Err(why) = request.replace()
    {
        ctx.expect(false, "cancel-setup", why);
        return;
    }
    if !ctx.expect(model.get_running(), "cancel-setup", "Plan started no run")
        || !ctx.wait_for("the plan worker waits", Duration::from_secs(30), || {
            hold.waiting() == 1
        })
    {
        return;
    }
    let button = Control::named("Cancel the Plan").in_window(SecondaryWindow::RoughPlanner);
    let credit = match driving::press(ctx.app, button) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "cancel-button", why);
            drop(hold);
            ctx.wait_for("the plan has ended", Duration::from_secs(60), || {
                request.is_over()
            });
            return;
        }
    };
    hold.release();
    let ended = ctx.wait_for(
        "Cancel the Plan ends this run",
        Duration::from_secs(30),
        || request.is_over(),
    );
    let (after, error) = (layouts_signature(window), model.get_error_text());
    let problem = cancel_problem(&CancelledPlan {
        ended: request.ended(),
        before: &layouts,
        after: &after,
        error: &error,
    });
    let kept = ended && problem.is_none();
    if let Some(why) = problem {
        ctx.expect(false, "cancel-keeps-the-plan", why);
    }
    credit.judge(kept);
}

/// Stops a plan at its time limit: the block gets a sphere as an inclusion, which arms the
/// limit. `false` when a step did not happen.
fn stop_a_plan_at_its_limit(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> bool {
    model.set_inclusion_kind_index(1);
    model.set_inclusion_size_x_mm("2".into());
    model.set_inclusion_x_mm("36".into());
    model.set_inclusion_y_mm("26".into());
    model.set_inclusion_z_mm("21".into());
    model.invoke_add_inclusion();
    if !ctx.wait_for(
        "the sphere is listed as an inclusion",
        Duration::from_secs(10),
        || model.get_inclusion_rows().row_count() == 1 && !model.get_mesh_busy(),
    ) {
        return false;
    }
    let fault = harness_support::end_next_plan_at_the_limit();
    model.invoke_plan();
    pump(50);
    if model.get_confirm_replace_open() {
        model.invoke_confirm_replace(true);
    }
    let stopped = ctx.wait_for("the plan ends at its limit", Duration::from_secs(180), || {
        !model.get_running()
            && model.get_stopped_at_limit()
            && model.get_results().row_count() > 0
    });
    stopped
        && ctx.expect(
            fault.reached(),
            "plan-limit-fault",
            "the plan did not take the clock that ends it at its limit",
        )
}

/// Plan Again with More Time after a real stop: the new run starts, held before it works, with
/// twice the limit in the field and no mark of the stopped plan. The run is then cancelled.
fn plan_again_with_more_time(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    model.set_results_tab(0);
    if !stop_a_plan_at_its_limit(ctx, &model) {
        return;
    }
    pump(250);
    let limit = model.get_time_limit_secs().to_string();
    let hold = harness_support::PLAN_WORKERS.block();
    let button =
        Control::named("Plan Again with More Time").in_window(SecondaryWindow::RoughPlanner);
    let credit = match driving::press(ctx.app, button) {
        Ok(credit) => credit.drives("RoughPlanModel.plan_more_time"),
        Err(why) => {
            ctx.expect(false, "more-time-button", why);
            return;
        }
    };
    if model.get_confirm_replace_open() {
        model.invoke_confirm_replace(true);
    }
    ctx.wait_for("the longer plan waits", Duration::from_secs(30), || {
        hold.waiting() == 1
    });
    let after = model.get_time_limit_secs();
    let problem = more_time_problem(&MoreTime {
        limit_before: &limit,
        limit_after: &after,
        running: model.get_running(),
        stopped: model.get_stopped_at_limit(),
    });
    let started = problem.is_none();
    if let Some(why) = problem {
        ctx.expect(false, "plan-more-time", why);
    }
    credit.judge(started);
    // What the longer plan finds is not the question here.
    model.invoke_cancel();
    hold.release();
    ctx.wait_for("the longer plan has ended", Duration::from_secs(180), || {
        !model.get_running()
    });
}

/// The file name of the scan of [`planner_scan_report`].
const SCAN_FILE: &str = "bar_hole.obj";

/// A cube of 10 units with one of its twelve triangles left out: a hole too large to repair, so
/// the import takes the convex outline.
const CUBE_WITH_HOLE_OBJ: &str = "\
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
";

/// A scan: importing a bar with a small hole and a cavity fills the scan card (file, size,
/// verdict and an import report), the Rough step sums it up, Show turns the view to the filled
/// hole, the layer switches redraw, and re-reading the file in another unit changes its size.
pub(super) fn planner_scan_report(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let path = ctx.scratch_file(SCAN_FILE);
    let (points, triangles) = bar_with_cavity_and_hole();
    if fs::write(&path, obj_of(&points, &triangles)).is_err() {
        ctx.expect(false, "scan-file", "the scratch OBJ could not be written");
        return;
    }
    scan_card_choose_file(ctx, &window, &model);
    harness_support::queue_picker_path(&path);
    model.invoke_import_obj();
    let read = ctx.wait_for("the scan is read", Duration::from_secs(30), || {
        !model.get_mesh_busy()
            && model.get_scan_verdict() >= 0
            && model.get_scan_file().as_str() == SCAN_FILE
    });
    if !read {
        return;
    }
    ctx.expect(
        model.get_base_kind() == 3 && model.get_scan_file().as_str() == SCAN_FILE,
        "scan-card",
        format!(
            "the scan card should show {SCAN_FILE} on base kind 3, not {:?} on {}",
            model.get_scan_file(),
            model.get_base_kind()
        ),
    );
    ctx.expect(
        model.get_scan_verdict() == 0,
        "scan-verdict",
        format!(
            "the scan itself should be used: verdict {} ({:?})",
            model.get_scan_verdict(),
            model.get_scan_verdict_text()
        ),
    );
    ctx.expect(
        model.get_scan_size_text().as_str() == "100.0 \u{d7} 4.0 \u{d7} 4.0 mm",
        "scan-size",
        format!("the bar reads {:?}", model.get_scan_size_text()),
    );
    ctx.wait_for(
        "the Rough step sums up the scan",
        Duration::from_secs(5),
        || step_summary(&model, 0).starts_with(&format!("Scan {SCAN_FILE}")),
    );
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "scan report");

    if !show_the_filled_hole(ctx, &model) {
        return;
    }
    the_layer_switches_ask_for_a_new_picture(ctx, &model);
    the_file_in_centimeters_is_ten_times_as_large(ctx, &model);
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "scan re-read in centimeters");
    a_refused_scan_is_told_beside_the_report(ctx, &window, &model);
    ctx.check_health("planner scan report");
}

/// Show on the filled hole turns the view to it, with the problems layer on; `false` when the
/// report has no such row with a place.
fn show_the_filled_hole(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> bool {
    let findings: Vec<(String, bool)> = model
        .get_scan_findings()
        .iter()
        .map(|finding| (finding.text.to_string(), finding.has_place))
        .collect();
    let row = placed_repair(&findings)
        .and_then(|at| i32::try_from(at).map_err(|error| error.to_string()));
    let index = match row {
        Ok(index) => index,
        Err(why) => {
            ctx.expect(false, "scan-repair-has-a-place", why);
            return false;
        }
    };
    model.set_show_problems(false);
    let credit = Credit::callback("RoughPlanModel.finding_show");
    model.invoke_finding_show(index);
    pump(400);
    credit.judge(ctx.expect(
        model.get_show_problems() && model.get_view_mode() == 0,
        "scan-finding-show",
        "Show on a finding should switch the problems layer on in the rough view",
    ));
    true
}

/// The same file read in centimeters is ten times as large.
fn the_file_in_centimeters_is_ten_times_as_large(
    ctx: &mut Ctx<'_>,
    model: &RoughPlanModel<'_>,
) {
    let credit = Credit::callback("RoughPlanModel.rescan_units");
    model.invoke_rescan_units(1);
    let reread = ctx.wait_for(
        "re-reading the file in centimeters makes it ten times as large",
        Duration::from_secs(30),
        || {
            !model.get_mesh_busy()
                && model.get_scan_size_text().as_str() == "1000.0 \u{d7} 40.0 \u{d7} 40.0 mm"
        },
    );
    credit.judge(reread);
}

/// Waits until the newest picture of the planner's view is on screen: only then does a count of
/// the pictures asked for belong to what is done next.
fn the_view_is_drawn(ctx: &mut Ctx<'_>) -> bool {
    ctx.wait_for("the planner's view is drawn", Duration::from_secs(30), || {
        harness_support::rough_planner_view_unsettled().is_none()
    })
}

/// Switching the outline and problems layers asks for a new picture of the view.
fn the_layer_switches_ask_for_a_new_picture(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) {
    if !the_view_is_drawn(ctx) {
        return;
    }
    let asked_before = frames_asked(&harness_support::rough_planner_view_report());
    let toggles = Credit::callback("RoughPlanModel.view_toggles_changed");
    model.set_show_outline(true);
    model.invoke_view_toggles_changed();
    pump(300);
    model.set_show_problems(false);
    model.set_show_outline(false);
    model.invoke_view_toggles_changed();
    pump(300);
    let asked_after = frames_asked(&harness_support::rough_planner_view_report());
    toggles.judge(ctx.expect(
        matches!((asked_before, asked_after), (Some(earlier), Some(later)) if later > earlier),
        "view-toggles-redraw",
        format!("the switches should ask for a picture: {asked_before:?} then {asked_after:?}"),
    ));
}

/// A second file that is refused leaves the first scan's card and report, is named in a block
/// of its own, and Dismiss takes the block away.
fn a_refused_scan_is_told_beside_the_report(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    model: &RoughPlanModel<'_>,
) {
    let broken = ctx.scratch_file("broken.obj");
    if fs::write(&broken, "v 1 2").is_err() {
        ctx.expect(false, "scan-file", "the broken OBJ could not be written");
        return;
    }
    harness_support::queue_picker_path(&broken);
    model.invoke_import_obj();
    let refused = ctx.wait_for("the file is refused", Duration::from_secs(30), || {
        !model.get_mesh_busy() && !model.get_scan_refusal_text().is_empty()
    });
    if !refused {
        return;
    }
    pump(250);
    ctx.expect(
        model.get_scan_file().as_str() == SCAN_FILE
            && model.get_scan_findings().row_count() > 0
            && model.get_scan_refusal_file().as_str() == "broken.obj"
            && on_screen(window, "Dismiss"),
        "scan-refused",
        format!(
            "the first scan should stay beside the refused file, not {:?} and {:?}",
            model.get_scan_file(),
            model.get_scan_refusal_file()
        ),
    );
    let button = Control::named("Dismiss").in_window(SecondaryWindow::RoughPlanner);
    let dismiss = match driving::press(ctx.app, button) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            None
        }
    };
    let gone = ctx.expect(
        dismiss.is_some() && model.get_scan_refusal_text().is_empty(),
        "scan-refusal-dismiss",
        "Dismiss should take the refused file's block away",
    );
    if let Some(dismiss) = dismiss {
        dismiss
            .drives("RoughPlanModel.dismiss_scan_refusal")
            .judge(gone);
    }
}

/// Two file dialogs answer one after the other: the first file is read, the second is refused
/// with the reason, and the scan card shows the first one.
pub(super) fn planner_one_mesh_job(ctx: &mut Ctx<'_>) {
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let first = ctx.scratch_file("first.obj");
    let second = ctx.scratch_file("second.obj");
    // The second cube is twice the size of the first.
    let doubled = CUBE_WITH_HOLE_OBJ.replace("10", "20");
    if fs::write(&first, CUBE_WITH_HOLE_OBJ).is_err() || fs::write(&second, doubled).is_err() {
        ctx.expect(false, "scan-file", "a scratch OBJ could not be written");
        return;
    }
    harness_support::queue_picker_path(&first);
    harness_support::queue_picker_path(&second);
    model.invoke_import_obj();
    model.invoke_import_obj();
    ctx.wait_for(
        "the second file is refused while the first is read",
        Duration::from_secs(10),
        || {
            model.get_error_text().as_str()
                == "The rough is still being read or changed. Wait for it to finish first."
        },
    );
    ctx.wait_for("the first scan is read", Duration::from_secs(30), || {
        !model.get_mesh_busy() && model.get_scan_verdict() >= 0
    });
    ctx.expect(
        model.get_scan_file().as_str() == "first.obj",
        "scan-card",
        format!(
            "the scan card should show first.obj, not {:?}",
            model.get_scan_file()
        ),
    );
    ctx.check_health("planner one mesh job");
}

/// Click-everything over the planner in its result state (block rough, a finished plan). The
/// engine denies delete, remove and replace controls.
pub(super) fn planner_click_everything(ctx: &mut Ctx<'_>) {
    let profile: &Profile = ctx.profile;
    let seed = ctx.seed.clone();
    let designs = library_designs();
    let mut prepare = |app: &mut HarnessApp| {
        relaunch_on_designs(app, profile, &seed, &designs)?;
        let ui = app.ui().clone_strong();
        let window = open_planner_raw(&ui).ok_or_else(|| "the Rough Planner did not open".to_owned())?;
        plan_block_raw(&window, BLOCK_MM, 2, 0)
    };
    // `prepare` shuts down, seeds and launches by itself.
    ctx.smoke_secondary_launching(
        SecondaryWindow::RoughPlanner,
        "block and plan result",
        &mut prepare,
    );
    ctx.check_health("planner click-everything");
}
