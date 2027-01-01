//! Scenarios over designs written to a file: the worker and Cancel of a small design, the card
//! about anchors, and the design a finished solve shares with the caches.

use super::{Scenario, existing_install, solved_template};
use crate::support::{Ctx, app::pump};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::{EditorModel, MainWindow, SolverState, harness_support};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec,
    native::{DesignExtras, design_to_string},
};
use pleochroma_editor::solve_policy::SOLVE_CANCELLED_TEXT;
use slint::ComponentHandle;
use std::{fs, time::Duration};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_small_design_stays_responsive_while_it_solves",
            seed: existing_install,
            run: a_small_design_stays_responsive_while_it_solves,
        },
        Scenario {
            name: "a_solve_checks_the_stone_on_the_worker_alone",
            seed: existing_install,
            run: a_solve_checks_the_stone_on_the_worker_alone,
        },
        Scenario {
            name: "the_completed_solve_and_the_preview_share_the_design",
            seed: existing_install,
            run: the_completed_solve_and_the_preview_share_the_design,
        },
    ]
}

/// A blank with one tier "P1" of four indices, held as `constraint` says.
fn one_tier(constraint: MeetConstraint) -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: -42.0,
        name: "P1".to_owned(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.ensure_tier_ids();
    design
}

/// Writes `design` to `file_name`, opens it and waits until its solve reads `state`.
fn open_written(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    file_name: &str,
    design: &Design,
    state: SolverState,
) -> bool {
    let path = ctx.scratch_file(file_name);
    let written = design_to_string(design, None, &DesignExtras::default())
        .map_err(|error| error.to_string())
        .and_then(|text| fs::write(&path, text).map_err(|error| error.to_string()));
    if !ctx.expect(
        written.is_ok(),
        "fixture-file",
        format!("the design file was not written: {written:?}"),
    ) {
        return false;
    }
    let editor = ui.global::<EditorModel>();
    let before = harness_support::design_revision().map(|(epoch, _)| epoch);
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    pump(200);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    ctx.wait_for("the written design opens", Duration::from_secs(30), || {
        harness_support::design_revision().map(|(epoch, _)| epoch) != before
            && !editor.get_solve_running()
            && editor.get_solve_state() == state
    })
}

/// Waits until the solve that follows the `landed` results reads `state`.
fn wait_for_solve(
    ctx: &mut Ctx<'_>,
    editor: &EditorModel<'_>,
    landed: usize,
    state: SolverState,
) -> bool {
    ctx.wait_for("the solve lands", Duration::from_secs(30), || {
        harness_support::solve_generation() > landed
            && !editor.get_solve_running()
            && editor.get_solve_state() == state
    })
}

/// Solving a small design runs no manufacturability pass and measures no stone on the window
/// thread, its frame included.
fn a_solve_checks_the_stone_on_the_worker_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let small = one_tier(MeetConstraint::ScaleReference(0.3));
    if !open_written(ctx, &ui, "checked.psdd", &small, SolverState::Solved) {
        return;
    }
    pump(500);
    let checks = harness_support::checks_run_here();
    let measured = harness_support::stones_measured_here();
    let landed = harness_support::solve_generation();
    editor.invoke_solve();
    if !wait_for_solve(ctx, &editor, landed, SolverState::Solved)
        || !ctx.wait_for("the solve's frame lands", Duration::from_secs(30), || {
            Some(harness_support::preview_job_generation()) == harness_support::editor_generation()
        })
    {
        return;
    }
    pump(300);
    ctx.expect(
        harness_support::checks_run_here() == checks
            && harness_support::stones_measured_here() == measured,
        "checked-on-the-worker",
        format!(
            "the window thread ran {} passes and measured {} stones",
            harness_support::checks_run_here() - checks,
            harness_support::stones_measured_here() - measured
        ),
    );
    ctx.check_health("a solve checks the stone on the worker");
}

/// A small design is solved by the worker like any other: it shows as running, Cancel stops it,
/// and the card about anchors follows only the solves that were asked for.
fn a_small_design_stays_responsive_while_it_solves(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let small = one_tier(MeetConstraint::ScaleReference(0.3));
    if !open_written(ctx, &ui, "small.psdd", &small, SolverState::Solved) {
        return;
    }

    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    editor.invoke_solve();
    if !ctx.wait_for("the small solve's worker is held", Duration::from_secs(30), || {
        gate.waiting() == 1
    }) {
        return;
    }
    ctx.expect(
        editor.get_solve_running(),
        "solve-dispatched",
        "the held solve does not show as running",
    );
    editor.invoke_solve_cancel();
    ctx.expect(
        !editor.get_solve_running() && editor.get_status_text().as_str() == SOLVE_CANCELLED_TEXT,
        "cancelled",
        format!("the status after the cancel: {:?}", editor.get_status_text()),
    );
    drop(gate);
    let landed = harness_support::solve_generation();
    editor.invoke_solve();
    if !wait_for_solve(ctx, &editor, landed, SolverState::Solved) {
        return;
    }

    anchor_card_follows_asked_solves(ctx, &ui);
    ctx.check_health("small design");
}

/// Opening a design without an anchor and pressing Solve explain it; an edit's own solve does
/// not.
fn anchor_card_follows_asked_solves(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(300);
    harness_support::forget_anchor_card();
    let bare = one_tier(MeetConstraint::MeetExisting);
    if !open_written(ctx, ui, "bare.psdd", &bare, SolverState::Failed) {
        return;
    }
    ctx.expect(
        editor.get_anchor_explainer_open(),
        "card-after-open",
        "opening a design without an anchor did not explain it",
    );
    editor.set_anchor_explainer_open(false);
    harness_support::forget_anchor_card();

    let landed = harness_support::solve_generation();
    editor.invoke_nudge_angle(0, 0.1);
    if !wait_for_solve(ctx, &editor, landed, SolverState::Failed) {
        return;
    }
    ctx.expect(
        !editor.get_anchor_explainer_open(),
        "no-card-after-an-edit",
        "the solve of an edit opened the card",
    );

    let landed = harness_support::solve_generation();
    editor.invoke_solve();
    if !wait_for_solve(ctx, &editor, landed, SolverState::Failed) {
        return;
    }
    ctx.expect(
        editor.get_anchor_explainer_open(),
        "card-after-solve",
        "Solve on a design without an anchor did not explain it",
    );
    editor.set_anchor_explainer_open(false);
}

/// The finished solve files the very design the editor handed to the preview.
fn the_completed_solve_and_the_preview_share_the_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let landed = harness_support::solve_generation();
    editor.invoke_solve();
    if !wait_for_solve(ctx, &editor, landed, SolverState::Solved) {
        return;
    }
    ctx.expect(
        harness_support::solved_design_is_shared(),
        "one-design",
        "the last-solved cache holds its own copy of the design",
    );
    ctx.check_health("shared design");
}
