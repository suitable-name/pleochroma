//! Re-scoring a kept trial, through the blocker and the live activity chip.

use super::{BY_OPTIMIZE, dialogs, open_tier_form, start_optimize, wait_until_solved};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{
    ActivityModel, EditorModel, MainWindow, TrialsModel, VariantsModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{long_jobs::LongJob, trials::RESCORE_FIRST_TEXT};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// Keeps trial 1 while the strip's figures are held, then changes the live scoring material.
/// A trial still waiting for its own strip figures does not by itself offer Re-score Trials.
fn unscored_trial(ctx: &mut Ctx<'_>) -> Option<(MainWindow, Design)> {
    let ui = open_tier_form(ctx)?;
    pump(1000);
    let figures = harness_support::hold_long_job(&ui, LongJob::BaselineFigures);
    if !ctx.expect(
        dialogs::nudge_first_tier(&ui),
        "trial-edited",
        "the tier nudge did not change the design while Baseline figures were held",
    ) || !wait_until_solved(ctx) {
        return None;
    }
    let trials = ui.global::<TrialsModel>();
    trials.invoke_keep_trial();
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    if !ctx.wait_for("trial 1 is kept without figures", Duration::from_secs(10), || {
        trials.get_rows().iter().any(|row| row.number == 1 && !row.has_metrics)
    }) {
        return None;
    }
    let Some(before) = harness_support::editor_design() else {
        ctx.expect(false, "trial-rescore-material", "the trial has no open source design");
        return None;
    };
    if !change_trial_scoring_material(ctx, &ui, &before) {
        return None;
    }
    trials.invoke_select(1);
    let ready = || {
        trials.get_selected() == 1 && trials.get_rescore_needed()
            && trials.get_rows().iter().any(|row| row.number == 1 && !row.has_metrics)
    };
    let needed = ctx.wait_for("the unscored trial is picked for re-score in a different material", Duration::from_secs(10), ready);
    drop(figures);
    let unscored = needed && ready();
    ctx.expect(unscored, "trial-unscored", format!(
        "selected {}, needs re-score {}, trial 1 has figures {:?}",
        trials.get_selected(), trials.get_rescore_needed(),
        trials.get_rows().iter().find(|row| row.number == 1).map(|row| row.has_metrics),
    )).then_some((ui, before))
}

fn change_trial_scoring_material(ctx: &mut Ctx<'_>, ui: &MainWindow, before: &Design) -> bool {
    let first = before.material.name.as_deref().unwrap_or_default();
    let target = if first.eq_ignore_ascii_case("Sapphire") { "Diamond" } else { "Sapphire" };
    let choices = ui.global::<ViewportModel>().get_material_options();
    let Some(wanted) = choices.iter().find(|name| name.as_str() == target) else {
        return ctx.expect(false, "trial-rescore-material", format!("{target} is not in the material list"));
    };
    let result = ui.global::<EditorModel>().invoke_apply_named_material(wanted, 0.0);
    ctx.expect(
        result == 0,
        "trial-rescore-material",
        format!("the editor refused to change the trial's scoring material to {target}: {result}"),
    ) && ctx.wait_for("the intended material is stored on the same live design", Duration::from_secs(10), || {
        harness_support::editor_design().is_some_and(|design| {
            design.material.name.as_deref() == Some(target)
                && design.material != before.material
                && design.tiers == before.tiers && design.tier_ids_eq(before)
        })
    })
}

pub(super) fn a_run_of_the_trials_view_and_an_optimize_refuse_each_other(ctx: &mut Ctx<'_>) {
    let Some((ui, original)) = unscored_trial(ctx) else {
        return;
    };
    let trials = ui.global::<TrialsModel>();
    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    let mark = harness_support::message_mark();
    trials.invoke_rescore();
    ctx.expect_message(mark, "info", BY_OPTIMIZE);
    ctx.expect(
        !trials.get_rescoring(),
        "rescore-refused",
        "the re-score runs beside Optimize",
    );
    let mark = harness_support::message_mark();
    trials.invoke_measure_pattern();
    ctx.expect_message(mark, "info", RESCORE_FIRST_TEXT);
    drop(held);

    // Pattern measurement checks the scoring material before checking other active jobs.
    // Undo the material change so this press reaches the genuine Optimize blocker.
    ui.global::<EditorModel>().invoke_undo();
    if !ctx.wait_for("Undo restores the original material for the selected trial", Duration::from_secs(10), || {
        harness_support::editor_design().is_some_and(|design| {
            design == original && design.tier_ids_eq(&original)
        })
    }) {
        return;
    }
    if trials.get_selected() != 1 {
        trials.invoke_select(1);
    }
    if !ctx.expect(trials.get_selected() == 1, "trial-pattern-picked", "trial 1 is no longer selected") {
        return;
    }
    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    let mark = harness_support::message_mark();
    trials.invoke_measure_pattern();
    ctx.expect_message(mark, "info", BY_OPTIMIZE);
    ctx.expect(!trials.get_pattern_measuring(), "pattern-refused", "the pattern ran beside Optimize");
    drop(held);

    let held = harness_support::hold_long_job(&ui, LongJob::TrialScores);
    let mark = harness_support::message_mark();
    start_optimize(&ui.global::<EditorModel>());
    ctx.expect_message(
        mark,
        "info",
        "Re-score Trials is running. Wait for it to finish or cancel it first.",
    );
    drop(held);
    ctx.check_health("trials and optimize refuse each other");
}

pub(super) fn cancel_on_the_chip_ends_a_rescore(ctx: &mut Ctx<'_>) {
    let Some((ui, _)) = unscored_trial(ctx) else {
        return;
    };
    let trials = ui.global::<TrialsModel>();
    let mark = harness_support::message_mark();
    let finished = harness_support::finished_held_trial_scores();
    let held = harness_support::TRIAL_SCORE_WORKERS.block();
    let design = harness_support::editor_design_dump();
    let row = || trials.get_rows().iter().find(|row| row.number == 1)
        .map(|row| (row.label, row.note, row.has_metrics));
    let before = row();
    ctx.app.set_size(1600, 2000);
    let start = Control::named("Re-score Trials").inside_component("TrialsView");
    let launch = driving::scroll_to(ctx.app, "EditorView", start)
        .and_then(|()| driving::press(ctx.app, start));
    let credit = match launch {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "rescore-start", why);
            return;
        }
    };
    let activity = ui.global::<ActivityModel>();
    let chip = || activity.get_activities().iter().any(|item| item.label == "Re-score Trials");
    let started = ctx.wait_for("the actual re-score worker reaches its gate with the chip active", Duration::from_secs(10), || {
        held.waiting() == 1 && trials.get_rescoring() && chip()
            && harness_support::running_jobs().contains(&LongJob::TrialScores.id())
    });
    credit.judge(started);
    if !ctx.expect(started, "rescore-chip", "no running re-score and cancellable chip") {
        return;
    }
    let cancel = Control::named("Cancel Re-score Trials").inside_component("ActivityChip");
    let credit = match driving::press(ctx.app, cancel) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "rescore-cancelled", why);
            return;
        }
    };
    let stopped = || {
        !trials.get_rescoring() && !chip()
            && !harness_support::running_jobs().contains(&LongJob::TrialScores.id())
            && trials.get_selected() == 1 && trials.get_rescore_needed()
            && before.as_ref().is_some_and(|(_, _, scored)| !scored)
            && row() == before && design.is_some() && harness_support::editor_design_dump() == design
    };
    let cancelled = ctx.wait_for("Cancel drops the re-score while its worker is still held", Duration::from_secs(10), || {
        held.waiting() == 1 && harness_support::finished_held_trial_scores() == finished && stopped()
    });
    held.release();
    let returned = ctx.wait_for("the cancelled re-score worker returns after release", Duration::from_secs(10), || {
        harness_support::finished_held_trial_scores() == finished + 1
    });
    let ended = cancelled && returned && stopped();
    credit.judge(ended);
    ctx.expect(ended, "rescore-cancelled", "the cancelled worker must return without any late change to trial 1 or the design");
    let failed: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.text.contains("failed"))
        .map(|message| message.text)
        .collect();
    ctx.expect(failed.is_empty(), "rescore-quiet", format!("{failed:?}"));
    ctx.check_health("cancel a re-score on its chip");
}
