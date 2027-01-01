//! The keyboard of the Rough Planner in the wired window: a choice in one of its menus, or a
//! button that removes itself, leaves a place that takes the next key.

use super::{Scenario, coverage::planner_axis, existing_install, rough_planner::open_planner};
use crate::support::{
    Ctx, FixtureDesign, SecondaryWindow, WindowView, app::pump, driving, library_designs, reach,
    seed_library,
};
use pleochroma_cut::{
    KeyboardHolder, RoughPlanModel, RoughPlannerWindow,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_ui_units::{element_holds_keyboard, keys};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::{collections::BTreeSet, fs, time::Duration};

/// A closed cube of 10 units, the scan of the scan card's menu.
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

/// The pieces of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "escape_cancels_the_pick_that_a_menu_started",
            seed: existing_install,
            run: escape_cancels_the_pick_that_a_menu_started,
        },
        Scenario {
            name: "no_choice_in_the_planner_leaves_it_without_a_keyboard",
            seed: existing_install,
            run: no_choice_in_the_planner_leaves_it_without_a_keyboard,
        },
        Scenario {
            name: "the_legend_overflow_picks_the_stored_layout_group",
            seed: existing_install,
            run: the_legend_overflow_picks_the_stored_layout_group,
        },
    ]
}

/// The first element of the planner labelled `label`.
fn labelled(
    window: &RoughPlannerWindow,
    label: &str,
) -> Option<pleochroma_cut_ui_units::ElementHandle> {
    WindowView::of("RoughPlannerWindow", window)
        .by_label(label)
        .into_iter()
        .next()
}

/// Presses Tab until the control labelled `label` holds the keyboard; a finding when it never
/// does.
fn tab_to(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, label: &str) -> bool {
    let mut reached = false;
    for _ in 0..80 {
        if labelled(window, label).is_some_and(|element| element_holds_keyboard(window, &element)) {
            reached = true;
            break;
        }
        keys(window, "Tab");
        pump(30);
    }
    ctx.expect(
        reached,
        "planner-tab-to",
        format!("Tab never reached {label:?}"),
    )
}

/// The keyboard has a place, and Ctrl+O shows the saved plans.
fn expect_home(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, after: &str) {
    let model = window.global::<RoughPlanModel>();
    pump(150);
    ctx.expect(
        harness_support::keyboard_holder(window.window()) != KeyboardHolder::Nothing,
        "planner-keyboard",
        format!("no element holds the keyboard after {after}"),
    );
    let tab = model.get_results_tab();
    model.set_results_tab(0);
    pump(50);
    keys(window, "Ctrl+O");
    pump(150);
    ctx.expect(
        model.get_results_tab() == 1,
        "planner-shortcut",
        format!("Ctrl+O did nothing after {after}"),
    );
    model.set_results_tab(tab);
    pump(150);
}

/// A left click on the title of the window, beside every menu.
fn press_beside(window: &RoughPlannerWindow) {
    let position = LogicalPosition::new(200.0, 20.0);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        window.window().dispatch_event(event);
    }
    pump(100);
}

/// Opens the menu of the control `label`, closes it with Escape, opens it again and closes it
/// with a press beside it.
fn open_and_close(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, label: &str) {
    for way in ["Escape", "a press beside it"] {
        let Some(button) = labelled(window, label) else {
            ctx.expect(false, "control-missing", format!("there is no {label:?}"));
            return;
        };
        button.invoke_accessible_default_action();
        pump(200);
        if way == "Escape" {
            keys(window, "Escape");
        } else {
            press_beside(window);
        }
        expect_home(ctx, window, &format!("the menu of {label:?} closed by {way}"));
    }
}

/// Tabs to the control `label` and presses it with Space.
fn space_on(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, label: &str) {
    if tab_to(ctx, window, label) {
        keys(window, "Space");
        expect_home(ctx, window, label);
    }
}

