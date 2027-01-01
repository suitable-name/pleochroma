//! Optimize's live cancellation, no-candidate result, and successful result.

use super::{Card, TALL_INSPECTOR, start_optimize, template_design, wait_until_solved};
use crate::scenarios::stone_preview::{optimize_one_candidate, wait_for_optimize};
use crate::support::{Ctx, app::{pump, wait_until}, driving};
use pleochroma_cut::{EditorModel, MainWindow, OptimizeModel, OptimizeRunState,
    harness_routes::control::Control, harness_support};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// Waits for the run to end; `false` when it did not.
fn optimize_ended(ctx: &mut Ctx<'_>, ui: &MainWindow, phase: &str) -> bool {
    let ended = wait_for_optimize(ctx, ui, phase, Duration::from_secs(600));
    pump(300);
    ended
}

/// Fails unless the status sentence is on the screen.
fn expect_said(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>, when: &str) {
    let status = editor.get_optimize_status();
    let shown = status_shows(ctx, status.as_str());
    ctx.expect(
        shown,
        "optimize-ending-said",
        format!("{when}: the tab does not show {status:?}"),
    );
}

fn status_shows(ctx: &Ctx<'_>, status: &str) -> bool {
    !status.is_empty()
        && !Control::named(status).role(uiprobe::AccessibleRole::Text)
            .inside_component("RunStatusBox")
            .find_all(&ctx.app.main_view()).is_empty()
}

/// A successful run keeps its status behind the Optimize results' Details control.
fn reveal_optimize_details(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>) {
    let status = editor.get_optimize_status();
    if !ctx.expect(
        !status.is_empty() && !status_shows(ctx, &status),
        "optimize-ending-said",
        format!("the Found status should be behind Details: {status:?}"),
    ) {
        return;
    }
    let details = Control::named("Details").inside_component("OptimizeResults");
    let pressed = driving::scroll_to(ctx.app, "EditorView", details)
        .and_then(|()| driving::press(ctx.app, details));
    let credit = match pressed {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "optimize-ending-said", format!("after a normal run: {why}"));
            return;
        }
    };
    let opened = Control::named("Hide details").inside_component("OptimizeResults");
    let shown = wait_until(Duration::from_secs(5), || {
        !opened.find_all(&ctx.app.main_view()).is_empty() && status_shows(ctx, &status)
    });
    let same_status = shown && editor.get_optimize_status() == status;
    credit.judge(same_status);
    ctx.expect(same_status, "optimize-ending-said", format!("Details should reveal {status:?}"));
}

/// A run cancelled at once, a run that cannot improve and a normal run each say how they ended.
pub(super) fn optimize_endings(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !wait_until_solved(ctx) {
        return;
    }
    ctx.app.set_size(1440, 3200);
    editor.set_inspector_tab(2);
    editor.set_inspector_collapsed(false);
    editor.set_inspector_height(TALL_INSPECTOR);
    pump(300);

    start_optimize(&editor);
    if !ctx.expect(
        editor.get_optimize_running()
            && harness_support::running_jobs().contains(&LongJob::Optimize.id()),
        "optimize-cancel-start",
        format!("the run did not start before Cancel: {}", editor.get_optimize_status()),
    ) {
        return;
    }
    editor.invoke_optimize_cancel();
    if !optimize_ended(ctx, &ui, "the cancelled Optimize run ends") {
        return;
    }
    let status = editor.get_optimize_status();
    ctx.expect(
        status.as_str() == "Optimize cancelled.",
        "optimize-ending-said",
        format!("a run cancelled at once reads {status:?}"),
    );
    expect_said(ctx, &editor, "cancelled");

    if !optimize_without_a_candidate(ctx, &ui) {
        return;
    }

    if optimize_one_candidate(ctx, &ui, Duration::from_secs(600)) {
        pump(300);
        reveal_optimize_details(ctx, &editor);
    }
}

