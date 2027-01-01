//! Scenario: a text typed into the Rough Planner and not committed is applied by the button that
//! is pressed next, here Plan.

use super::{Scenario, coverage::planner_axis::axis_set, existing_install};
use crate::support::{Ctx, SecondaryWindow, app::wait_until, driving, library_designs};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "planner_typed",
        seed: existing_install,
        run: a_typed_axis_angle_is_planned,
    }]
}

/// The Tilt field of the planner's axis panel.
const fn tilt_field() -> Control<'static> {
    Control::named("Tilt (deg)")
        .role(AccessibleRole::TextInput)
        .in_window(SecondaryWindow::RoughPlanner)
}

/// Opens the planner and waits until it shows its materials.
fn open_planner(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RoughPlanModel>().invoke_open();
    let ready = wait_until(Duration::from_secs(10), || {
        harness_support::rough_planner_window()
            .is_some_and(|w| w.global::<RoughPlanModel>().get_materials().row_count() > 0)
    });
    let window = harness_support::rough_planner_window().filter(|_| ready);
    ctx.expect(
        window.is_some(),
        "planner-opens",
        "the Rough Planner did not show its materials within 10 s",
    );
    window
}

/// Types a new Tilt without Enter and presses Plan: the run is planned with what was typed.
fn a_typed_axis_angle_is_planned(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let set = axis_set(&model);
    if !ctx.expect(set.is_ok(), "axis-set", format!("{set:?}")) {
        return;
    }
    let reached = driving::scroll_to(ctx.app, "ScrollView", tilt_field());
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return;
    }
    let typed = match driving::type_into(ctx.app, tilt_field(), "40") {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            return;
        }
    };
    let plan = Control::named("Plan").in_window(SecondaryWindow::RoughPlanner);
    let pressed = match driving::press(ctx.app, plan) {
        Ok(credit) => credit,
        Err(why) => {
            typed.failed();
            ctx.expect(false, "control-missing", why);
            return;
        }
    };
    wait_until(Duration::from_secs(60), || {
        !model.get_running() && model.get_results().row_count() > 0
    });
    let planned = model.get_results().row_count() > 0
        && model.get_axis_tilt() == "40"
        && model.get_axis_stale_text().is_empty();
    pressed.judge(planned);
    typed.judge(planned);
    ctx.expect(
        planned,
        "typed-text-is-planned",
        format!(
            "Tilt reads '{}', the stale line '{}', the error line '{}'",
            model.get_axis_tilt(),
            model.get_axis_stale_text(),
            model.get_error_text()
        ),
    );
    ctx.check_health("a typed axis angle and Plan");
}
