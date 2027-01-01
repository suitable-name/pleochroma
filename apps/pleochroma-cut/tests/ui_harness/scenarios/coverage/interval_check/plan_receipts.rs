//! The planner's Save and Replace must match the initiating press and the plan that was shown.

use super::super::{
    super::planner_runs::{SaveRequest, commit_width, read_plans_named},
    planner_axis, setups,
    table::Setup,
    windows_reach::{plan_sized, run_plan},
};
use crate::support::{Ctx, reach};
use pleochroma_cut::{
    RoughPlanModel,
    harness_effects::receipts::SaveEnd,
    harness_support::{self, PlanSaveHold},
};
use pleochroma_cut_core::rough_plan::saved::format::{LoadedPlan, parse_and_validate_plan};
use pleochroma_vault::model::saved_rough_plan::SavedRoughPlan;
use slint::ComponentHandle;
use std::time::Duration;

const NAME: &str = "Receipt plan";

fn hold_write(request: &SaveRequest) -> Result<PlanSaveHold, String> {
    let hold = harness_support::hold_plan_save(request.action)?;
    reach("the committed planner write held for delivery", Duration::from_secs(15), || {
        hold.arrived()
    })?;
    if request.completion().is_some() {
        return Err("the held receipt settled its request before release".to_owned());
    }
    Ok(hold)
}

fn refused_and_cancelled_saves_keep(prior: &[SavedRoughPlan]) -> Result<(), String> {
    let before = harness_support::last_save_action();
    if !SaveRequest::send(Some("")).is_err_and(|reason| reason.contains("Enter a name"))
        || harness_support::last_save_action() != before
    {
        return Err("a save without a name was not refused at dispatch".to_owned());
    }
    if read_plans_named(NAME)? != prior {
        return Err("the refused save changed the saved plan".to_owned());
    }

    let cancel = SaveRequest::send(Some(NAME))?;
    if !cancel.wait_answer()? {
        return Err("the save to cancel did not ask about replacement".to_owned());
    }
    cancel.answer_replace(false)?;
    if cancel.completion() != Some(SaveEnd::Cancelled)
        || cancel.finish().err().as_deref() != Some("the plan save was cancelled")
        || harness_support::plan_saves(0).iter().any(|write| write.action == cancel.action)
    {
        return Err("the closed question credited a cancelled save with a write".to_owned());
    }
    if read_plans_named(NAME)? != prior {
        return Err("the cancelled save changed the saved plan".to_owned());
    }
    Ok(())
}

fn check_block(plan: &LoadedPlan, width: f64) -> Result<(), String> {
    let mut size = plan.model.base.bounding_box_extents();
    size.sort_by(f64::total_cmp);
    if size.iter().zip([25.0, 30.0, width]).any(|(got, wanted)| (got - wanted).abs() > 1e-9) {
        return Err(format!("{:?} holds a {size:?} mm block instead of width {width}", plan.name));
    }
    Ok(())
}

fn check_replacement(first: &LoadedPlan, second: &LoadedPlan) -> Result<(), String> {
    check_block(first, 40.0)?;
    check_block(second, 42.0)?;
    let axis = second.model.orientation.ok_or("the replacement lost the crystal axis")?.axis;
    if first.model.orientation.is_some() || axis.tilt_deg().abs() > 1e-9 {
        return Err("the replacement did not store the specified vertical crystal axis".to_owned());
    }
    if first.name != NAME
        || second.name != NAME
        || first.layouts.is_empty()
        || first.layouts.len() != second.layouts.len()
        || first.created_at > second.created_at
    {
        return Err(
            "the replacement did not keep the name and layout count at a current revision"
                .to_owned(),
        );
    }
    Ok(())
}

fn replace_while_other_receipts_arrive(
    first: &SaveRequest,
    held_first: PlanSaveHold,
    other: &SaveRequest,
    held_other: PlanSaveHold,
) -> Result<LoadedPlan, String> {
    let replace = SaveRequest::send(Some(NAME))?;
    if !replace.wait_answer()? {
        return Err("the replacement did not ask to overwrite the previous plan".to_owned());
    }
    replace.answer_replace(true)?;
    drop(held_first);
    drop(held_other);
    if first.completion() != Some(SaveEnd::Written) || other.completion() != Some(SaveEnd::Written) {
        return Err("the earlier receipts did not arrive during the replacement".to_owned());
    }
    if replace.completion().is_some() {
        return Err("an earlier receipt incorrectly settled the replacement".to_owned());
    }
    let (plan, receipt) = replace.finish()?;
    if receipt.action != replace.action
        || receipt.action == first.action
        || receipt.action == other.action
    {
        return Err("the replacement credited another save's receipt".to_owned());
    }
    Ok(plan)
}

