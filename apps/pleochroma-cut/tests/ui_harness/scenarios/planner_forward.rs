//! Scenarios: a press in the Rough Planner is answered where the cutter looks. A window that
//! has the result comes forward, and a refusal stands in the planner.
//!
//! By callback: opening the planner, the locate and the rig window, Plan, Save, opening a saved
//! plan, and the planner's links.

use super::{
    Scenario, existing_install,
    planner_held_drag::{planned, saved_stone},
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{RoughPlanModel, RoughPlannerWindow, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a step is waited for.
const STEP_WAIT: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "planner_links_bring_the_main_window_forward",
            seed: existing_install,
            run: links_bring_windows_forward,
        },
        Scenario {
            name: "planner_refusals_are_answered_in_the_planner",
            seed: existing_install,
            run: refusals_are_answered_in_the_planner,
        },
    ]
}

/// Runs `press` and expects exactly one more raised window, `window`.
fn raises(ctx: &mut Ctx<'_>, window: &str, press: impl FnOnce()) {
    let before = harness_support::raised_windows().len();
    press();
    pump(100);
    let added = harness_support::raised_windows().split_off(before);
    ctx.expect(
        added == [window],
        "window-raised",
        format!("{window} expected, raised {added:?}"),
    );
}

/// A second open raises the planner, the locate window and the rig window.
fn second_opens_raise(ctx: &mut Ctx<'_>, planner: &RoughPlannerWindow) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RoughPlanModel>();
    raises(ctx, "RoughPlannerWindow", || model.invoke_open());
    let planner_model = planner.global::<RoughPlanModel>();
    planner_model.invoke_locate_inclusion();
    pump(300);
    raises(ctx, "LocateWindow", || {
        planner_model.invoke_locate_inclusion();
    });
    let Some(locate) = harness_support::locate_window() else {
        ctx.expect(false, "locate-window", "the Locate window is not there");
        return;
    };
    locate.invoke_edit_rigs();
    pump(300);
    raises(ctx, "RigWindow", || locate.invoke_edit_rigs());
}

/// The design name, Show in Library and Open in Editor raise the main window.
fn links_bring_windows_forward(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    second_opens_raise(ctx, &window);
    let model = window.global::<RoughPlanModel>();
    let entry = model
        .get_results()
        .row_data(0)
        .and_then(|result| result.groups.row_data(0))
        .map(|group| group.entry_id);
    let Some(entry) = entry else {
        ctx.expect(false, "plan-group", "the result names no design");
        return;
    };
    raises(ctx, "MainWindow", || model.invoke_select_design(entry));
    raises(ctx, "MainWindow", || model.invoke_show_all_in_library());
    let mark = harness_support::message_mark();
    let before = harness_support::raised_windows().len();
    model.invoke_open_in_editor(0, 0);
    let opened = ctx.wait_for("the stone opens", STEP_WAIT, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.starts_with("Opened '"))
    });
    let added = harness_support::raised_windows().split_off(before);
    ctx.expect(
        opened && added == ["MainWindow"],
        "open-in-editor-raises-the-main-window",
        format!("raised {added:?}"),
    );
}

/// Waits for one message since `mark`, expects it to be the planner's and dismisses it.
fn expect_in_planner(ctx: &mut Ctx<'_>, mark: usize, kind: &str, start: &str) {
    if !ctx.wait_for("the planner answers", STEP_WAIT, || {
        !harness_support::messages_since(mark).is_empty()
    }) {
        return;
    }
    pump(300);
    let log = harness_support::messages_since(mark);
    ctx.expect(
        matches!(
            log.as_slice(),
            [only] if only.window == "RoughPlannerWindow"
                && only.kind == kind
                && only.text.starts_with(start)
        ),
        "refusal-in-the-planner",
        format!("{log:?}"),
    );
    ctx.expect_message(mark, kind, start);
}

/// Saves the shown plan, deletes every design and opens the plan again.
fn open_plan_without_designs(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    if saved_stone(ctx, "Deleted designs").is_none() {
        return false;
    }
    let deleted = rusqlite::Connection::open(harness_support::database_path())
        .map_err(anyhow::Error::from)
        .and_then(|library| {
            pleochroma_vault::db::sqlite::register_sql_functions(&library)?;
            Ok(library.execute("DELETE FROM diagram_entries", [])?)
        });
    if !ctx.expect(deleted.is_ok(), "designs-deleted", format!("{deleted:?}")) {
        return false;
    }
    let model = window.global::<RoughPlanModel>();
    model.set_results_tab(1);
    let listed = ctx.wait_for("the saved plan is listed", STEP_WAIT, || {
        model.get_saved_plans().row_count() > 0
    });
    let Some(row) = model.get_saved_plans().row_data(0).filter(|_| listed) else {
        return false;
    };
    model.invoke_open_saved(row.id);
    ctx.wait_for("the designs read as deleted", STEP_WAIT, || {
        model
            .get_results()
            .row_data(0)
            .and_then(|result| result.groups.row_data(0))
            .is_some_and(|group| group.status.as_str() == "design deleted")
    })
}

/// A refused hand-off thread and a link to deleted designs are told in the planner.
fn refusals_are_answered_in_the_planner(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let raised = harness_support::raised_windows().len();
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("rough-editor-handoff");
    model.invoke_open_in_editor(0, 0);
    expect_in_planner(
        ctx,
        mark,
        "error",
        "Could not open the stone in the editor: the worker thread could not be created \
         (refused by the UI harness).",
    );
    drop(fault);
    let added = harness_support::raised_windows().split_off(raised);
    ctx.expect(
        added.is_empty(),
        "a-refusal-raises-nothing",
        format!("raised {added:?}"),
    );
    if !open_plan_without_designs(ctx, &window) {
        return;
    }
    let mark = harness_support::message_mark();
    model.invoke_show_all_in_library();
    expect_in_planner(ctx, mark, "info", "None of these designs is in the library.");
}
