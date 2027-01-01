//! Scenarios: Set as Baseline and Compare to Baseline against the real solve and measuring workers,
//! the solve held at a gate so the order is fixed, not timed.

use super::{
    Scenario,
    dialogs::nudge_first_tier,
    editor::{Card, install_template_replacement, solved_template},
    existing_install,
};
use crate::support::{Ctx, stays};
use pleochroma_cut::{BaselineModel, EditorModel, MainWindow, RetargetModel, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a step is waited for.
const STEP_BOUND: Duration = Duration::from_secs(60);

/// What the design that changed under a waiting comparison is told.
const DESIGN_MOVED: &str =
    "The design changed before the comparison was ready. Choose Compare to Baseline again.";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_comparison_of_a_design_that_moved_on_is_not_shown",
            seed: existing_install,
            run: a_comparison_of_a_design_that_moved_on_is_not_shown,
        },
        Scenario {
            name: "set_baseline_holds_the_design_at_the_press_and_a_later_design_replaces_it",
            seed: existing_install,
            run: set_baseline_holds_the_design_at_the_press_and_a_later_design_replaces_it,
        },
        Scenario {
            name: "a_comparison_waits_for_the_masts_of_both_sides",
            seed: existing_install,
            run: a_comparison_waits_for_the_masts_of_both_sides,
        },
        Scenario {
            name: "the_comparison_measures_on_its_worker",
            seed: existing_install,
            run: the_comparison_measures_on_its_worker,
        },
    ]
}

/// Nudges the first tier; a finding when the design did not change.
fn nudged(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ctx.expect(
        nudge_first_tier(ui),
        "edit-design",
        "nudging tier 0 did not change the design",
    )
}

/// The design is edited while the comparison waits for its depths: no table, one sentence.
fn a_comparison_of_a_design_that_moved_on_is_not_shown(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let _auto = harness_support::hold_auto_solve_off();
    let gate = harness_support::WRITE_SOLVE_WORKERS.block();
    if !nudged(ctx, &ui) {
        return;
    }
    ui.global::<EditorModel>().invoke_compare_to_snapshot();
    if !ctx.wait_for("the comparison's solve is held", STEP_BOUND, || {
        gate.waiting() == 1
    }) || !nudged(ctx, &ui)
    {
        return;
    }
    gate.release();
    ctx.wait_for("the comparison says the design changed", STEP_BOUND, || {
        ui.get_toast_message() == DESIGN_MOVED
    });
    ctx.expect(
        !ui.global::<RetargetModel>().get_compare_open(),
        "stale-comparison-closed",
        "a comparison of a design that changed was shown",
    );
    ctx.check_health("a comparison of a moved design");
}

/// Set as Baseline stores at once; a design opened before the held solve lands keeps its own.
fn set_baseline_holds_the_design_at_the_press_and_a_later_design_replaces_it(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let baseline = ui.global::<BaselineModel>();
    let gate = harness_support::WRITE_SOLVE_WORKERS.block();
    if !nudged(ctx, &ui) {
        return;
    }
    ui.global::<EditorModel>().invoke_snapshot_design();
    if !ctx.wait_for("the Baseline is the one set", STEP_BOUND, || {
        baseline.get_label().starts_with("Baseline: set")
    }) {
        return;
    }
    if let Err(why) = install_template_replacement(ctx.app, Card::First) {
        ctx.expect(false, "template-design", why);
        return;
    }
    if !ctx.wait_for("the opened design is the Baseline", STEP_BOUND, || {
        baseline.get_label().starts_with("Baseline: opened")
    }) {
        return;
    }
    gate.release();
    let kept = stays(
        "the Baseline is the opened design",
        Duration::from_secs(3),
        || baseline.get_label().starts_with("Baseline: opened"),
    );
    ctx.expect(
        kept.is_ok(),
        "late-baseline",
        kept.err().unwrap_or_default(),
    );
    ctx.check_health("a Baseline replaced by a later design");
}

/// Neither side has depths when Compare is pressed: both are solved, then the table opens.
fn a_comparison_waits_for_the_masts_of_both_sides(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let _auto = harness_support::hold_auto_solve_off();
    if !nudged(ctx, &ui) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.invoke_snapshot_design();
    if !nudged(ctx, &ui) {
        return;
    }
    editor.invoke_compare_to_snapshot();
    let retarget = ui.global::<RetargetModel>();
    if !ctx.wait_for("the comparison opens", STEP_BOUND, || {
        retarget.get_compare_open()
    }) {
        return;
    }
    let margin = retarget
        .get_compare_rows()
        .row_data(0)
        .map(|row| row.mast_change.to_string());
    ctx.expect(
        margin.as_deref().is_some_and(|margin| margin != "-"),
        "both-sides-solved",
        format!("the first row's depth difference is {margin:?}"),
    );
    retarget.invoke_compare_close();
    ctx.check_health("a comparison that waited for both sides");
}

/// With both sides solved the panel still opens only when the worker is done, complete.
fn the_comparison_measures_on_its_worker(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let retarget = ui.global::<RetargetModel>();
    ui.global::<EditorModel>().invoke_compare_to_snapshot();
    ctx.expect(
        !retarget.get_compare_open(),
        "measured-off-the-window",
        "the comparison was open in the turn of the call",
    );
    if !ctx.wait_for("the comparison opens", STEP_BOUND, || {
        retarget.get_compare_open()
    }) {
        return;
    }
    let label = retarget.get_compare_label().to_string();
    ctx.expect(
        label.lines().count() == 2,
        "comparison-complete",
        format!("the label is {label:?}"),
    );
    retarget.invoke_compare_close();
    ctx.check_health("a comparison measured on its worker");
}