fn reject_no_op(second: &LoadedPlan) -> Result<(), String> {
    let repeat = SaveRequest::send(Some(NAME))?;
    if !repeat.wait_answer()? {
        return Err("the unchanged replacement did not ask to overwrite".to_owned());
    }
    repeat.answer_replace(true)?;
    if !repeat.finish().is_err_and(|reason| reason == "the replacement changed nothing") {
        return Err("an unchanged write counted as a replacement".to_owned());
    }
    let rows = read_plans_named(NAME)?;
    let [row] = rows.as_slice() else {
        return Err("the unchanged write left an unexpected number of saved plans".to_owned());
    };
    let reopened = parse_and_validate_plan(&row.payload)?;
    if reopened.model != second.model || reopened.layouts != second.layouts {
        return Err("the unchanged write altered the saved plan".to_owned());
    }
    Ok(())
}

fn refuse_plan_and_keep_results(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> Result<(), String> {
    const REFUSAL: &str = "Rough X must be a number in mm.";
    let before = harness_support::planner_plan_contents()
        .filter(|plan| !plan.layouts.is_empty())
        .ok_or("there are no earlier layouts for the refused request")?;
    let refused = plan_sized(2, ["not a number", "30", "25"])
        .is_err_and(|reason| reason.contains("the planner reported"));
    if !refused
        || model.get_error_text() != REFUSAL
        || model.get_refused_field() != "rough-x"
        || model.get_refused_text() != REFUSAL
        || model.get_running()
        || model.get_confirm_replace_open()
        || harness_support::planner_plan_contents().as_ref() != Some(&before)
    {
        return Err(format!(
            "invalid Plan should keep its old layouts and mark Rough X with {REFUSAL:?}; error {:?}, field {:?}, text {:?}",
            model.get_error_text(), model.get_refused_field(), model.get_refused_text()
        ));
    }
    // Trying the shape choice with the same invalid size also refuses it, this time in a toast.
    let mark = harness_support::message_mark();
    model.invoke_set_base(0);
    reach("the shape choice reports its refusal", Duration::from_secs(5), || {
        harness_support::message_after(mark, "error", REFUSAL).is_some()
    })?;
    let message = harness_support::message_after(mark, "error", REFUSAL);
    let exact = message.as_ref().is_some_and(|message| {
        message.window == "RoughPlannerWindow" && message.text == REFUSAL
    });
    if !exact || !ctx.expect_message(mark, "error", REFUSAL) {
        return Err(format!("the Rough Planner did not report {REFUSAL:?}: {message:?}"));
    }
    if harness_support::planner_plan_contents().as_ref() != Some(&before) {
        return Err("the refused shape choice changed the earlier result list".to_owned());
    }
    Ok(())
}

fn plan_and_replace(ctx: &mut Ctx<'_>) -> Result<(), String> {
    setups::prepare(ctx, Setup::Planner)?;
    let window = harness_support::rough_planner_window()
        .ok_or("the Rough Planner window is not there")?;
    let model = window.global::<RoughPlanModel>();
    planner_axis::axis_set(&model)?;
    model.invoke_axis_unknown();
    run_plan(&model)?;

    let first = SaveRequest::send(Some(NAME))?;
    let held_first = hold_write(&first)?;
    let prior = read_plans_named(NAME)?;
    let [row] = prior.as_slice() else {
        return Err("the first write did not leave exactly one saved plan".to_owned());
    };
    let first_plan = parse_and_validate_plan(&row.payload)?;
    let other = SaveRequest::send(Some("Unrelated receipt plan"))?;
    let held_other = hold_write(&other)?;
    refuse_plan_and_keep_results(ctx, &model)?;

    commit_width(&window, "42");
    model.invoke_axis_make_set();
    reach("the replacement crystal axis", Duration::from_secs(10), || {
        model.get_axis_set()
    })?;
    run_plan(&model)?;
    refused_and_cancelled_saves_keep(&prior)?;

    let second = replace_while_other_receipts_arrive(&first, held_first, &other, held_other)?;
    check_replacement(&first_plan, &second)?;
    reject_no_op(&second)
}

pub(super) fn receipts(ctx: &mut Ctx<'_>) {
    if let Err(message) = plan_and_replace(ctx) {
        ctx.report.add_simple("-", "receipt-check", message);
    }
}
