//! Scenario: the real threads and the real window of Stone Orientation come to rest. Rest is
//! read from the number of result requests of the planner, not from the picture.

use super::{Scenario, existing_install, rough_color_fit::open_seeded_plan};
use crate::support::{
    self, Ctx, SecondaryWindow, app::pump, driving, fixtures::seed_library, library_designs,
};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow, Zoning, harness_routes::control::Control, harness_support,
    harness_support::rough_color,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long an orientation job may take.
const ORIENTATION_TIMEOUT: Duration = Duration::from_secs(60);

/// How long the planner has to stay at rest.
const REST: Duration = Duration::from_secs(1);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "stone_orientation_settles_and_stays",
        seed: existing_install,
        run: stone_orientation_settles_and_stays,
    }]
}

fn stone_orientation_settles_and_stays(ctx: &mut Ctx<'_>) {
    let seeded = ctx.relaunch_seeded("a plan with turned stones", |profile| {
        seed_library(profile, &library_designs())?;
        harness_support::seed_rough_color_plan(&[1, 0, 1]).map(drop)
    });
    if !seeded {
        return;
    }
    let before_open = rough_color::results_requests();
    ctx.expect(
        before_open.is_none(),
        "requests-without-a-planner",
        format!("{before_open:?} before the planner was opened"),
    );
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    planner.global::<RoughPlanModel>().set_results_tab(0);
    a_colored_plan_opens_at_rest(ctx, &planner);
    the_switch_stays_where_it_was_put(ctx, &planner);
    a_locked_stone_keeps_the_switch_working(ctx, &planner);
    use_color_works_on_a_plan_saved_here(ctx, &planner);
}

/// Waits a moment, then expects the switch to show `option` and no further result request.
fn expect_rest(ctx: &mut Ctx<'_>, planner: &RoughPlannerWindow, option: i32, what: &str) -> bool {
    pump(500);
    let zoning = planner.global::<Zoning>();
    let requests = rough_color::results_requests();
    let rest = support::stays(what, REST, || {
        rough_color::results_requests() == requests
            && zoning.get_colour_available()
            && zoning.get_pose_option() == option
    });
    let detail = format!(
        "{rest:?}: requests {requests:?} then {:?}, option {}",
        rough_color::results_requests(),
        zoning.get_pose_option()
    );
    ctx.expect(requests.is_some() && rest.is_ok(), "orientation-at-rest", detail)
}

fn a_colored_plan_opens_at_rest(ctx: &mut Ctx<'_>, planner: &RoughPlannerWindow) {
    expect_rest(ctx, planner, 1, "the opened plan");
}

/// Presses the segment `label` of the switch and expects `option` to stay.
fn press_and_rest(ctx: &mut Ctx<'_>, planner: &RoughPlannerWindow, label: &str, option: i32) {
    let control = Control::named(label).in_window(SecondaryWindow::RoughPlanner);
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit.drives("Zoning.pose_option_changed"),
        Err(error) => {
            ctx.expect(false, "control-missing", error);
            return;
        }
    };
    let chosen = ctx.wait_for("orientation-chosen", ORIENTATION_TIMEOUT, || {
        planner.global::<Zoning>().get_pose_option() == option
    });
    let rested = chosen && expect_rest(ctx, planner, option, label);
    credit.judge(rested);
}

fn the_switch_stays_where_it_was_put(ctx: &mut Ctx<'_>, planner: &RoughPlannerWindow) {
    press_and_rest(ctx, planner, "Keep Planner Pose", 0);
    press_and_rest(ctx, planner, "Best Color", 1);
}

/// A lock does not end the pairing: the orientation is still stored.
fn a_locked_stone_keeps_the_switch_working(ctx: &mut Ctx<'_>, planner: &RoughPlannerWindow) {
    let model = planner.global::<RoughPlanModel>();
    let zoning = planner.global::<Zoning>();
    model.invoke_select_result(0);
    model.invoke_stone_action(0, harness_support::stone_menu::LOCK, "".into());
    pump(300);
    let mark = harness_support::message_mark();
    zoning.invoke_pose_option_changed(0);
    let kept = ctx.wait_for("planner-pose-after-a-lock", ORIENTATION_TIMEOUT, || {
        zoning.get_pose_option() == 0
    });
    if !kept {
        return;
    }
    pump(1000);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        zoning.get_pose_option() == 0
            && !said
                .iter()
                .any(|message| message.text.starts_with("The layouts changed")),
        "switch-after-a-lock",
        format!("option {}, messages {said:?}", zoning.get_pose_option()),
    );
}

/// Use Color on a plan that was planned here, saved and then given a color.
fn use_color_works_on_a_plan_saved_here(ctx: &mut Ctx<'_>, planner: &RoughPlannerWindow) {
    const NAME: &str = "Saved Here";
    let model = planner.global::<RoughPlanModel>();
    model.invoke_set_base(0);
    model.set_max_stones(1);
    model.set_max_designs(1);
    model.set_use_filter(false);
    model.invoke_base_field_committed();
    model.invoke_plan();
    // The list on screen may hold changes that were not saved; they are not needed any more.
    if model.get_confirm_replace_open() {
        model.invoke_confirm_replace(true);
    }
    let layouts_listed = ctx.wait_for("block-planned", Duration::from_secs(120), || {
        !model.get_running() && model.get_results().row_count() > 0 && model.get_results_unsaved()
    });
    if !layouts_listed {
        return;
    }
    model.invoke_begin_save(false);
    model.set_save_name(NAME.into());
    model.invoke_confirm_save();
    let saved = || {
        model
            .get_saved_plans()
            .iter()
            .find(|row| row.name.as_str() == NAME)
            .map(|row| row.id)
    };
    if !ctx.wait_for("block-saved", Duration::from_secs(60), || saved().is_some()) {
        return;
    }
    let Some(id) = saved() else {
        return;
    };
    if let Err(error) = rough_color::accept_for(i64::from(id)) {
        ctx.expect(false, "color-accepted", error);
        return;
    }
    let zoning = planner.global::<Zoning>();
    let colored = ctx.wait_for("saved-plan-colored", Duration::from_secs(60), || {
        zoning.get_colour_available()
    });
    if !colored {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    zoning.invoke_adopt_colour(0, 0);
    let opened = ctx.wait_for("colored-stone-opened", Duration::from_secs(60), || {
        ui.get_toast_message().as_str().starts_with("Opened '")
    });
    if !opened {
        return;
    }
    let state = harness_support::editor_stone_state();
    ctx.expect(
        state.as_ref().is_some_and(|(_, material)| {
            material.as_deref().is_some_and(|m| m.ends_with(" color"))
        }),
        "use-color-on-a-plan-saved-here",
        format!("width/material of the opened design: {state:?}"),
    );
}
