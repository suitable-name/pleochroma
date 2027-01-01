//! Scenarios: the solver's failure and obsolescence paths,
//! and the helpers the other solver scenarios share.
//!
//! - after a solver panic a subsequent Save As and export still succeed;
//! - a policy change during the debounce launches no solve;
//! - an edit's solve and the dedicated Solve fill the same solved fields.
//!
//! Selection, cancellation and late answers while a worker is held are in `solver_gated`.

use super::{
    Scenario,
    editor::solved_template,
    existing_install,
    files::save_as,
};
use crate::support::{
    Ctx,
    app::{pump, settle},
    settle_solid_view,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::{
    EditorModel, SolverState, MainWindow, OptimizeModel, SolidPreviewModel, harness_support,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec,
    native::{DesignExtras, design_to_string},
};
use slint::{ComponentHandle, Model};
use std::{cell::RefCell, fs, rc::Rc, time::Duration};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "solver_panic_then_save_and_export_succeed",
            seed: existing_install,
            run: solver_panic_then_save_and_export_succeed,
        },
        Scenario {
            name: "policy_change_during_debounce_launches_no_solve",
            seed: existing_install,
            run: policy_change_during_debounce_launches_no_solve,
        },
        Scenario {
            name: "solved_fields_are_complete_after_an_edit_lands",
            seed: existing_install,
            run: solved_fields_are_complete_after_an_edit_lands,
        },
        Scenario {
            name: "each_design_over_the_plane_limit_is_told",
            seed: existing_install,
            run: each_design_over_the_plane_limit_is_told,
        },
        Scenario {
            name: "a_landing_push_keeps_the_proposed_angles_of_a_waiting_result",
            seed: existing_install,
            run: a_landing_push_keeps_the_proposed_angles_of_a_waiting_result,
        },
        Scenario {
            name: "ticks_stay_through_the_wired_landing",
            seed: existing_install,
            run: ticks_stay_through_the_wired_landing,
        },
    ]
}

/// A design with 401 girdle indices, more planes than the solver supports.
fn over_the_plane_limit() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 401, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 90.0,
        name: "G".to_owned(),
        indices: (0..401).map(f64::from).collect(),
        constraint: MeetConstraint::ScaleReference(1.0),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.ensure_tier_ids();
    design
}

/// Writes the design over the plane limit to `file_name` and opens it.
fn open_over_the_limit(ctx: &mut Ctx<'_>, ui: &MainWindow, file_name: &str) -> bool {
    let path = ctx.scratch_file(file_name);
    let written = design_to_string(&over_the_plane_limit(), None, &DesignExtras::default())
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
    ctx.wait_for("the large design opens", Duration::from_secs(30), || {
        harness_support::design_revision().map(|(epoch, _)| epoch) != before
            && !editor.get_solve_running()
    })
}

/// The warning about the plane limit comes once for each design, not once for each solve.
fn each_design_over_the_plane_limit_is_told(ctx: &mut Ctx<'_>) {
    // The 401 indexed facets and the preform's six bounding planes go to the solver.
    const WARNING: &str =
        "This design has 407 facet planes; the solver supports up to 400 -- reduce symmetry or split the design.";
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();

    let mark = harness_support::message_mark();
    if !open_over_the_limit(ctx, &ui, "over_first.psdd") {
        return;
    }
    if !ctx.expect_message(mark, "warning", WARNING) {
        return;
    }

    let after = harness_support::message_mark();
    let dump = harness_support::editor_design_dump();
    editor.invoke_nudge_angle(0, -0.1);
    ctx.wait_for("the edit applies", Duration::from_secs(10), || {
        harness_support::editor_design_dump() != dump
    });
    settle(1500);
    ctx.expect(
        harness_support::messages_since(mark)
            .iter()
            .filter(|message| message.kind == "warning" && message.text == WARNING)
            .count() == 1
            && harness_support::messages_since(after)
            .iter()
            .all(|message| !message.text.starts_with(WARNING)),
        "told-once",
        "an edit of the same design warned again",
    );

    let mark = harness_support::message_mark();
    if !open_over_the_limit(ctx, &ui, "over_second.psdd") {
        return;
    }
    ctx.expect_message(mark, "warning", WARNING);
    ctx.expect(
        harness_support::messages_since(mark)
            .iter()
            .filter(|message| message.kind == "warning" && message.text == WARNING)
            .count() == 1,
        "second-design-told-once",
        "the second document did not get exactly one plane-limit warning",
    );
    ctx.check_health("two designs over the plane limit");
}

