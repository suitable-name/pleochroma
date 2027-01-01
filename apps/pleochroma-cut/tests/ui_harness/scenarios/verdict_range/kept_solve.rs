//! Scenarios: a change of the "RI range" row moves no facet, so it keeps a solve that waits or
//! runs, the Baseline strip and the tier form.

use super::{SOURCE_ESTIMATE, Scenario, WORKER, existing_install, open_template};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    BaselineModel, EditorModel, MainWindow, RiFieldModel, SolverState, harness_support,
};
use slint::{ComponentHandle, Model};

/// `RiFieldModel.source_index` of Off.
const SOURCE_OFF: i32 = 0;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_range_choice_leaves_a_running_solve_alone",
            seed: existing_install,
            run: running_solve_is_kept,
        },
        Scenario {
            name: "a_range_choice_before_the_debounce_keeps_the_solve",
            seed: existing_install,
            run: waiting_solve_is_kept,
        },
        Scenario {
            name: "the_tier_form_saves_after_a_range_choice",
            seed: existing_install,
            run: tier_form_saves,
        },
    ]
}

/// Holds a solve, picks the estimate and takes the pick back, then lets the solve land. `false`
/// ends the scenario.
fn choose_during_a_held_solve(ctx: &mut Ctx<'_>, ui: &MainWindow, budget_ms: i32) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(budget_ms);
    pump(100);
    let hold = harness_support::AUTO_SOLVE_WORKERS.block();
    let solves = harness_support::solve_generation();
    editor.invoke_solve();
    if !ctx.wait_for("the solve's worker is held", WORKER, || hold.waiting() == 1) {
        return false;
    }
    let running = || editor.get_solve_running() && editor.get_status_text().starts_with("Solving");
    ui.global::<RiFieldModel>()
        .invoke_source_chosen(SOURCE_ESTIMATE);
    pump(100);
    let after_pick = running();
    editor.invoke_undo();
    pump(100);
    ctx.expect(
        after_pick && running(),
        "solve-kept-running",
        format!(
            "after a pick and its Undo the strip reads {:?}",
            editor.get_status_text()
        ),
    );
    hold.release();
    ctx.wait_for("the held solve lands", WORKER, || {
        editor.get_solve_state() == SolverState::Solved && !editor.get_solve_running()
    });
    ctx.expect(
        harness_support::solve_generation() == solves + 1,
        "solve-landed",
        "the solve held across the choice was not applied",
    );
    let identity = editor
        .get_tier_form_identities()
        .row_data(0)
        .unwrap_or_default();
    editor.invoke_commit_tier_note(identity, "kept".into());
    pump(100);
    ctx.expect(
        editor.get_solve_state() == SolverState::Solved,
        "note-keeps-solve",
        format!(
            "after a tier note the state is {:?}",
            editor.get_solve_state()
        ),
    );
    true
}

/// With a real worker, a pick and an Undo during the solve keep it, and the Baseline strip comes
/// back after a later choice.
fn running_solve_is_kept(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_template(ctx) else {
        return;
    };
    let baseline = ui.global::<BaselineModel>();
    baseline.invoke_set_baseline();
    pump(100);
    for budget_ms in [0, 60_000] {
        if !choose_during_a_held_solve(ctx, &ui, budget_ms) {
            return;
        }
    }
    ui.global::<RiFieldModel>()
        .invoke_source_chosen(SOURCE_ESTIMATE);
    // Past the strip's grace for a stale set of figures.
    pump(1_500);
    ctx.wait_for("the Baseline strip is current again", WORKER, || {
        !baseline.get_stale()
    });
}

/// With Auto-Solve on, a pick made before the debounce has passed leaves the solve to start.
fn waiting_solve_is_kept(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let field = ui.global::<RiFieldModel>();
    editor.set_auto_solve_budget_ms(60_000);
    field.invoke_source_chosen(SOURCE_ESTIMATE);
    pump(100);
    editor.invoke_nudge_angle(0, 0.5);
    field.invoke_source_chosen(SOURCE_OFF);
    ctx.wait_for("the waiting solve runs", WORKER, || {
        editor.get_solve_state() == SolverState::Solved && !editor.get_solve_running()
    });
    ctx.expect(
        harness_support::solved_masts_generation() == harness_support::editor_generation(),
        "masts-of-this-design",
        "the solved masts are not those of the design on screen",
    );
}

/// The tier form's revision follows a choice: a commit made after it is taken.
fn tier_form_saves(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(0);
    pump(300);
    ui.global::<RiFieldModel>()
        .invoke_source_chosen(SOURCE_ESTIMATE);
    pump(100);
    let (Some(item), Some(identity)) = (
        editor.get_tiers().row_data(0),
        editor.get_tier_form_identities().row_data(0),
    ) else {
        ctx.expect(false, "first-tier", "the template has no first tier");
        return;
    };
    // What the form does when it commits.
    editor.set_tier_form_commit_identity(identity);
    editor.set_tier_form_commit_revision(editor.get_tier_form_revision());
    editor.invoke_save_tier(
        0,
        item.angle_full,
        item.constraint_kind,
        item.constraint_text,
        "Renamed".into(),
        item.indices_full,
    );
    pump(100);
    let name = editor.get_tiers().row_data(0).map(|row| row.name);
    ctx.expect(
        name.as_deref() == Some("Renamed")
            && !editor.get_tier_form_error().contains("The design changed")
            && !ui.get_toast_message().contains("The design changed"),
        "form-saves",
        format!(
            "the tier is named {name:?}, the form says {:?}",
            editor.get_tier_form_error()
        ),
    );
}
