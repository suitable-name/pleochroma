//! The rows of Trials, and the scenario that runs them before the small sweep of Tune: each needs
//! what the one before it left.

use super::{Row, WORK_BOUND, run_row, saved_design, toast_says, tune::tune_sweep};
use crate::{
    scenarios::{design_helpers::wait_until_solved, dialogs::nudge_first_tier},
    support::{Ctx, app::pump},
};
use pleochroma_cut::{EditorModel, MainWindow, TrialsModel, VariantsModel, harness_support};
use pleochroma_editor::{guide::{HistoryView, InspectorTab}, long_jobs::LongJob};
use slint::{ComponentHandle, Model};

/// Keeps a changed design while the Baseline figures are held, then re-scores that exact trial.
fn trials_rescore(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<i32> {
    let editor = ui.global::<EditorModel>();
    let trials = ui.global::<TrialsModel>();
    let held = harness_support::hold_long_job(ui, LongJob::BaselineFigures);
    if !ctx.expect(nudge_first_tier(ui), "trial-edited", "the tier nudge left the design unchanged")
        || !wait_until_solved(ctx)
    {
        return None;
    }
    editor.set_inspector_tab(InspectorTab::History.index());
    editor.set_inspector_collapsed(false);
    ui.global::<VariantsModel>().set_view(HistoryView::Trials.index());
    pump(400);
    let known: Vec<_> = trials.get_rows().iter().map(|row| row.number).collect();
    trials.invoke_keep_trial();
    let new_trial = || {
        trials.get_rows().iter()
            .find(|row| !known.contains(&row.number) && !row.has_metrics)
            .map(|row| row.number)
    };
    if !ctx.wait_for("a new trial is kept without figures", WORK_BOUND, || new_trial().is_some()) {
        return None;
    }
    let number = new_trial()?;
    // Give the open design another revision while scoring is held. A score of the new design
    // must not satisfy the kept trial's missing figures.
    if !ctx.expect(
        nudge_first_tier(ui),
        "trial-advanced",
        "the open design did not move on from the kept trial",
    ) || !wait_until_solved(ctx) {
        return None;
    }
    trials.invoke_select(number);
    if !ctx.wait_for("the selected unscored trial needs re-score", WORK_BOUND, || {
        trials.get_selected() == number && trials.get_rescore_needed()
    }) {
        return None;
    }
    drop(held);
    let row = Row {
        thread: "trials-rescore",
        start: &|| trials.invoke_rescore(),
        told: &|| toast_says(ui, "The trials could not be scored"),
        free: &|| {
            !trials.get_rescoring()
                && trials.get_selected() == number
                && trials.get_rows().iter().any(|row| row.number == number && !row.has_metrics)
        },
        again: &|| {
            !trials.get_rescoring()
                && !trials.get_rescore_needed()
                && trials.get_selected() == number
                && trials.get_rows().iter().any(|row| row.number == number && row.has_metrics)
        },
    };
    run_row(ctx, &row).then_some(number)
}

/// "Measure the Pattern" of the trial that was just scored.
fn trials_pattern(ctx: &mut Ctx<'_>, ui: &MainWindow, number: i32) -> bool {
    let trials = ui.global::<TrialsModel>();
    if !ctx.expect(
        trials.get_selected() == number && trials.get_pattern_missing(),
        "trial-row",
        format!("the re-scored Trial {number} is not selected with a missing pattern"),
    ) {
        return false;
    }
    let row = Row {
        thread: "trials-pattern",
        start: &|| trials.invoke_measure_pattern(),
        told: &|| toast_says(ui, "The pattern could not be measured"),
        free: &|| !trials.get_pattern_measuring(),
        again: &|| {
            trials.get_selected() == number
                && !trials.get_pattern_missing()
                && !trials.get_pattern_measuring()
        },
    };
    run_row(ctx, &row)
}

/// The re-score and the pattern measurement of Trials and the small sweep of Tune say why their
/// thread did not start, are free again, and work the next time.
pub(super) fn a_refused_trial_or_tune_thread_fails_only_its_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_design(ctx, "refused-trials") else {
        return;
    };
    let Some(number) = trials_rescore(ctx, &ui) else {
        return;
    };
    if !trials_pattern(ctx, &ui, number) || !tune_sweep(ctx, &ui) {
        return;
    }
    ctx.check_health("refused trial threads");
}
