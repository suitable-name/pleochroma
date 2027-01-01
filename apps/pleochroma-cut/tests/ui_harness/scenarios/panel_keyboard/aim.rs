//! The aim of an Optimize run is what it was started with, also when another tile is picked while
//! it searches: the next estimate knows which kind of run its speed was measured on.

use super::{LAPTOP_WIDTH, OPTIMIZE_TAB, Scenario, resize};
use super::super::{
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{Ctx, driving};
use pleochroma_cut::{
    EditorModel, OptimizeModel,
    harness_routes::control::Control,
    harness_support::{self, OptimizeFinish},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The estimate's ending without a speed that carries over to Balanced.
const ROUGH: &str =
    "(a rough guess from the design size; the next run is estimated from this one).";
/// The two endings for a Lively estimate, depending on whether a rate was learned.
const UNMEASURED_LIVELY: &str = "(each try also rocks the stone).";
const MEASURED_LIVELY: &str = "(from your last run on this design; each try also rocks the stone).";

pub(super) fn scenario() -> Scenario {
    Scenario {
        name: "changing_the_aim_during_a_run_does_not_change_what_the_run_was",
        seed: existing_install,
        run: changing_the_aim_during_a_run_does_not_change_what_the_run_was,
    }
}

fn objective_is(model: &OptimizeModel<'_>, label: &str) -> bool {
    usize::try_from(model.get_preset_index())
        .ok()
        .and_then(|index| model.get_preset_labels().row_data(index))
        .is_some_and(|picked| picked.as_str() == label)
}

/// Presses the objective tile `label` and judges it by the objective the model then holds.
fn pick_objective(ctx: &mut Ctx<'_>, model: &OptimizeModel<'_>, label: &str) -> bool {
    let control = Control::named(label).inside_component("OptimizeObjective");
    match driving::press(ctx.app, control) {
        Ok(credit) => {
            let picked = objective_is(model, label);
            credit.judge(picked);
            ctx.expect(picked, "aim-of-the-run", format!("did not select {label}"))
        }
        Err(why) => ctx.expect(false, "aim-of-the-run", why),
    }
}

/// Independently decides when a completed run can teach the estimate its evaluation rate.
fn lively_ending(finished: OptimizeFinish) -> &'static str {
    // At least 20 evaluations and time left after full scoring the baseline and candidates,
    // with an allowance for one candidate even if none was returned.
    let full_scoring_seconds = (finished.candidates.max(1) + 1) as f64 * 30.08;
    let elapsed = f64::from(finished.elapsed_secs);
    if finished.evaluations >= 20 && elapsed.is_finite() && elapsed > full_scoring_seconds {
        MEASURED_LIVELY
    } else {
        UNMEASURED_LIVELY
    }
}

fn judge_estimates(ctx: &mut Ctx<'_>, model: &OptimizeModel<'_>, finished: OptimizeFinish) {
    model.invoke_settings_edited();
    let balanced = model.get_estimate_text();
    ctx.expect(
        balanced.ends_with(ROUGH),
        "aim-of-the-run",
        format!("Balanced says {balanced:?} after {finished:?}"),
    );
    if pick_objective(ctx, model, "Lively") {
        let lively = model.get_estimate_text();
        let wanted = lively_ending(finished);
        ctx.expect(
            lively.ends_with(wanted),
            "aim-of-the-run",
            format!("Lively says {lively:?}, expected ending {wanted:?} after {finished:?}"),
        );
    }
}

fn changing_the_aim_during_a_run_does_not_change_what_the_run_was(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let model = ui.global::<OptimizeModel>();
    if !ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    ) {
        return;
    }
    editor.set_inspector_tab(OPTIMIZE_TAB);
    editor.set_inspector_collapsed(false);
    // The tiles must be inside the dock: a lookup does not find what is scrolled out of view.
    if !resize(ctx, LAPTOP_WIDTH) || !pick_objective(ctx, &model, "Lively") {
        return;
    }
    editor.set_optimize_budget_text("40".into());
    model.invoke_settings_edited();
    let first_estimate = model.get_estimate_text();
    if !ctx.expect(
        objective_is(&model, "Lively") && first_estimate.ends_with(UNMEASURED_LIVELY),
        "aim-of-the-run",
        format!("the aim at dispatch must be Lively with no measured rate, got {first_estimate:?}"),
    ) {
        return;
    }
    let hold = harness_support::OPTIMIZE_LANDINGS.hold_next();
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    let Some(job) = hold.request() else {
        ctx.expect(false, "aim-of-the-run", "the Lively run did not start");
        return;
    };
    let watch = harness_support::watch_optimize_finish(job);
    if !ctx.wait_for("the Lively report waits", Duration::from_mins(20), || {
        hold.parked() == 1
    }) || !pick_objective(ctx, &model, "Balanced") {
        return;
    }
    if !ctx.expect(
        hold.request() == Some(job) && hold.parked() == 1 && editor.get_optimize_running(),
        "aim-of-the-run",
        "the original run must still be active and held after selecting Balanced",
    ) {
        return;
    }

    hold.release();
    if !ctx.wait_for(
        "the held Optimize report lands",
        Duration::from_secs(60),
        || !hold.kept().is_empty() && !editor.get_optimize_running(),
    ) {
        return;
    }
    let kept = hold.kept();
    if !ctx.expect(
        kept == [true],
        "aim-of-the-run",
        format!("the app must keep one landing for job {job}, got {kept:?}"),
    ) {
        return;
    }
    let Some(finished) = watch.finished() else {
        ctx.expect(false, "aim-of-the-run", "the held job did not complete its search");
        return;
    };
    if ctx.expect(
        finished.pattern_term == Some(true)
            && objective_is(&model, "Balanced")
            && model.get_has_results()
            && !model.get_results_stale(),
        "aim-of-the-run",
        format!(
            "the current result must be from the original Lively run with Balanced selected: \
             {finished:?}"
        ),
    ) {
        judge_estimates(ctx, &model, finished);
    }
    ctx.check_health("another aim picked during a run");
}
