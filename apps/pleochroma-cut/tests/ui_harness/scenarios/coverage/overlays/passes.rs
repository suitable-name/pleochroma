//! The secondary-window passes: the Help window with a search done and after Back, the Compare
//! window on a snapshot, the Rough Planner with a block rough, a cut and an inclusion, and the
//! Locate, Rig and Rough Color windows. Each pass is one piece (see `overlays::pieces`) that runs
//! through `run_window`, whose host opens the state, touches the fields once and presses every
//! control.

use super::{
    super::{
        setups::snapshot_and_open_compare,
        windows_reach::{DENY_ROUGH_COLOUR, run_window},
    },
    launch_library, open_planner,
};
use crate::support::{
    Ctx, HarnessApp, Profile, SecondaryWindow, SettingsSeed, app::pump, reach, waits::WORKER,
};
use pleochroma_cut::{
    CompareModel, EditorModel, HelpModel, HelpWindow, MainWindow, RoughPlanModel,
    RoughPlannerWindow, Zoning, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a window may take to open.
const OPEN_WAIT: Duration = Duration::from_secs(10);

/// Opens the Help window from the main window.
fn open_help(ui: &MainWindow) -> Result<HelpWindow, String> {
    ui.global::<HelpModel>().invoke_open_context_help();
    reach("the Help window opens", OPEN_WAIT, || {
        harness_support::is_window_open(SecondaryWindow::Help)
    })?;
    harness_support::help_window().ok_or_else(|| "the Help window is not there".to_owned())
}

/// Waits until `which` is open.
fn window_opens(which: SecondaryWindow) -> Result<(), String> {
    reach(
        &format!("the window {} opens", which.type_name()),
        OPEN_WAIT,
        || harness_support::is_window_open(which),
    )
}

/// Opens the Rough Planner, then `which` from it with `open`.
fn open_from_planner(
    app: &HarnessApp,
    which: SecondaryWindow,
    open: impl FnOnce(&RoughPlannerWindow),
) -> Result<(), String> {
    open_planner(app)?;
    pump(300);
    let window =
        harness_support::rough_planner_window().ok_or("the Rough Planner window is not there")?;
    open(&window);
    window_opens(which)
}

/// The Help window after a search and a second topic.
pub(super) fn help_pass(ctx: &mut Ctx<'_>) {
    let mut prepare = |app: &mut HarnessApp| -> Result<(), String> {
        let ui = app.ui().clone_strong();
        let window = open_help(&ui)?;
        ui.global::<HelpModel>()
            .invoke_open_topic("05-solving#what-solve-does".into());
        pump(300);
        let model = window.global::<HelpModel>();
        model.set_search_text("facet".into());
        model.invoke_search("facet".into());
        reach("the search for \"facet\" lists hits", OPEN_WAIT, || {
            model.get_hits().row_count() > 0
        })?;
        Ok(())
    };
    run_window(
        ctx,
        SecondaryWindow::Help,
        "searched, topic open",
        true,
        &[],
        &mut prepare,
    );
}

/// The Help window after Back: the history has a page to go forward to, so Forward is enabled
/// (`HelpModel.can_forward`) and the engine can press it.
pub(super) fn help_back_pass(ctx: &mut Ctx<'_>) {
    let mut prepare = |app: &mut HarnessApp| -> Result<(), String> {
        let ui = app.ui().clone_strong();
        let window = open_help(&ui)?;
        let model = ui.global::<HelpModel>();
        model.invoke_open_topic("05-solving#what-solve-does".into());
        pump(200);
        model.invoke_open_topic("04-editing-tiers#the-tier-form".into());
        pump(200);
        window.global::<HelpModel>().invoke_back();
        reach("the window can go forward", OPEN_WAIT, || {
            window.global::<HelpModel>().get_can_forward()
        })?;
        Ok(())
    };
    run_window(
        ctx,
        SecondaryWindow::Help,
        "after Back",
        true,
        &[],
        &mut prepare,
    );
}

/// The visual-compare window on a snapshot of the first library design compared with itself.
pub(super) fn compare_pass(ctx: &mut Ctx<'_>) {
    let profile: &Profile = ctx.profile;
    let mut prepare = |app: &mut HarnessApp| -> Result<(), String> {
        launch_library(app, profile, &SettingsSeed::ExistingInstall)?;
        let ui = app.ui().clone_strong();
        // The base's click opened the selected design for editing; Load Selected stands in when
        // the click held back.
        let editor = ui.global::<EditorModel>();
        if !editor.get_has_design() {
            editor.invoke_load_selected();
        }
        reach("a design is open", OPEN_WAIT, || editor.get_has_design())?;
        snapshot_and_open_compare(&ui)?;
        cancel_started_tilt()
    };
    run_window(
        ctx,
        SecondaryWindow::Compare,
        "snapshot against itself, tilt average cancelled",
        false,
        &[],
        &mut prepare,
    );
}

/// Compare starts its tilt average by itself, and "Tilt Average" shows only after a Cancel or a
/// failure. Cancels the run through the window's own callback once the strip shows it going, so
/// the pass finds the button where a user does; a run that had already finished is a failure.
fn cancel_started_tilt() -> Result<(), String> {
    let window = harness_support::compare_window().ok_or("the Compare window is not there")?;
    let compare = window.global::<CompareModel>();
    reach(
        "the tilt average starts by itself",
        Duration::from_secs(20),
        || compare.get_tilt_running() || compare.get_tilt_done(),
    )?;
    if !compare.get_tilt_running() {
        return Err(
            "the tilt average was done before it could be cancelled, so \"Tilt Average\" is not \
             on screen"
                .to_owned(),
        );
    }
    compare.invoke_tilt_cancelled();
    pump(200);
    if compare.get_tilt_running() || compare.get_tilt_done() || !compare.get_tilt_available() {
        return Err(format!(
            "the tilt average could not be cancelled (running {}, done {})",
            compare.get_tilt_running(),
            compare.get_tilt_done()
        ));
    }
    Ok(())
}

/// The Rough Planner with a block rough, a cut and an inclusion.
pub(super) fn planner_pass(ctx: &mut Ctx<'_>) {
    let profile: &Profile = ctx.profile;
    let mut prepare = |app: &mut HarnessApp| prepare_planner(app, profile);
    run_window(
        ctx,
        SecondaryWindow::RoughPlanner,
        "block, cut and inclusion",
        false,
        &[],
        &mut prepare,
    );
}

/// The library, then the planner with a block rough, a cut and an inclusion.
pub(in crate::scenarios) fn prepare_planner(
    app: &mut HarnessApp,
    profile: &Profile,
) -> Result<(), String> {
    launch_library(app, profile, &SettingsSeed::ExistingInstall)?;
    open_planner(app)?;
    let window =
        harness_support::rough_planner_window().ok_or("the Rough Planner window is not there")?;
    let model = window.global::<RoughPlanModel>();
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.invoke_base_field_committed();
    pump(250);
    model.invoke_add_cut(0);
    add_sphere(&model)?;
    pump(300);
    Ok(())
}

/// Adds a sphere of 4 mm at the rough's centre, the way Add Inclusion does, and waits for its row.
pub(in crate::scenarios::coverage) fn add_sphere(
    model: &RoughPlanModel<'_>,
) -> Result<(), String> {
    add_shape(model, 1, "4")
}

/// Adds a typed shape at the rough's centre and waits for its row or the planner's refusal.
pub(in crate::scenarios::coverage) fn add_shape(
    model: &RoughPlanModel<'_>,
    kind: i32,
    size_mm: &str,
) -> Result<(), String> {
    reach("the planner takes a typed inclusion", WORKER, || {
        model.get_inclusion_placement_possible()
    })?;
    let rows_before = model.get_inclusion_rows().row_count();
    model.set_inclusion_kind_index(kind);
    model.set_inclusion_size_x_mm(size_mm.into());
    model.invoke_add_inclusion();
    reach("the planner answers", WORKER, || {
        !model.get_mesh_busy()
            && (model.get_inclusion_rows().row_count() == rows_before + 1
                || !model.get_error_text().is_empty())
    })?;
    let error = model.get_error_text();
    if error.is_empty() {
        Ok(())
    } else {
        Err(format!("the inclusion was not added: {error:?}"))
    }
}

/// The Locate window, opened from the planner.
pub(super) fn locate_pass(ctx: &mut Ctx<'_>) {
    let mut prepare = |app: &mut HarnessApp| {
        open_from_planner(app, SecondaryWindow::Locate, |window| {
            window.global::<RoughPlanModel>().invoke_locate_inclusion();
        })
    };
    run_window(
        ctx,
        SecondaryWindow::Locate,
        "opened from the planner",
        true,
        &[],
        &mut prepare,
    );
}

/// The Rig window, opened from Locate.
pub(super) fn rig_pass(ctx: &mut Ctx<'_>) {
    let mut prepare = |app: &mut HarnessApp| -> Result<(), String> {
        open_from_planner(app, SecondaryWindow::Locate, |window| {
            window.global::<RoughPlanModel>().invoke_locate_inclusion();
        })?;
        harness_support::locate_window()
            .ok_or("the Locate window is not there")?
            .invoke_edit_rigs();
        window_opens(SecondaryWindow::Rig)
    };
    run_window(
        ctx,
        SecondaryWindow::Rig,
        "opened from Locate",
        true,
        &[],
        &mut prepare,
    );
}

/// The Rough color wizard, opened from the planner.
pub(super) fn rough_colour_window(ctx: &mut Ctx<'_>) {
    let mut prepare = |app: &mut HarnessApp| {
        open_from_planner(app, SecondaryWindow::RoughColor, |window| {
            window.global::<Zoning>().invoke_open_rough_colour();
        })
    };
    run_window(
        ctx,
        SecondaryWindow::RoughColor,
        "opened from the planner",
        true,
        DENY_ROUGH_COLOUR,
        &mut prepare,
    );
}
