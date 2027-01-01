//! The "Replace Saved Plan?" question of the save-and-reopen scenario: Cancel, then Replace.

use super::{
    BLOCK_MM, OTHER_BLOCK_MM, layouts_signature, open_over_unsaved, show_other_layouts,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::pump,
    effects::Credit,
};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow, harness_effects::judges::planner_runs::content_problem,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// Saving other layouts under the name of a saved plan asks "Replace Saved Plan?": Cancel leaves
/// every saved row as it was, and Replace puts the new layouts into the one plan of that name.
/// Returns whether the flow could be driven to its end.
pub(super) fn overwrite_question(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let model = window.global::<RoughPlanModel>();
    let saved = model.get_saved_plans();
    let Some(taken) = saved.row_data(0).map(|row| row.name.to_string()) else {
        ctx.expect(false, "overwrite-setup", "no saved plan to save over");
        return false;
    };
    let before = saved.row_count();
    let first = layouts_signature(window);
    let Some(second) = show_other_layouts(ctx, window, OTHER_BLOCK_MM, &first) else {
        return false;
    };
    if !cancel_keeps_the_list(ctx, &model, &taken, before) {
        return false;
    }
    if !replace_keeps_one_plan(ctx, &model, &taken, before) {
        return false;
    }
    let replaced_id = (0..model.get_saved_plans().row_count())
        .filter_map(|at| model.get_saved_plans().row_data(at))
        .find(|row| row.name.as_str() == taken)
        .map(|row| row.id);
    let Some(id) = replaced_id else {
        ctx.expect(
            false,
            "overwrite-row",
            "no saved plan has the replaced name",
        );
        return false;
    };
    // The replaced plan is opened over the layouts of another block.
    if show_other_layouts(ctx, window, BLOCK_MM, &second).is_none()
        || !open_over_unsaved(ctx, window, |model| model.invoke_open_saved(id))
    {
        return false;
    }
    if let Some(why) = content_problem(&layouts_signature(window), &second) {
        ctx.expect(false, "overwrite-content", why);
    }
    true
}

/// Every saved row as text: id, name, summary and date.
fn saved_rows_text(model: &RoughPlanModel<'_>) -> Vec<String> {
    let rows = model.get_saved_plans();
    (0..rows.row_count())
        .filter_map(|at| rows.row_data(at))
        .map(|row| format!("{}|{}|{}|{}", row.id, row.name, row.summary, row.date))
        .collect()
}

/// Saving under `taken` asks to replace it; Cancel closes the question and changes no saved row.
/// Returns whether the question came up.
fn cancel_keeps_the_list(
    ctx: &mut Ctx<'_>,
    model: &RoughPlanModel<'_>,
    taken: &str,
    before: usize,
) -> bool {
    let rows_before = saved_rows_text(model);
    model.invoke_begin_save(false);
    pump(150);
    model.set_save_name(taken.into());
    model.invoke_confirm_save();
    // The name lookup runs on a worker thread (real time); the question follows its answer.
    if !ctx.wait_for(
        "saving under a taken name asks to replace",
        Duration::from_secs(10),
        || model.get_confirm_overwrite_open(),
    ) {
        return false;
    }
    ctx.expect(
        model.get_confirm_overwrite_name().as_str() == taken,
        "overwrite-question",
        format!("the replace question does not name the taken name {taken:?}"),
    );
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "replace saved plan question");
    // Cancel: the question closes, the name row stays open, nothing was saved.
    model.invoke_confirm_overwrite(false);
    pump(300);
    ctx.expect(
        !model.get_confirm_overwrite_open()
            && model.get_save_name_open()
            && model.get_saved_plans().row_count() == before,
        "overwrite-cancel",
        "Cancel on the replace question did not keep the name row open with the list unchanged",
    );
    ctx.expect(
        saved_rows_text(model) == rows_before,
        "overwrite-cancel-rows",
        "Cancel on the replace question changed a saved plan's id, name, summary or date",
    );
    true
}

/// Saving under `taken` again and answering Replace leaves exactly one saved plan of that name.
/// Returns whether the question came up again.
fn replace_keeps_one_plan(
    ctx: &mut Ctx<'_>,
    model: &RoughPlanModel<'_>,
    taken: &str,
    before: usize,
) -> bool {
    // Save again under the same name and Replace it.
    model.invoke_confirm_save();
    if !ctx.wait_for(
        "the second save under the taken name asks again",
        Duration::from_secs(10),
        || model.get_confirm_overwrite_open(),
    ) {
        return false;
    }
    let credit = Credit::callback("RoughPlanModel.confirm_overwrite");
    model.invoke_confirm_overwrite(true);
    let closed = ctx.wait_for("the replace is done", Duration::from_secs(15), || {
        !model.get_confirm_overwrite_open() && !model.get_save_name_open()
    });
    let stored = ctx.wait_for(
        "the replaced layouts count as saved",
        Duration::from_secs(15),
        || !model.get_results_unsaved(),
    );
    let same_name = (0..model.get_saved_plans().row_count())
        .filter_map(|at| model.get_saved_plans().row_data(at))
        .filter(|row| row.name.as_str() == taken)
        .count();
    let one_plan = ctx.expect(
        same_name == 1 && model.get_saved_plans().row_count() == before,
        "overwrite-one-plan",
        format!(
            "after Replace {same_name} saved plan(s) are named {taken:?} and the list has {} (was {before})",
            model.get_saved_plans().row_count()
        ),
    );
    credit.judge(closed && stored && one_plan);
    ctx.expect(
        model.get_error_text().is_empty(),
        "save-same-name",
        format!(
            "replacing the saved plan raised: {}",
            model.get_error_text()
        ),
    );
    true
}
