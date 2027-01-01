//! Scenario: a stone opened while the plan's rough color is still being read keeps its color.

use super::open_seeded_plan;
use crate::support::Ctx;
use pleochroma_cut::{RoughPlanModel, Zoning, harness_support, harness_support::PLANNER_COLOR};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// "Open in Editor" while the read of the color is held reads the color itself.
pub(super) fn a_stone_opened_during_the_color_read_keeps_its_color(ctx: &mut Ctx<'_>) {
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let model = planner.global::<RoughPlanModel>();
    let Some(row) = model.get_saved_plans().row_data(0) else {
        ctx.expect(false, "seeded-plan-row", "the seeded plan is not listed");
        return;
    };
    let hold = PLANNER_COLOR.hold_next();
    model.invoke_open_saved(row.id);
    let read_parked = ctx.wait_for("color-read-held", Duration::from_secs(60), || {
        hold.parked() == 1
            && model.get_results().row_count() > 0
            && !model.get_mesh_busy()
            && !planner.global::<Zoning>().get_colour_available()
    });
    if !read_parked {
        return;
    }
    model.invoke_open_in_editor(0, 0);
    let opened = ctx.wait_for("stone-opened", Duration::from_secs(60), || {
        ui.get_toast_message().as_str().starts_with("Opened '")
    });
    hold.release();
    if !opened {
        return;
    }
    let state = harness_support::editor_stone_state();
    ctx.expect(
        state.as_ref().is_some_and(|(_, material)| {
            material.as_deref().is_some_and(|m| m.ends_with(" color"))
        }),
        "stone-keeps-its-color",
        format!("width/material of the opened design: {state:?}"),
    );
}
