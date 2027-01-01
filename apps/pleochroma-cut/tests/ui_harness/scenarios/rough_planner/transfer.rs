//! Exporting a saved plan and importing the file again.

use super::{
    EXPORT_SUFFIX, OTHER_BLOCK_MM, PLAN_FORMAT_LINE, export_ask::the_second_export_dialog,
    first_saved_id, layouts_signature, open_over_unsaved, open_planner, plan_block, save_all,
    show_other_layouts,
};
use crate::support::{Ctx, effects::Credit, library_designs};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow, harness_effects::judges::planner_runs::content_problem,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::{fs, path::Path, time::Duration};

/// Export writes a `.psrd` file with the plan header; importing it over other layouts adds a
/// plan that opens with the layouts of the exported one.
pub(super) fn planner_export_import_psrd(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) || !save_all(ctx, &window) {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    let layouts = layouts_signature(&window);
    let Some(id) = first_saved_id(&window) else {
        return;
    };
    let path = ctx.scratch_file(&format!("p{EXPORT_SUFFIX}"));
    harness_support::queue_picker_path(&path);
    let credit = Credit::callback("RoughPlanModel.export_saved");
    model.invoke_export_saved(id);
    let written = ctx.wait_for("the plan file is written", Duration::from_secs(15), || {
        path.exists()
    });
    if !written {
        credit.failed();
        return;
    }
    let text = fs::read_to_string(&path).unwrap_or_default();
    credit.judge(ctx.expect(
        text.lines()
            .take(8)
            .any(|line| line.trim() == PLAN_FORMAT_LINE),
        "export-header",
        format!("the exported file has no {PLAN_FORMAT_LINE} header line"),
    ));
    // The profile is fresh, so the plan saved above is the only one stored.
    let stored = model.get_saved_plans().row_count();
    ctx.expect(
        stored == 1,
        "one-plan-stored",
        format!("{stored} plans are stored after one save"),
    );
    if show_other_layouts(ctx, &window, OTHER_BLOCK_MM, &layouts).is_none() {
        return;
    }
    if import_and_check(ctx, &window, &path, stored + 1)
        && let Some(why) = content_problem(&layouts_signature(&window), &layouts)
    {
        ctx.expect(false, "import-same-layouts", why);
    }
    the_second_export_dialog(ctx, &window, id);
    ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "picker-queue-drained",
        "a queued picker answer was never consumed",
    );
    ctx.check_health("planner export and import");
}

/// Queues `path` and imports it over layouts that are not saved: the plan opens and the list
/// holds `plans` stored plans, one more than before.
fn import_and_check(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    path: &Path,
    plans: usize,
) -> bool {
    let model = window.global::<RoughPlanModel>();
    let credit = Credit::callback("RoughPlanModel.import_saved");
    let opened = open_over_unsaved(ctx, window, |model| {
        harness_support::queue_picker_path(path);
        model.invoke_import_saved();
    });
    if !opened {
        credit.failed();
        return false;
    }
    let before = plans.saturating_sub(1);
    // The list is read again on a worker after the open.
    ctx.wait_for("the imported plan is listed", Duration::from_secs(15), || {
        model.get_saved_plans().row_count() > before
    });
    let one_more = ctx.expect(
        model.get_saved_plans().row_count() == plans,
        "import-adds-one-plan",
        format!(
            "the list holds {} plan(s) after the import, expected {plans}",
            model.get_saved_plans().row_count()
        ),
    );
    credit.judge(one_more);
    one_more
}
