//! Scenarios: what a solver's answer may still do once the window has moved on, with the worker
//! held at a gate so the order is fixed, not timed.
//!
//! - rows ticked and a grouped edit made while a solve is held survive its completion;
//! - a cancelled solve ticks no more and its answer changes nothing, and a finished one
//!   ticks no more either;
//! - the Solve button and the chip cancel a running solve the same way;
//! - a replaced design or an edit retires the running solve at once, and nothing stays
//!   "running";
//! - a cancelled or replaced Deep Solve run's progress changes nothing, the newest run's does;
//! - closing the window tells every waiting save and export once, and writes nothing.

mod closing;
mod deep_solve;
mod figures;
mod look;
mod own_designs;
mod stones;

use super::{
    Scenario,
    editor::{Card, install_template_replacement, solved_template},
    existing_install,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{ActivityModel, EditorModel, MainWindow, SolverState, harness_support};
use pleochroma_editor::solve_policy::SOLVE_CANCELLED_TEXT;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![
        Scenario {
            name: "selection_and_group_edit_during_a_held_solve_survive_its_completion",
            seed: existing_install,
            run: selection_and_group_edit_during_a_held_solve_survive_its_completion,
        },
        Scenario {
            name: "a_cancelled_solve_ticks_no_more",
            seed: existing_install,
            run: a_cancelled_solve_ticks_no_more,
        },
        Scenario {
            name: "no_tick_follows_the_result",
            seed: existing_install,
            run: no_tick_follows_the_result,
        },
        Scenario {
            name: "the_button_and_the_chip_cancel_a_running_solve",
            seed: existing_install,
            run: the_button_and_the_chip_cancel_a_running_solve,
        },
        Scenario {
            name: "the_solve_of_a_replaced_design_is_retired_at_once",
            seed: existing_install,
            run: the_solve_of_a_replaced_design_is_retired_at_once,
        },
        Scenario {
            name: "an_edit_after_a_replacement_leaves_nothing_running",
            seed: existing_install,
            run: an_edit_after_a_replacement_leaves_nothing_running,
        },
        Scenario {
            name: "switching_auto_solve_off_leaves_nothing_running",
            seed: existing_install,
            run: switching_auto_solve_off_leaves_nothing_running,
        },
        Scenario {
            name: "stale_deep_solve_progress_changes_nothing",
            seed: existing_install,
            run: deep_solve::stale_deep_solve_progress_changes_nothing,
        },
        Scenario {
            name: "closing_the_window_tells_each_waiting_save_once",
            seed: existing_install,
            run: closing::closing_the_window_tells_each_waiting_save_once,
        },
        Scenario {
            name: "a_report_that_finished_before_cancel_is_not_shown",
            seed: existing_install,
            run: deep_solve::a_report_that_finished_before_cancel_is_not_shown,
        },
        Scenario {
            name: "cancel_without_a_run_leaves_the_verdict",
            seed: existing_install,
            run: deep_solve::cancel_without_a_run_leaves_the_verdict,
        },
    ];
    scenarios.extend(own_designs::scenarios());
    scenarios.extend(stones::scenarios());
    scenarios.extend(look::scenarios());
    scenarios.extend(figures::scenarios());
    scenarios
}

/// The ticked rows of the tier table.
fn ticked(editor: &EditorModel<'_>) -> Vec<usize> {
    let tiers = editor.get_tiers();
    (0..tiers.row_count())
        .filter(|&row| tiers.row_data(row).is_some_and(|item| item.multi_selected))
        .collect()
}

/// The shown angle of every row.
fn shown_angles(editor: &EditorModel<'_>) -> Vec<String> {
    let tiers = editor.get_tiers();
    (0..tiers.row_count())
        .filter_map(|row| tiers.row_data(row))
        .map(|item| item.angle_full.to_string())
        .collect()
}

