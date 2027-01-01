//! Selection and application of distinct, ranked Optimize candidates.

use super::{solved_template, start_optimize};
use crate::{
    scenarios::stone_preview::wait_for_optimize,
    support::{
        Ctx,
        app::{pump, settle},
    },
};
use pleochroma_cut::{
    EditorModel, MainWindow, OptimizeModel, OptimizeRunState,
    gui::harness_optimize_candidate_identity,
    harness_support,
};
use pleochroma_cut_core::{Design, native::design_from_file, optimize::authoring_identity};
use pleochroma_editor::optimize_view::PATTERN_ROWS_NOTE;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The second certified geometry and the design the search started from.
struct SecondCandidate {
    original: Design,
    identity: String,
    design: Design,
}

fn certified_candidate(index: usize) -> Option<(String, Design)> {
    let identity = harness_optimize_candidate_identity(index)?;
    let (json, _) = identity.rsplit_once('|')?;
    let file = serde_json::from_str(json).ok()?;
    Some((identity, design_from_file(file).ok()?.design))
}

fn distinct_angles(left: &Design, right: &Design) -> bool {
    left.tiers.len() == right.tiers.len()
        && left.tiers.iter().zip(&right.tiers).any(|(a, b)| {
            a.angle_deg.to_bits() != b.angle_deg.to_bits()
        })
}

