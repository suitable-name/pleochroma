//! Deep Solve cancellation and the progress and results that arrive afterwards.

use super::super::{design_helpers::allow_deep_solve, editor::solved_template};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    EditorModel, harness_effects::DeepSolveEnd,
    harness_support::{self, DeliveryHold},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The search ends, Cancel is pressed, then the report arrives: it changes nothing.
pub(super) fn a_report_that_finished_before_cancel_is_not_shown(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !allow_deep_solve(ctx, &ui, "Lower Girdle", "Pavilion Main, Girdle") {
        return;
    }
    let editor = ui.global::<EditorModel>();
    let hold = harness_support::DEEP_SOLVE_LANDINGS.hold_next();
    editor.invoke_deep_solve();
    if !ctx.wait_for("the report waits", Duration::from_secs(120), || {
        hold.parked() == 1
    }) {
        return;
    }
    editor.invoke_deep_solve_cancel();
    let status = editor.get_deep_solve_status();
    let rows = editor.get_deep_solve_tier_rows().row_count();
    hold.release();
    ctx.wait_for("the held report is handled", Duration::from_secs(30), || {
        hold.kept().len() == 1
    });
    ctx.expect(
        hold.kept() == [false]
            && editor.get_deep_solve_status() == status
            && editor.get_deep_solve_tier_rows().row_count() == rows,
        "report-after-cancel",
        format!(
            "after Cancel the status is {:?}",
            editor.get_deep_solve_status()
        ),
    );
    ctx.check_health("report after Cancel");
}

/// Cancel with no Deep Solve running leaves the verdict and its problem flag.
pub(super) fn cancel_without_a_run_leaves_the_verdict(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_deep_solve_status("Verified.".into());
    editor.set_deep_solve_status_is_problem(true);
    editor.invoke_deep_solve_cancel();
    pump(200);
    ctx.expect(
        editor.get_deep_solve_status().as_str() == "Verified."
            && editor.get_deep_solve_status_is_problem(),
        "cancel-without-a-run",
        format!("the status is {:?}", editor.get_deep_solve_status()),
    );
    ctx.check_health("cancel without a run");
}

/// Checks how the app noted the end of the Deep Solve whose status it shows.
fn expect_noted_end(ctx: &mut Ctx<'_>, expected: Option<DeepSolveEnd>) {
    let noted = harness_support::last_deep_solve_end();
    ctx.expect(
        noted == expected,
        "noted-end",
        format!("the noted end is {noted:?}, expected {expected:?}"),
    );
}

/// Holds an actual posted tick and the report, keeping their own run current until Cancel.
fn hold_progress(
    ctx: &mut Ctx<'_>,
    editor: &EditorModel<'_>,
) -> Option<(DeliveryHold, DeliveryHold)> {
    let progress = harness_support::DEEP_SOLVE_PROGRESS.hold_next();
    let report = harness_support::DEEP_SOLVE_LANDINGS.hold_next();
    editor.invoke_deep_solve();
    ctx.wait_for("a current run has posted progress and its report", Duration::from_secs(30), || {
        editor.get_deep_solve_running()
            && progress.parked() > 0
            && report.parked() == 1
            && progress.request().is_some()
            && progress.request() == report.request()
    })
    .then_some((progress, report))
}

fn reject_progress(ctx: &mut Ctx<'_>, progress: &DeliveryHold) -> bool {
    let arrivals = progress.parked();
    progress.release();
    ctx.wait_for("the held progress reaches the status guard", Duration::from_secs(30), || {
        arrivals > 0 && progress.kept().len() == arrivals
    }) && ctx.expect(
        progress.kept().iter().all(|kept| !kept),
        "stale-progress-not-accepted",
        format!("the held progress was handled as {:?}", progress.kept()),
    )
}

fn cancelled_progress(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>) -> bool {
    let Some((progress, report)) = hold_progress(ctx, editor) else {
        return false;
    };
    expect_noted_end(ctx, None);
    editor.invoke_deep_solve_cancel();
    expect_noted_end(ctx, Some(DeepSolveEnd::Cancelled));
    let cancelled = editor.get_deep_solve_status();
    if !reject_progress(ctx, &progress) {
        return false;
    }
    report.release();
    ctx.wait_for("the cancelled report also arrives", Duration::from_secs(30), || {
        report.kept() == [false]
    }) && ctx.expect(
        !editor.get_deep_solve_running() && editor.get_deep_solve_status() == cancelled,
        "cancelled-tick",
        format!("after Cancel the status is {:?}", editor.get_deep_solve_status()),
    )
}

fn replacement_progress(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>) {
    let Some((progress, old_report)) = hold_progress(ctx, editor) else {
        return;
    };
    editor.invoke_deep_solve_cancel();
    old_report.release();
    if !ctx.wait_for("the old report is rejected", Duration::from_secs(30), || {
        old_report.kept() == [false]
    }) {
        return;
    }

    // Only the old run is held by the progress gate. Let the new run's actual progress paint,
    // but keep its completion queued while delivering the old progress over its active display.
    let new_report = harness_support::DEEP_SOLVE_LANDINGS.hold_next();
    harness_support::DEEP_SOLVE_TICKS.clear();
    editor.invoke_deep_solve();
    editor.set_deep_solve_status("the new run's line".into());
    let active = ctx.wait_for(
        "the replacement shows its own progress while its report waits",
        Duration::from_secs(30),
        || {
            editor.get_deep_solve_running()
                && new_report.parked() == 1
                && new_report.request().is_some()
                && new_report.request() != progress.request()
                && harness_support::DEEP_SOLVE_TICKS.seen().contains(&true)
                && editor.get_deep_solve_status().starts_with("Deep solving... ")
        },
    );
    if !active {
        return;
    }
    let shown = editor.get_deep_solve_status();
    if !reject_progress(ctx, &progress) {
        return;
    }
    ctx.expect(
        editor.get_deep_solve_running() && editor.get_deep_solve_status() == shown
            && new_report.parked() == 1,
        "replaced-tick",
        format!("the replaced run repainted the status: {:?}", editor.get_deep_solve_status()),
    );
    editor.invoke_deep_solve_cancel();
    new_report.release();
    ctx.wait_for("the replacement report is dropped after its Cancel", Duration::from_secs(30), || {
        new_report.kept() == [false]
    });
}

/// Progress must be discarded after Cancel and when it belongs to a run other than the current one.
pub(super) fn stale_deep_solve_progress_changes_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !allow_deep_solve(ctx, &ui, "Lower Girdle", "Pavilion Main, Girdle") {
        return;
    }
    let editor = ui.global::<EditorModel>();
    if !cancelled_progress(ctx, &editor) {
        return;
    }
    replacement_progress(ctx, &editor);
    ctx.check_health("stale Deep Solve progress");
}