fn escape_cancels_the_pick_that_a_menu_started(ctx: &mut Ctx<'_>) {
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let axis = planner_axis::axis_set(&model);
    if !ctx.expect(axis.is_ok(), "planner-axis", format!("{axis:?}")) {
        return;
    }
    model.invoke_add_cut(0);
    pump(300);
    if !tab_to(ctx, &window, "Find the Axis") {
        return;
    }
    keys(&window, "Space");
    pump(150);
    keys(&window, "Return");
    pump(150);
    ctx.expect(
        model.get_axis_pick() == 1,
        "axis-menu-pick",
        "Return in the menu should start Align to Face",
    );
    keys(&window, "Escape");
    pump(150);
    ctx.expect(
        model.get_axis_pick() == 0,
        "axis-pick-escape",
        "Escape should cancel the pick",
    );
    if !tab_to(ctx, &window, "Find the Axis") {
        return;
    }
    keys(&window, "Space");
    pump(150);
    keys(&window, "Escape");
    pump(150);
    keys(&window, "Ctrl+Z");
    ctx.wait_for(
        "Ctrl+Z takes the added cut back",
        Duration::from_secs(10),
        || model.get_cuts().row_count() == 0,
    );
    ctx.check_health("planner axis menu");
}

/// The five menus, each opened and closed both ways.
fn the_menus_give_the_keyboard_back(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let model = window.global::<RoughPlanModel>();
    open_and_close(ctx, window, "Find the Axis");

    model.invoke_add_cut(0);
    model.set_open_step(2);
    pump(400);
    open_and_close(ctx, window, "Edge of the Cut");

    model.invoke_plan();
    ctx.wait_for("the plan ends", Duration::from_secs(120), || {
        !model.get_running() && model.get_results().row_count() > 0
    });
    model.set_results_tab(0);
    model.invoke_select_result(0);
    pump(400);
    let design = model
        .get_results()
        .row_data(0)
        .and_then(|layout| layout.groups.row_data(0))
        .map(|group| group.name.to_string());
    let Some(design) = design else {
        ctx.expect(false, "planner-layout", "the plan has no design");
        return false;
    };
    open_and_close(ctx, window, &format!("Menu of {design}"));
    true
}

/// Keep and Replace of the replace question, and the Cancel of a pick.
fn the_questions_give_the_keyboard_back(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    for answer in ["Keep", "Replace"] {
        model.invoke_plan();
        if ctx.wait_for(
            "the replace question shows",
            Duration::from_secs(10),
            || model.get_confirm_replace_open(),
        ) {
            space_on(ctx, window, answer);
        }
        ctx.wait_for("the plan is at rest", Duration::from_secs(120), || {
            !model.get_running()
        });
    }
    model.set_open_step(1);
    let before = (model.get_axis_tilt(), model.get_axis_azimuth(), model.get_axis_second());
    model.invoke_axis_pick_start(1);
    if !ctx.wait_for("the planner awaits a face", Duration::from_secs(5), || {
        model.get_axis_pick() == 1
    }) {
        return;
    }
    let cancel = Control::named("Cancel the Pick").in_window(SecondaryWindow::RoughPlanner)
        .inside_component("AxisPanel");
    match driving::press(ctx.app, cancel) {
        Ok(credit) => credit.judge(ctx.wait_for("Cancel leaves the crystal axis intact", Duration::from_secs(5), || {
            model.get_axis_pick() == 0
                && (model.get_axis_tilt(), model.get_axis_azimuth(), model.get_axis_second()) == before
                && window.window().is_visible()
        })),
        Err(why) => {
            ctx.expect(false, "planner-cancel-pick", why);
        }
    }
    expect_home(ctx, window, "Cancel the Pick");
}