/// The solve is dispatched and held before it computes. Rows ticked meanwhile stay ticked
/// when it lands (fails when the completion puts the selection of the dispatch back). A
/// second held solve is retired by a grouped nudge through the real handler; its late answer
/// changes no row, no selection and no revision. A current solve still lands.
fn selection_and_group_edit_during_a_held_solve_survive_its_completion(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(60_000);
    pump(100);

    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    editor.invoke_solve();
    if !ctx.wait_for(
        "the solve's worker is held",
        Duration::from_secs(30),
        || gate.waiting() == 1,
    ) {
        return;
    }
    ctx.expect(
        editor.get_solve_running(),
        "solve-dispatched",
        "the held solve does not show as running",
    );
    editor.invoke_toggle_multi_select(0);
    editor.invoke_toggle_multi_select(2);
    let landed = harness_support::solve_generation();
    drop(gate);
    ctx.wait_for("the held solve lands", Duration::from_secs(30), || {
        harness_support::solve_generation() > landed && !editor.get_solve_running()
    });
    ctx.expect(
        ticked(&editor) == [0, 2],
        "selection-kept",
        format!("ticked rows after the held solve: {:?}", ticked(&editor)),
    );

    if !overtaken_solve_changes_nothing(ctx, &ui, &editor) {
        return;
    }
    ctx.check_health("selection and group edit during a held solve");
}

/// A second held solve is overtaken by a grouped nudge: its late answer changes no row, no
/// selection and no revision, and a current solve still lands. `false` ends the scenario.
fn overtaken_solve_changes_nothing(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    editor: &EditorModel<'_>,
) -> bool {
    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    editor.invoke_solve();
    if !ctx.wait_for("the second worker is held", Duration::from_secs(30), || {
        gate.waiting() == 1
    }) {
        return false;
    }
    // Only the preview frame completes the edit, so no second solve queues behind the held one.
    let hold = harness_support::hold_auto_solve_off();
    let Some(before) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "the editor has no live design");
        return false;
    };
    let dump_before = harness_support::editor_design_dump();
    editor.invoke_nudge_angle(0, 0.5);
    ctx.wait_for("the grouped edit applies", Duration::from_secs(10), || {
        harness_support::editor_design_dump() != dump_before
    });
    ctx.expect(
        !editor.get_solve_running() && solve_chips(ui).is_empty(),
        "edit-retires-the-solve",
        "the solve an edit left behind still shows as running",
    );
    ctx.wait_for(
        "the edit's preview frame lands",
        Duration::from_secs(30),
        || Some(harness_support::preview_job_generation()) == harness_support::editor_generation(),
    );
    let Some(after) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "the editor has no live design");
        return false;
    };
    let moved =
        |row: usize| (after.tiers[row].angle_deg - before.tiers[row].angle_deg).abs() > 1e-6;
    ctx.expect(
        moved(0) && moved(2) && !moved(1),
        "grouped-edit",
        "the nudge of a ticked row did not move exactly the ticked rows",
    );
    let angles = shown_angles(editor);
    let dump = harness_support::editor_design_dump();
    let revision = harness_support::design_revision();
    let landed = harness_support::solve_generation();
    drop(gate);
    ctx.wait_for("the old solve completes", Duration::from_secs(30), || {
        !editor.get_solve_running()
    });
    pump(100);
    ctx.expect(
        shown_angles(editor) == angles,
        "rows-untouched",
        format!(
            "the old answer changed the rows: {angles:?} -> {:?}",
            shown_angles(editor)
        ),
    );
    ctx.expect(
        ticked(editor) == [0, 2] && editor.get_multi_selected_count() == 2,
        "selection-untouched",
        format!("ticked rows after the old answer: {:?}", ticked(editor)),
    );
    ctx.expect(
        harness_support::editor_design_dump() == dump
            && harness_support::design_revision() == revision,
        "revision-untouched",
        "the old answer changed the design or its revision",
    );
    ctx.expect(
        harness_support::solve_generation() == landed,
        "old-answer-dropped",
        "the answer for the earlier design was applied",
    );

    drop(hold);
    editor.invoke_solve();
    ctx.wait_for("a current solve lands", Duration::from_secs(30), || {
        harness_support::solve_generation() > landed
            && !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
    });
    ctx.expect(
        ticked(editor) == [0, 2],
        "selection-after-current-solve",
        format!("ticked rows after the current solve: {:?}", ticked(editor)),
    );
    true
}

/// Starts a solve that the gate holds; `false` ends the scenario.
fn held_solve(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>, waiting: &dyn Fn() -> usize) -> bool {
    editor.invoke_solve();
    ctx.wait_for(
        "the solve's worker is held",
        Duration::from_secs(30),
        || waiting() == 1,
    )
}

