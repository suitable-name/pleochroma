//! Scenarios: the printed proportions typed while a finished Optimize result waits.

use std::time::Duration;

use pleochroma_cut::{EditorModel, OptimizeModel, harness_support};
use slint::ComponentHandle;

use super::super::{Scenario, editor::solved_template, existing_install};
use crate::support::{Ctx, app::pump};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "optimize_applies_after_a_printed_figure_was_typed",
        seed: existing_install,
        run: optimize_applies_after_a_printed_figure_was_typed,
    }]
}

/// A printed figure typed while an Optimize result waits leaves the result applicable.
fn optimize_applies_after_a_printed_figure_was_typed(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let model = ui.global::<OptimizeModel>();
    model.set_candidates(3);
    editor.set_optimize_budget_text("40".into());
    model.invoke_settings_edited();
    pump(300);
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    ctx.wait_for("Optimize ends", Duration::from_mins(20), || {
        !editor.get_optimize_running()
    });
    if !ctx.expect(
        editor.get_optimize_can_apply(),
        "optimize-proposed-a-change",
        "nothing to apply",
    ) {
        return;
    }
    editor.invoke_commit_printed_proportion("vol-w3".into(), "1.3".into());
    pump(300);
    let dump = harness_support::editor_design_dump();
    let mark = harness_support::message_mark();
    editor.invoke_optimize_apply();
    ctx.wait_for("the angles change", Duration::from_secs(30), || {
        harness_support::editor_design_dump() != dump
    });
    let discarded = harness_support::messages_since(mark)
        .iter()
        .any(|message| message.text.starts_with("Result discarded"));
    ctx.expect(
        !discarded,
        "not-discarded",
        "the result was discarded after a printed figure",
    );
    ctx.check_health("Optimize after a printed figure");
}