/// The x of a cut row and Restore of an excluded design.
fn the_rows_that_go_give_the_keyboard_back(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    model.set_open_step(2);
    pump(300);
    if let Some(cut) = model.get_cuts().row_data(0) {
        space_on(ctx, window, &format!("Delete Cut 1: {}", cut.title));
    }

    let design = model
        .get_results()
        .row_data(0)
        .and_then(|layout| layout.groups.row_data(0));
    let Some(design) = design else {
        ctx.expect(false, "planner-layout", "the plan has no design to exclude");
        return;
    };
    model.invoke_toggle_exclude(design.entry_id);
    if !ctx.wait_for("the design is excluded", Duration::from_secs(10), || {
        model.get_excluded_count() > 0
    }) {
        return;
    }
    model.set_open_step(3);
    model.set_excluded_open(true);
    pump(400);
    if let Some(name) = model.get_excluded_names().row_data(0) {
        space_on(ctx, window, &format!("Restore {name} to Planning"));
    }
}

/// A scan and a saved plan, for their menus.
fn the_scan_and_saved_menus_give_the_keyboard_back(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
) {
    let model = window.global::<RoughPlanModel>();
    model.invoke_begin_save(false);
    pump(150);
    model.set_save_name("Menus".into());
    model.invoke_confirm_save();
    if ctx.wait_for("the plan is saved", Duration::from_secs(15), || {
        model.get_saved_plans().row_count() > 0
    }) {
        model.set_results_tab(1);
        pump(300);
        open_and_close(ctx, window, "Menu of Menus");
    }

    let path = ctx.scratch_file("menus_cube.obj");
    if !ctx.expect(
        fs::write(&path, CUBE_OBJ).is_ok(),
        "scan-file",
        "the scratch OBJ could not be written",
    ) {
        return;
    }
    harness_support::queue_picker_path(&path);
    model.invoke_import_obj();
    if ctx.wait_for("the scan is read", Duration::from_secs(30), || {
        !model.get_mesh_busy() && model.get_scan_verdict() >= 0
    }) {
        model.set_open_step(0);
        pump(400);
        open_and_close(ctx, window, "Scan Menu");
    }
}

fn no_choice_in_the_planner_leaves_it_without_a_keyboard(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let axis = planner_axis::axis_set(&model);
    if !ctx.expect(axis.is_ok(), "planner-axis", format!("{axis:?}")) {
        return;
    }
    if the_menus_give_the_keyboard_back(ctx, &window) {
        the_questions_give_the_keyboard_back(ctx, &window);
        the_rows_that_go_give_the_keyboard_back(ctx, &window);
        the_scan_and_saved_menus_give_the_keyboard_back(ctx, &window);
    }
    ctx.check_health("planner menus and the keyboard");
}

const LEGEND_PLAN: &str = "Six Designs for the Legend";
const LEGEND_WAIT: Duration = Duration::from_secs(30);

/// Six different built-in designs, imported only into this scenario's temporary library.
fn legend_designs() -> Result<Vec<FixtureDesign>, String> {
    use pleochroma_cut_core::{Design, templates::TEMPLATES};
    use pleochroma_formats::asc::to_asc_string;

    TEMPLATES.iter().enumerate().filter(|(index, _)| [0, 3, 4, 5, 6, 7].contains(index))
        .zip(["legend-round.asc", "legend-simple.asc", "legend-rich.asc",
            "legend-oval.asc", "legend-cushion.asc", "legend-emerald.asc"])
        .map(|((_, spec), file_name)| {
            let design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
            let mut schedule = design.to_asc_schedule().map_err(|why| why.to_string())?;
            schedule.headers = vec![spec.name.to_owned()];
            let asc = to_asc_string(&schedule).map_err(|why| why.to_string())?;
            Ok(FixtureDesign { title: spec.name, file_name, asc })
        })
        .collect()
}