/// Allows the search to start, but keeps its one axial proposal outside the authored ranges.
fn optimize_without_a_candidate(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<OptimizeModel>();
    let editor = ui.global::<EditorModel>();
    let Some(design) = harness_support::editor_design() else {
        return ctx.expect(false, "optimize-narrow-ranges", "the search has no starting design");
    };
    let starts = model.get_starts_text();
    let polish = editor.get_optimize_polish_enabled();
    let keep_look = model.get_keep_look();
    let ranges_open = model.get_ranges_open();

    if !narrow_angle_ranges(ctx, &model, &design) {
        return false;
    }
    editor.set_optimize_seed_text("0".into());
    editor.set_optimize_budget_text("1".into());
    model.set_starts_text("1".into());
    model.set_keep_look(false);
    editor.set_optimize_polish_enabled(false);
    start_optimize(&editor);
    let started = editor.get_optimize_running()
        && harness_support::running_jobs().contains(&LongJob::Optimize.id());
    let finished = ctx.expect(started, "optimize-narrow-start", "the narrow search did not start")
        && optimize_ended(ctx, ui, "the no-candidate Optimize run ends");
    let status = editor.get_optimize_status();
    let no_candidates = finished && model.get_run_state() == OptimizeRunState::Nothing
        && model.get_candidate_rows().row_count() == 0 && model.get_has_results()
        && model.get_selected_candidate() == -1 && model.get_baseline_row().rank == "Start"
        && !editor.get_optimize_can_apply()
        && status_says_no_candidate(&status)
        && harness_support::editor_design()
            .is_some_and(|current| current == design && current.tier_ids_eq(&design));
    let visible = ctx.expect(
        no_candidates && status_shows(ctx, &status),
        "optimize-ending-said",
        format!("the narrow search must finish with no candidate and say why: {status:?}"),
    );
    model.invoke_reset_ranges();
    model.set_ranges_open(ranges_open);
    model.invoke_ranges_toggled(ranges_open);
    model.set_starts_text(starts);
    model.set_keep_look(keep_look);
    editor.set_optimize_polish_enabled(polish);
    visible && ctx.expect(!model.get_ranges_customised(), "optimize-default-ranges", "Reset Ranges did not restore the default search space")
}

fn narrow_angle_ranges(
    ctx: &mut Ctx<'_>,
    model: &OptimizeModel<'_>,
    design: &pleochroma_cut_core::Design,
) -> bool {
    model.set_ranges_open(true);
    model.invoke_ranges_toggled(true);
    let rows = model.get_range_rows();
    let mut bounds = Vec::new();
    for row in rows.iter().filter(|row| !row.driven) {
        let index = usize::try_from(row.tier_index).ok();
        let Some(tier) = index.and_then(|index| design.tiers.get(index)) else {
            return ctx.expect(false, "optimize-narrow-ranges", "the range table names an absent tier");
        };
        let angle = tier.angle_deg.abs();
        // Keep a positive width for worker preflight. The first axial stretch is much wider.
        let low = (angle - 0.0001).to_string();
        let high = (angle + 0.0001).to_string();
        model.invoke_range_edited(row.tier_index, low.clone().into(), high.clone().into());
        bounds.push((row.tier_index, low, high));
    }
    let taken = !bounds.is_empty() && model.get_ranges_customised()
        && bounds.iter().all(|(index, low, high)| {
            model.get_range_rows().iter().any(|row| {
                row.tier_index == *index && row.min_text == low.as_str() && row.max_text == high.as_str()
            })
        });
    ctx.expect(taken, "optimize-narrow-ranges", "the angle ranges did not take both finite limits")
}

fn status_says_no_candidate(status: &str) -> bool {
    status.strip_prefix("No better arrangement found in 1 evaluation, ")
        .and_then(|after| after.split_once(" s. "))
        .is_some_and(|(duration, reason)| {
            duration.parse::<f32>().is_ok_and(|seconds| seconds.is_finite() && seconds >= 0.0)
                && reason == "The tiers it was allowed to change produced no better feasible result within this budget, so nothing was changed. No meets were relaxed."
        })
}