/// The banner of a held solve ticks (the control), for the scenarios that end it.
fn expect_ticks(ctx: &mut Ctx<'_>) {
    harness_support::SOLVING_TICKS.clear();
    pump(600);
    let ticks = harness_support::SOLVING_TICKS.seen();
    ctx.expect(
        !ticks.is_empty() && ticks.iter().all(|current| *current),
        "current-ticks",
        format!("the ticks of the running solve: {ticks:?}"),
    );
}

/// No tick arrives any more.
fn expect_no_tick(ctx: &mut Ctx<'_>) {
    harness_support::SOLVING_TICKS.clear();
    pump(1000);
    let ticks = harness_support::SOLVING_TICKS.seen();
    ctx.expect(
        ticks.is_empty(),
        "no-tick",
        format!("ticks after the solve ended: {ticks:?}"),
    );
}

/// A held solve is cancelled: its banner ticks no more, the status stays, its late answer is
/// dropped and the next Solve lands once.
fn a_cancelled_solve_ticks_no_more(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    if !held_solve(ctx, &editor, &|| gate.waiting()) {
        return;
    }
    expect_ticks(ctx);
    editor.invoke_solve_cancel();
    let status = editor.get_status_text();
    expect_no_tick(ctx);
    ctx.expect(
        editor.get_status_text() == status && !editor.get_solve_running(),
        "cancelled-stays",
        format!(
            "the status after the cancel: {:?}",
            editor.get_status_text()
        ),
    );
    let landed = harness_support::solve_generation();
    drop(gate);
    editor.invoke_solve();
    ctx.wait_for("the next Solve lands", Duration::from_secs(30), || {
        harness_support::solve_generation() > landed
            && !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
    });
    ctx.expect(
        harness_support::solve_generation() == landed + 1,
        "only-the-new-answer",
        "the cancelled solve's answer was applied as well",
    );
    ctx.check_health("cancelled solve");
}

/// A finished solve ticks no more: the text of its result stays.
fn no_tick_follows_the_result(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    if !held_solve(ctx, &editor, &|| gate.waiting()) {
        return;
    }
    expect_ticks(ctx);
    let landed = harness_support::solve_generation();
    drop(gate);
    ctx.wait_for("the solve lands", Duration::from_secs(30), || {
        harness_support::solve_generation() > landed
    });
    let status = editor.get_status_text();
    expect_no_tick(ctx);
    ctx.expect(
        editor.get_status_text() == status && !status.starts_with("Solving"),
        "result-stays",
        format!(
            "the status after the result: {:?}",
            editor.get_status_text()
        ),
    );
    ctx.check_health("no tick after the result");
}

/// The ids of the Solve chips on the status strip.
fn solve_chips(ui: &MainWindow) -> Vec<i32> {
    let rows = ui.global::<ActivityModel>().get_activities();
    (0..rows.row_count())
        .filter_map(|row| rows.row_data(row))
        .filter(|activity| activity.kind == "solve")
        .map(|activity| activity.id)
        .collect()
}

/// Nothing runs, and the strip reads as after a Cancel.
fn expect_cancelled(ctx: &mut Ctx<'_>, ui: &MainWindow, how: &str) {
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Stale
            && editor.get_status_is_problem()
            && editor.get_status_text().as_str() == SOLVE_CANCELLED_TEXT
            && solve_chips(ui).is_empty(),
        "cancelled",
        format!(
            "after {how}: {:?}, status {:?}",
            editor.get_solve_state(),
            editor.get_status_text()
        ),
    );
}

/// The Solve button and the chip end a running solve the same way.
fn the_button_and_the_chip_cancel_a_running_solve(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    for by_chip in [false, true] {
        let gate = harness_support::AUTO_SOLVE_WORKERS.block();
        if !held_solve(ctx, &editor, &|| gate.waiting()) {
            return;
        }
        if by_chip {
            let Some(&id) = solve_chips(&ui).first() else {
                ctx.expect(false, "solve-chip", "the running solve has no chip");
                return;
            };
            ui.global::<ActivityModel>().invoke_cancel(id);
            expect_cancelled(ctx, &ui, "the chip");
        } else {
            editor.invoke_solve_cancel();
            expect_cancelled(ctx, &ui, "the button");
        }
        drop(gate);
    }
    ctx.check_health("cancel by button and chip");
}