fn the_legend_overflow_picks_the_stored_layout_group(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("six real designs in one saved plan", |profile| {
        seed_library(profile, &legend_designs()?)?;
        let path = harness_support::database_path();
        if !profile.contains(&path) {
            return Err("the legend plan must be stored in this scenario's library".to_owned());
        }
        let path = path.to_str().ok_or("the legend plan's library path is not UTF-8")?;
        pleochroma_cut::gui::harness_seed_legend_plan(path, LEGEND_PLAN)
    }) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if let Err(why) = pick_overflow_entries(ctx, &window) {
        ctx.expect(false, "planner-legend-overflow", why);
    }
    ctx.check_health("the stored layout's legend overflow");
}

fn pick_overflow_entries(ctx: &Ctx<'_>, window: &RoughPlannerWindow) -> Result<(), String> {
    let model = window.global::<RoughPlanModel>();
    reach("the legend plan is listed", LEGEND_WAIT, || {
        model.get_saved_plans().iter().any(|plan| plan.name.as_str() == LEGEND_PLAN)
    })?;
    let saved = model.get_saved_plans().iter().find(|row| row.name.as_str() == LEGEND_PLAN)
        .ok_or("the saved legend plan disappeared")?;
    model.invoke_open_saved(saved.id);
    reach("the saved layout restores", LEGEND_WAIT, || {
        !model.get_mesh_busy() && model.get_results().row_count() == 1
            && model.get_loaded_banner().contains(LEGEND_PLAN)
    })?;
    let layout = model.get_results().row_data(0).ok_or("the restored plan has no layout")?;
    let ids: BTreeSet<_> = layout.groups.iter().map(|group| group.entry_id).collect();
    if ids.len() != 6 || layout.groups.row_count() != 6 {
        return Err("the restored layout must reference six distinct designs".to_owned());
    }
    let index = layout.groups.row_count() - 1;
    let at = i32::try_from(index).map_err(|why| why.to_string())?;
    let group = layout.groups.row_data(index).ok_or("the last design group disappeared")?;
    window.window().set_size(LogicalSize::new(1184.0, 860.0).to_physical(window.window().scale_factor()));
    let scope = SecondaryWindow::RoughPlanner;
    let layout = Control::named("Layout #1").in_window(scope).inside_component("FitView");
    let pressed = driving::press(ctx.app, layout)?;
    let settled = reach("the first layout is shown in a wide Fit View", LEGEND_WAIT, || {
        model.get_selected_result() == 0 && model.get_view_mode() == 1 && !model.get_narrow()
            && harness_support::rough_planner_view_unsettled().is_none()
    });
    pressed.judge(settled.is_ok());
    settled?;
    let target = format!("{} × {}", group.count, group.name);
    for wanted in [at, -1] {
        let pressed = press_legend_entry(ctx, &target)?;
        let correct = reach("the hidden design's own legend entry toggles", LEGEND_WAIT, || {
            model.get_selected_result() == 0 && model.get_legend_selected() == wanted
                && model.get_selected_group() == wanted
                && model.get_results().row_data(0)
                    .and_then(|row| row.groups.row_data(index))
                    .is_some_and(|row| row.entry_id == group.entry_id)
        });
        pressed.judge(correct.is_ok());
        correct?;
    }
    Ok(())
}

fn press_legend_entry(ctx: &Ctx<'_>, name: &str) -> Result<crate::support::effects::Credit, String> {
    let scope = SecondaryWindow::RoughPlanner;
    let view = Ctx::secondary_view(scope).ok_or("the planner is gone")?;
    let more = view.controls().into_iter()
        .find(|control| control.label.starts_with('+') && control.label.ends_with(" More Designs"))
        .ok_or("the wide legend did not mount an overflow button")?;
    let control = Control::named(&more.label).in_window(scope).inside_component("FitView");
    let opened = driving::press(ctx.app, control)?;
    let entry = Control::named(name).in_window(scope);
    let shown = reach("More Designs lists the last design", LEGEND_WAIT, || {
        Ctx::secondary_view(scope).is_some_and(|view| !entry.find_all(&view).is_empty())
    });
    opened.judge(shown.is_ok());
    shown?;
    driving::press(ctx.app, entry)
}
