//! The minimal scenario set that proves the harness machinery end to end: a state sweep at two
//! sizes, a click-everything pass, secondary windows that need no data, and the first-run state.

use super::{
    Scenario, existing_install, first_run,
    secondary_windows::{close_with_title_bar, wait_open},
};
use crate::support::{Ctx, HarnessApp, SecondaryWindow, app::pump};
use pleochroma_cut::{
    HelpModel, PreferencesModel, RoughPlanModel, harness_effects::judges::cards::welcome_problem,
    harness_routes::control::Control, harness_support,
};
use slint::ComponentHandle;

/// The built-in scenarios.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "startup_state_sweep",
            seed: existing_install,
            run: startup_state_sweep,
        },
        Scenario {
            name: "startup_click_everything",
            seed: existing_install,
            run: startup_click_everything,
        },
        Scenario {
            name: "secondary_windows_open",
            seed: existing_install,
            run: secondary_windows_open,
        },
        Scenario {
            name: "first_run_welcome",
            seed: first_run,
            run: first_run_welcome,
        },
    ]
}

/// The freshly started main window, swept at 1366x768 and at its 720x480 minimum.
fn startup_state_sweep(ctx: &mut Ctx<'_>) {
    ctx.sweep_main_at_sizes("startup");
    ctx.check_health("startup sweep");
}

/// Every enabled control of the freshly started main window, one at a time.
fn startup_click_everything(ctx: &mut Ctx<'_>) {
    ctx.smoke_main("startup", &mut |_app: &mut HarnessApp| Ok(()));
    ctx.check_health("startup click-everything");
}

/// Opens and closes the windows that need no data (Help, Rough Planner) and checks nothing breaks.
fn secondary_windows_open(ctx: &mut Ctx<'_>) {
    ctx.app
        .ui()
        .global::<HelpModel>()
        .invoke_open_context_help();
    pump(300);
    let opened = wait_open(SecondaryWindow::Help, true, 10);
    ctx.expect(opened, "help-opens", "the Help window did not open");
    ctx.check_health("open Help window");
    pleochroma_cut::gui::help::close_help_window();
    let closed = wait_open(SecondaryWindow::Help, false, 10);
    ctx.expect(closed, "help-closes", "the Help window did not close");
    ctx.check_health("close Help window");

    ctx.app.ui().global::<RoughPlanModel>().invoke_open();
    pump(500);
    let opened = wait_open(SecondaryWindow::RoughPlanner, true, 10);
    ctx.expect(opened, "planner-opens", "the Rough Planner did not open");
    ctx.check_health("open Rough Planner window");
    let Some(window) = harness_support::rough_planner_window().filter(|_| opened) else {
        return;
    };
    close_with_title_bar(window.window());
    let closed = wait_open(SecondaryWindow::RoughPlanner, false, 10);
    ctx.expect(closed, "planner-closes", "the Rough Planner did not close");
    ctx.check_health("close Rough Planner window");
}

/// The first-run state: the Welcome dialog is pending and the screen holds together.
fn first_run_welcome(ctx: &mut Ctx<'_>) {
    let pending = ctx
        .app
        .ui()
        .global::<PreferencesModel>()
        .get_first_run_tour_pending();
    let view = ctx.app.main_view();
    let dialogs = Control::component("WelcomeDialog").find_all(&view).len();
    let tour = view.has("Take the 2-Minute Tour");
    if let Some(why) = welcome_problem(pending, dialogs, tour) {
        let check = if pending {
            "first-run-dialog"
        } else {
            "first-run"
        };
        ctx.expect(false, check, why);
        return;
    }
    ctx.sweep_main_at_sizes("first run (Welcome)");
    ctx.check_health("first run");
}