fn replace_while_held(ctx: &mut Ctx<'_>) -> bool {
    match install_template_replacement(ctx.app, Card::First) {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "replaced", why),
    }
}

/// A design that replaces one mid-solve has the only Solve chip, the old chip's Cancel does
/// nothing to it, and its own solve lands.
fn the_solve_of_a_replaced_design_is_retired_at_once(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    if !held_solve(ctx, &editor, &|| gate.waiting()) {
        return;
    }
    let Some(&old) = solve_chips(&ui).first() else {
        ctx.expect(false, "solve-chip", "the running solve has no chip");
        return;
    };
    let landed = harness_support::solve_generation();
    if !replace_while_held(ctx) {
        return;
    }
    if !ctx.wait_for(
        "only the replacement's Solve chip is shown",
        Duration::from_secs(10),
        || {
            let chips = solve_chips(&ui);
            chips.len() == 1 && chips[0] != old && editor.get_solve_running()
        },
    ) {
        return;
    }
    let chips = solve_chips(&ui);
    let state = editor.get_solve_state();
    let status = editor.get_status_text();
    ui.global::<ActivityModel>().invoke_cancel(old);
    ctx.expect(
        editor.get_solve_state() == state
            && editor.get_status_text() == status
            && solve_chips(&ui) == chips,
        "old-cancel",
        format!(
            "the old Cancel changed the status to {:?}",
            editor.get_status_text()
        ),
    );
    drop(gate);
    ctx.wait_for(
        "the new design's solve lands",
        Duration::from_secs(60),
        || {
            harness_support::solve_generation() > landed
                && !editor.get_solve_running()
                && editor.get_solve_state() == SolverState::Solved
        },
    );
    ctx.expect(
        harness_support::solve_generation() == landed + 1,
        "only-the-new-answer",
        "the replaced design's answer was applied as well",
    );
    ctx.check_health("replaced design");
}

/// Nothing runs, and the design reads as not solved.
fn expect_nothing_running(ctx: &mut Ctx<'_>, ui: &MainWindow, when: &str) {
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        !editor.get_solve_running()
            && editor.get_busy_action().is_empty()
            && solve_chips(ui).is_empty()
            && editor.get_solve_state() == SolverState::Stale,
        "nothing-running",
        format!(
            "{when}: running {}, busy {:?}, state {:?}",
            editor.get_solve_running(),
            editor.get_busy_action(),
            editor.get_solve_state()
        ),
    );
}

/// With Auto-Solve off, an edit of a design that replaced one mid-solve leaves nothing
/// "running".
fn an_edit_after_a_replacement_leaves_nothing_running(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(0);
    pump(100);
    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    if !held_solve(ctx, &editor, &|| gate.waiting()) || !replace_while_held(ctx) {
        return;
    }
    let dump = harness_support::editor_design_dump();
    editor.invoke_nudge_angle(0, 0.5);
    ctx.wait_for("the edit applies", Duration::from_secs(10), || {
        harness_support::editor_design_dump() != dump
    });
    expect_nothing_running(ctx, &ui, "while held");
    drop(gate);
    pump(300);
    expect_nothing_running(ctx, &ui, "after the worker went on");
    editor.invoke_solve();
    ctx.wait_for("a current solve lands", Duration::from_secs(60), || {
        !editor.get_solve_running() && editor.get_solve_state() == SolverState::Solved
    });
    ctx.check_health("edit after a replacement");
}

/// Switching Auto-Solve off while a replaced design is being solved leaves the new design's
/// own solve running, and it lands.
fn switching_auto_solve_off_leaves_nothing_running(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(60_000);
    pump(100);
    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    if !held_solve(ctx, &editor, &|| gate.waiting()) || !replace_while_held(ctx) {
        return;
    }
    editor.set_auto_solve_budget_ms(0);
    editor.invoke_auto_solve_budget_ms_changed(0);
    let landed = harness_support::solve_generation();
    drop(gate);
    ctx.wait_for(
        "the new design's solve lands",
        Duration::from_secs(60),
        || {
            harness_support::solve_generation() > landed
                && !editor.get_solve_running()
                && editor.get_solve_state() == SolverState::Solved
        },
    );
    ctx.check_health("Auto-Solve switched off");
}