/// A solve that panics on the worker is reported to its waiting caller, and the next Save As and
/// the next export (both solve through the same worker and lane) still write their files.
fn solver_panic_then_save_and_export_succeed(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let told: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let sink = Rc::clone(&told);
    let Some(fault) = harness_support::submit_panicking_solve(&ui, move |message| {
        *sink.borrow_mut() = Some(message);
    }) else {
        ctx.expect(false, "panic-submitted", "the editor had no live design to solve");
        return;
    };
    fault.for_scenario();
    let reported = Rc::clone(&told);
    ctx.wait_for(
        "the panicking solve reports to its caller",
        Duration::from_secs(15),
        move || reported.borrow().is_some(),
    );
    let message = told.borrow().clone().unwrap_or_default();
    ctx.expect(
        message.contains("stopped unexpectedly"),
        "panic-message",
        format!("the waiting caller was told {message:?}"),
    );
    ctx.check_health("solver panic");

    let saved = save_as(ctx, "after_panic.psdd");
    ctx.expect(
        saved.is_some_and(|path| path.exists()),
        "save-after-panic",
        "Save As wrote no file after a solver panic",
    );
    let exported = ctx.scratch_file("after_panic.asc");
    harness_support::queue_picker_path(exported.clone());
    ui.global::<EditorModel>().invoke_export_asc();
    ctx.wait_for(
        "the export after a solver panic writes its file",
        Duration::from_secs(15),
        move || exported.exists(),
    );
    ctx.check_health("export after a solver panic");
}

/// Switching to a policy that forbids auto-solve while an earlier edit's debounce is armed
/// disarms that timer with no further edit: no solve starts and the design stays unsolved.
fn policy_change_during_debounce_launches_no_solve(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(60_000);
    pump(100);
    editor.invoke_nudge_angle(0, 0.1);
    // The policy turns ineligible before the debounce fires. No further edit follows: the
    // budget change alone has to disarm the timer.
    editor.set_auto_solve_budget_ms(0);
    pump(50);
    // Real time well past the debounce, so an armed timer would have launched its solve.
    settle(1500);
    ctx.expect(
        !editor.get_solve_running(),
        "no-solve-after-policy-change",
        "a solve was running although auto-solve was switched off before the debounce fired",
    );
    ctx.expect(
        editor.get_solve_state() != SolverState::Solved,
        "stays-unsolved",
        format!(
            "solve state is {:?}: the old timer solved the edited design",
            editor.get_solve_state()
        ),
    );
    ctx.check_health("policy change during the debounce");
}

/// Starts a small Optimize search on the open design and waits for its end.
fn run_a_small_search(ctx: &mut Ctx<'_>, ui: &MainWindow) {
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
}

/// The proposed angle of every row of the tier table.
fn proposed_angles(editor: &EditorModel<'_>) -> Vec<String> {
    editor
        .get_tiers()
        .iter()
        .map(|row| row.proposed_angle.to_string())
        .collect()
}

/// The column of proposed angles is still there after `step`, and Apply is still on.
fn expect_proposal_kept(ctx: &mut Ctx<'_>, ui: &MainWindow, before: &[String], step: &str) {
    let _ = settle_solid_view(ui);
    let editor = ui.global::<EditorModel>();
    let now = proposed_angles(&editor);
    ctx.expect(
        now == before && editor.get_optimize_can_apply(),
        "proposal-kept",
        format!("after {step} the proposed angles are {now:?}, before {before:?}"),
    );
}

/// A preview frame, a Cut slider move and a Solve leave the proposed angles of a waiting
/// Optimize result in the tier table.
fn a_landing_push_keeps_the_proposed_angles_of_a_waiting_result(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    run_a_small_search(ctx, &ui);
    let editor = ui.global::<EditorModel>();
    let before = proposed_angles(&editor);
    if !editor.get_optimize_can_apply() || before.iter().all(String::is_empty) {
        ctx.expect(false, "optimize-proposed-a-change", "nothing to apply");
        return;
    }

    let landed = harness_support::preview_jobs_landed();
    editor.set_selected_tier_index(2);
    editor.invoke_selected_tier_changed(2);
    ctx.wait_for("the click's frame lands", Duration::from_secs(30), || {
        harness_support::preview_jobs_landed() > landed
    });
    expect_proposal_kept(ctx, &ui, &before, "a tier click");

    let solid = ui.global::<SolidPreviewModel>();
    solid.set_tier_cutoff(1);
    solid.invoke_tier_cutoff_changed();
    pump(200);
    expect_proposal_kept(ctx, &ui, &before, "a Cut slider move");

    editor.invoke_solve();
    ctx.wait_for("the Solve lands", Duration::from_secs(30), || {
        !editor.get_solve_running()
    });
    expect_proposal_kept(ctx, &ui, &before, "a Solve");
    ctx.check_health("proposed angles through the landings");
}

