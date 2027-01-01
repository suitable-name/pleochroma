//! Scenarios of the Retarget dialog over an edited design: opened directly after an edit, while
//! the edit still waits to be written, it is made for the edited design; its stale mark is true
//! through Recompute, a new opening and both stages; its sliders leave the main picture alone;
//! a window closed during a search leaves nothing.

use super::{
    Scenario,
    editor::{solved_template, tier_angle},
    existing_install,
    retarget_refusals::search_and_total,
};
use crate::support::{Ctx, app::pump, settle_solid_view};
use pleochroma_cut::{CompareModel, EditorModel, MainWindow, RetargetModel, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let scenario = |name, run: fn(&mut Ctx<'_>)| Scenario {
        name,
        seed: existing_install,
        run,
    };
    vec![
        scenario(
            "retarget_opened_right_after_a_nudge_is_not_stale",
            retarget_opened_right_after_a_nudge_is_not_stale,
        ),
        scenario(
            "recompute_takes_the_stale_mark_away_and_apply_works",
            recompute_takes_the_stale_mark_away_and_apply_works,
        ),
        scenario(
            "a_reopened_dialog_starts_without_the_stale_mark",
            a_reopened_dialog_starts_without_the_stale_mark,
        ),
        scenario(
            "the_seed_rows_of_the_optimize_stage_are_marked_after_an_edit",
            the_seed_rows_of_the_optimize_stage_are_marked_after_an_edit,
        ),
        scenario(
            "a_crown_tick_plans_nothing_in_the_picture",
            a_crown_tick_plans_nothing_in_the_picture,
        ),
        scenario(
            "a_window_closed_during_a_retarget_search_leaves_nothing",
            a_window_closed_during_a_retarget_search_leaves_nothing,
        ),
        scenario(
            "switching_the_look_off_changes_the_estimate_on_screen",
            switching_the_look_off_changes_the_estimate_on_screen,
        ),
        scenario(
            "the_pane_of_a_design_that_does_not_solve_says_why",
            the_pane_of_a_design_that_does_not_solve_says_why,
        ),
        scenario(
            "a_failed_check_is_told_by_the_verdict",
            a_failed_check_is_told_by_the_verdict,
        ),
    ]
}

/// A check whose stone cannot be built gives its own reason on the comparison pane.
fn the_pane_of_a_design_that_does_not_solve_says_why(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let _fault = harness_support::fail_next_prevalidation();
    ui.global::<RetargetModel>().invoke_open();
    wait_for_verdict(ctx, &ui);
    pump(200);
    let status = ui.global::<CompareModel>().get_status();
    ctx.expect(
        status.contains("injected") && !status.contains("no longer applies"),
        "pane-says-why",
        format!("the pane says {status:?}"),
    );
}

/// A check that fails is told by the verdict above a table that stays, and Apply is off.
fn a_failed_check_is_told_by_the_verdict(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let fault = harness_support::fail_next_prevalidation();
    let model = ui.global::<RetargetModel>();
    model.invoke_open();
    ctx.wait_for("the Retarget check answers", Duration::from_secs(60), || {
        model.get_validity_state() >= 2
    });
    pump(200);
    let apply_enabled = ctx
        .app
        .main_view()
        .by_label("Apply")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .and_then(|button| button.accessible_enabled());
    ctx.expect(
        fault.reached()
            && model.get_validity_state() == 4
            && !model.get_validity_text().is_empty()
            && model.get_rows().row_count() > 0
            && apply_enabled == Some(false),
        "failed-check-told",
        format!(
            "fault reached {}, verdict {} ({:?}), {} row(s), Apply enabled {apply_enabled:?}",
            fault.reached(),
            model.get_validity_state(),
            model.get_validity_text(),
            model.get_rows().row_count()
        ),
    );
    model.invoke_close();
}

/// The real search spends what the estimate line promised.
fn switching_the_look_off_changes_the_estimate_on_screen(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let retarget = ui.global::<RetargetModel>();
    retarget.set_mode_index(1);
    retarget.invoke_proposal_changed();
    wait_for_verdict(ctx, &ui);
    ctx.wait_for(
        "the probes end",
        Duration::from_secs(120),
        harness_support::probes_idle,
    );
    pump(100);
    retarget.set_keep_look(false);
    retarget.invoke_settings_changed();
    let line = retarget.get_estimate_text();
    let promised = line
        .strip_prefix("Up to ")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|number| number.parse::<i32>().ok());
    let Some(total) = search_and_total(ctx, &ui) else {
        retarget.invoke_close();
        return;
    };
    let matches_search = promised == Some(total);
    ctx.expect(
        !line.contains("in up to 3 runs") && matches_search,
        "estimate-matches-search",
        format!("line {line:?}, search of {total:?} steps"),
    );
    retarget.invoke_close();
}

/// Waits for the dialog's verdict.
fn wait_for_verdict(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<RetargetModel>();
    pump(100);
    ctx.wait_for("the Retarget check ends", Duration::from_secs(60), || {
        model.get_validity_state() != 1
    });
}

/// Changes an angle under the open dialog and waits for the stale mark.
fn nudge_under_the_dialog(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    ui.global::<EditorModel>().invoke_nudge_angle(0, 0.5);
    let model = ui.global::<RetargetModel>();
    ctx.wait_for("the edit marks the dialog", Duration::from_secs(10), || {
        model.get_stale()
    });
}