fn find_two_candidates(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<SecondCandidate> {
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    let Some(original) = harness_support::editor_design() else {
        ctx.expect(false, "optimize-starting-design", "Optimize has no current template design");
        return None;
    };
    optimize.set_candidates(2);
    optimize.set_starts_text("2".into());
    editor.set_optimize_seed_text("0".into());
    editor.set_optimize_budget_text("120".into());
    editor.set_optimize_polish_enabled(false);
    optimize.invoke_settings_edited();
    pump(300);
    if !ctx.expect(
        editor.get_optimize_available(),
        "optimize-available",
        "Optimize is not available on the template",
    ) {
        return None;
    }
    start_optimize(&editor);
    if !ctx.expect(
        editor.get_optimize_running()
            && optimize.get_run_state() == OptimizeRunState::Running
            && optimize.get_candidate_rows().row_count() == 0,
        "optimize-two-candidates-start",
        format!("the fresh search did not start: {}", editor.get_optimize_status()),
    ) || !wait_for_optimize(ctx, ui, "the two-candidate Optimize run ends", Duration::from_mins(20))
    {
        return None;
    }
    let rows = optimize.get_candidate_rows();
    if !ctx.expect(
        optimize.get_run_state() == OptimizeRunState::Found
            && optimize.get_has_results()
            && !optimize.get_results_stale()
            && rows.row_count() == 2
            && rows.row_data(0).is_some_and(|row| row.rank == "1")
            && rows.row_data(1).is_some_and(|row| row.rank == "2"),
        "optimize-gave-candidates",
        format!("expected current ranks 1 and 2, got {} rows: {}", rows.row_count(), editor.get_optimize_status()),
    ) {
        return None;
    }
    let (Some((_, first)), Some((identity, second))) =
        (certified_candidate(0), certified_candidate(1))
    else {
        ctx.expect(false, "certified-candidates", "both ranked rows must carry a loadable certified design");
        return None;
    };
    ctx.expect(
        distinct_angles(&first, &second)
            && distinct_angles(&original, &first)
            && distinct_angles(&original, &second),
        "distinct-candidate-angles",
        "the two ranked certificates must change different authored angles from the current design",
    ).then_some(SecondCandidate { original, identity, design: second })
}

/// Every actual angle change in the second certificate is shown for the selected candidate.
fn shows_second_candidate_angles(editor: &EditorModel<'_>, second: &SecondCandidate) -> bool {
    let rows = editor.get_optimize_change_rows();
    second.original.tiers.iter().zip(&second.design.tiers).enumerate()
        .filter(|(_, (from, to))| from.angle_deg.to_bits() != to.angle_deg.to_bits())
        .all(|(index, (_, to))| {
            let number = format!("#{}", index + 1);
            let rounded = (to.angle_deg.abs() * 100.0).round() / 100.0;
            let angle = format!("{rounded:.2}\u{b0}");
            rows.iter().any(|row| row.tier_number == number.as_str() && row.to_angle == angle.as_str())
        })
}

/// Several candidates are picked one after another without letting the event loop run between.
pub(super) fn rapid_candidate_picks_keep_the_last_pick(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let runs_before = harness_support::latest_pattern_run();
    let Some(second) = find_two_candidates(ctx, &ui) else {
        return;
    };
    let optimize = ui.global::<OptimizeModel>();
    let editor = ui.global::<EditorModel>();
    for index in [1, 0, 1, 0, 1] {
        optimize.invoke_select_candidate(index);
    }
    pump(200);
    settle(1000);
    ctx.expect(
        optimize.get_selected_candidate() == 1 && shows_second_candidate_angles(&editor, &second),
        "pick-is-the-last",
        format!("selected candidate {}, expected rank 2 and its angles", optimize.get_selected_candidate() + 1),
    );
    let run = harness_support::latest_pattern_run().filter(|run| Some(*run) != runs_before);
    if let Some(run) = run {
        ctx.wait_for("the pattern rows land", Duration::from_secs(600), || {
            optimize.get_result_note().starts_with(PATTERN_ROWS_NOTE)
        });
        let solves = harness_support::pattern_base_solves(run);
        ctx.expect(
            solves == 1,
            "one-base-solve-per-run",
            format!("{solves} base solves for one run with five rapid picks"),
        );
    } else {
        ctx.expect(false, "pattern-run", "the run started no pattern jobs");
    }
    settle(1000);
    ctx.expect(
        optimize.get_selected_candidate() == 1 && shows_second_candidate_angles(&editor, &second),
        "pick-stays-last",
        format!("late results left rank {} selected", optimize.get_selected_candidate() + 1),
    );
    ctx.check_health("rapid candidate picks");
}

/// Apply names and commits the exact second candidate, and one Undo restores the original.
pub(super) fn applying_the_second_candidate_says_so(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let Some(second) = find_two_candidates(ctx, &ui) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    optimize.invoke_select_candidate(1);
    pump(200);
    if !ctx.expect(
        optimize.get_selected_candidate() == 1
            && shows_second_candidate_angles(&editor, &second)
            && editor.get_optimize_can_apply(),
        "rank-two-ready",
        "the current second candidate is not selected and ready to apply",
    ) {
        return;
    }
    ctx.expect(
        !editor.get_can_undo(),
        "no-step-before-apply",
        "the new design already has an undo step",
    );
    editor.invoke_optimize_apply();
    ctx.wait_for(
        "the applied design is solved",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    pump(100);
    let status = editor.get_optimize_status();
    ctx.expect(
        status.starts_with("Applied: candidate 2 of 2, "),
        "applied-candidate-is-named",
        format!("status after Apply: {status:?}"),
    );
    ctx.expect(
        harness_support::editor_design()
            .and_then(|design| authoring_identity(&design).ok())
            .as_deref() == Some(second.identity.as_str()),
        "applied-certified-design",
        "the document does not match the second candidate's certified design",
    );
    ctx.expect(
        !editor.get_optimize_status_is_problem(),
        "applied-is-no-problem",
        "the status after Apply is still a problem",
    );
    ctx.expect(
        editor.get_can_undo(),
        "apply-is-a-step",
        "Apply left nothing to undo",
    );
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        !editor.get_can_undo() && harness_support::editor_design().is_some_and(|design| {
            design == second.original && design.tier_ids_eq(&second.original)
        }),
        "apply-is-one-step",
        "one Undo did not restore the original design and tier identities",
    );
    ctx.check_health("apply names the candidate");
}