/// Ticks made in the same turn as an edit stay when the edit's frame lands.
fn ticks_stay_through_the_wired_landing(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let _hold = harness_support::hold_auto_solve_off();
    let landed = |ctx: &mut Ctx<'_>| {
        ctx.wait_for("the edit's frame lands", Duration::from_secs(30), || {
            Some(harness_support::preview_job_generation()) == harness_support::editor_generation()
        });
        pump(300);
    };

    editor.invoke_inline_set_angle(0, "41".into());
    editor.invoke_toggle_multi_select(0);
    editor.invoke_toggle_multi_select(1);
    landed(ctx);
    ctx.expect(
        editor.get_multi_selected_count() == 2,
        "ticks-after-toggle",
        format!("{} rows are ticked", editor.get_multi_selected_count()),
    );

    editor.invoke_clear_multi_select();
    editor.set_selected_tier_index(0);
    editor.invoke_selected_tier_changed(0);
    pump(300);
    editor.invoke_inline_set_angle(0, "42".into());
    editor.invoke_select_tier_range(1);
    landed(ctx);
    ctx.expect(
        editor.get_multi_selected_count() == 2,
        "ticks-after-range",
        format!("{} rows are ticked", editor.get_multi_selected_count()),
    );
    ctx.check_health("ticks through a landing");
}

/// Every text one solve decides, as the editor shows it.
pub(super) fn solved_fields(editor: &EditorModel<'_>) -> Vec<String> {
    vec![
        editor.get_proportions_table_pct().to_string(),
        editor.get_proportions_crown_height().to_string(),
        editor.get_proportions_pavilion_depth().to_string(),
        editor.get_proportions_total_depth().to_string(),
        editor.get_proportions_length_to_width().to_string(),
        editor.get_girdle_thickness_text().to_string(),
        editor.get_crown_to_width_text().to_string(),
        editor.get_pavilion_to_width_text().to_string(),
        editor.get_girdle_to_width_text().to_string(),
        editor.get_preform_half_width_mm_text().to_string(),
        editor.get_preform_depth_mm_text().to_string(),
        editor.get_facet_count().to_string(),
        editor.get_cutting_rows().row_count().to_string(),
    ]
}

/// Whichever solve lands after an edit (the dedicated one or the preview frame of the budget
/// fallback), proportions, girdle ratios, preform millimetres and the cutting schedule are all
/// filled, not left blank.
fn solved_fields_are_complete_after_an_edit_lands(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(60_000);
    pump(100);
    ctx.wait_for(
        "the design's first solve has landed",
        Duration::from_secs(30),
        || !editor.get_solve_running() && editor.get_solve_state() == SolverState::Solved,
    );
    let before = harness_support::editor_generation();
    editor.invoke_nudge_angle(0, 0.1);
    // The edit marks the design "stale" as it applies, so "solved" at a later generation is a
    // completion of this edit, by the preview frame or by a background solve.
    ctx.wait_for("the edit's solve lands", Duration::from_secs(30), || {
        harness_support::editor_generation() != before
            && !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
    });
    pump(300);
    let blank = |text: slint::SharedString| text.is_empty() || text.as_str() == "-";
    ctx.expect(
        !blank(editor.get_proportions_table_pct()) && !blank(editor.get_girdle_thickness_text()),
        "proportions-filled",
        "the proportion or girdle texts are blank after the solve",
    );
    ctx.expect(
        !editor.get_preform_half_width_mm_text().is_empty(),
        "preform-mm-filled",
        "the preform millimetres are blank after the solve",
    );
    ctx.expect(
        editor.get_cutting_rows().row_count() > 0,
        "schedule-filled",
        "the cutting instructions are empty after the solve",
    );
    // The same design solved by the dedicated Solve (the panel refresh from a solve) must show
    // exactly the texts the background completion pushed.
    let after_background = solved_fields(&editor);
    let before_dedicated = harness_support::solve_generation();
    editor.invoke_solve();
    ctx.wait_for("the dedicated Solve lands", Duration::from_secs(30), || {
        harness_support::solve_generation() > before_dedicated
            && !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
    });
    pump(300);
    ctx.expect(
        solved_fields(&editor) == after_background,
        "same-fields-as-dedicated-solve",
        format!(
            "background solve pushed {after_background:?}, dedicated Solve {:?}",
            solved_fields(&editor)
        ),
    );
    ctx.check_health("solved fields after an edit");
}