/// A solved template with the Retarget dialog open and its verdict there.
fn open_dialog(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = solved_template(ctx)?;
    ui.global::<RetargetModel>().invoke_open();
    wait_for_verdict(ctx, &ui);
    Some(ui)
}

fn recompute_takes_the_stale_mark_away_and_apply_works(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let retarget = ui.global::<RetargetModel>();
    nudge_under_the_dialog(ctx, &ui);
    retarget.invoke_proposal_changed();
    wait_for_verdict(ctx, &ui);
    ctx.expect(
        !retarget.get_stale() && retarget.get_validity_state() == 2,
        "recompute-clears",
        format!(
            "stale {}, verdict {} ({:?})",
            retarget.get_stale(),
            retarget.get_validity_state(),
            retarget.get_validity_text()
        ),
    );
    retarget.invoke_apply();
    pump(300);
    ctx.expect(
        !retarget.get_is_open(),
        "apply-after-recompute",
        format!("the dialog stayed open: {:?}", ui.get_toast_message()),
    );
}

fn a_reopened_dialog_starts_without_the_stale_mark(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let retarget = ui.global::<RetargetModel>();
    nudge_under_the_dialog(ctx, &ui);
    retarget.invoke_close();
    retarget.invoke_open();
    ctx.expect(
        !retarget.get_stale(),
        "reopened-fresh",
        "a new opening is marked stale",
    );
}

fn the_seed_rows_of_the_optimize_stage_are_marked_after_an_edit(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let retarget = ui.global::<RetargetModel>();
    retarget.set_mode_index(1);
    retarget.invoke_proposal_changed();
    wait_for_verdict(ctx, &ui);
    nudge_under_the_dialog(ctx, &ui);
    ctx.expect(
        retarget.get_stale(),
        "seed-rows-marked",
        "the seed rows of an old design carry no mark",
    );
    retarget.invoke_proposal_changed();
    wait_for_verdict(ctx, &ui);
    ctx.expect(
        !retarget.get_stale(),
        "seed-rows-fresh",
        "Recompute left the mark",
    );
}

/// How many planned frames the picture was asked for.
fn planned() -> u64 {
    harness_support::hover_diagnostic_snapshot()
        .frames
        .planned_submitted
}

fn a_crown_tick_plans_nothing_in_the_picture(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let retarget = ui.global::<RetargetModel>();
    let settled = settle_solid_view(&ui);
    ctx.expect(settled.is_ok(), "view-settles", format!("{settled:?}"));
    let before = planned();
    retarget.set_crown_fraction(0.2);
    retarget.invoke_proposal_changed();
    wait_for_verdict(ctx, &ui);
    retarget.invoke_close();
    let settled = settle_solid_view(&ui);
    ctx.expect(settled.is_ok(), "view-settles-again", format!("{settled:?}"));
    ctx.expect(
        planned() == before,
        "no-plan",
        format!("{} plans after {before}", planned()),
    );
}

fn a_window_closed_during_a_retarget_search_leaves_nothing(ctx: &mut Ctx<'_>) {
    // Release the scenario's own window handle before checking shutdown for leaks.
    {
        let Some(ui) = open_dialog(ctx) else {
            return;
        };
        let retarget = ui.global::<RetargetModel>();
        retarget.set_mode_index(1);
        retarget.invoke_proposal_changed();
        wait_for_verdict(ctx, &ui);
        retarget.set_effort_index(2);
        retarget.invoke_search();
        ctx.wait_for("the search runs", Duration::from_secs(10), || {
            retarget.get_is_busy()
        });
        let running = harness_support::live_holders();
        ctx.expect(
            ["retarget_actions RETARGET_ASYNC", "optimize_run POLL"]
                .iter()
                .all(|name| running.iter().any(|held| held.ends_with(name))),
            "search-held",
            format!("holders during a search: {running:?}"),
        );
    }
    ctx.app.shutdown();
    let left = harness_support::live_holders();
    ctx.expect(
        left.is_empty(),
        "search-released",
        format!("a closed window still has holders: {left:?}"),
    );
}

fn retarget_opened_right_after_a_nudge_is_not_stale(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let before = tier_angle(&ui, 0);
    // No pump in between: the nudge is still queued when the dialog is asked for.
    ui.global::<EditorModel>().invoke_nudge_angle(0, 0.5);
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    ctx.wait_for(
        "the retarget check ends",
        Duration::from_secs(60),
        || retarget.get_validity_state() != 1,
    );
    if !ctx.expect(
        retarget.get_is_open(),
        "retarget-open",
        "the Retarget dialog did not open",
    ) {
        return;
    }
    ctx.expect(
        !retarget.get_stale(),
        "retarget-fresh",
        "the dialog opened right after a nudge is marked stale",
    );
    ctx.expect(
        tier_angle(&ui, 0) != before,
        "nudge-applied",
        "the queued nudge was not written before the proposal",
    );
    ctx.expect(
        ui.global::<CompareModel>().get_is_open(),
        "retarget-comparison",
        "the comparison pane is empty after the verdict",
    );
}
