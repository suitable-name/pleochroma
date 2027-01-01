//! A refused start of the planner's saved-plan worker.

use super::{fixtures::round_lesson_fixture, plan_for_refusal, planner_error, planner_window};
use super::super::{Row, run_row};
use crate::support::Ctx;
use pleochroma_cut::RoughPlanModel;
use slint::{ComponentHandle, Model};

/// A save whose worker is refused keeps the typed name in the open name row, and the next
/// press on Save stores the plan.
pub(super) fn a_refused_saved_plan_job_keeps_the_typed_name(ctx: &mut Ctx<'_>) {
    const NAME: &str = "Refused";

    if !ctx.relaunch_with_library(&[round_lesson_fixture()]) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(window) = planner_window(ctx, &ui) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !plan_for_refusal(ctx, &model) {
        return;
    }
    model.invoke_begin_save(false);
    model.set_save_name(NAME.into());
    let name_kept = || model.get_save_name_open() && model.get_save_name() == NAME;
    run_row(ctx, &Row {
        thread: "rough-saved",
        start: &|| model.invoke_confirm_save(),
        told: &|| planner_error("The plan could not be saved") && name_kept(),
        free: &name_kept,
        again: &|| model.get_saved_plans().iter().any(|plan| plan.name == NAME),
    });
}
