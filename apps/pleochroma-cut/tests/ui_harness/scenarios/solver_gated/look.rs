//! Scenarios: a change of the look keeps a solve that runs, and after an edit the panel is built
//! on a worker, with the real workers.

use std::time::Duration;

use pleochroma_cut::{EditorModel, HistoryModel, MainWindow, SolverState, harness_support};
use pleochroma_editor::{
    cut_sheet::SheetMaterials,
    optimize_view::facet_count_from_solved,
    view_model::{
        rows::manufacturability_warnings_counted,
        solid_status::status_text_and_is_problem_from_solved,
        solved_readout::SolvedReadout,
        yield_report::yield_report_texts_from_solved,
    },
};
use slint::{ComponentHandle, Model};

use super::super::{Scenario, editor::solved_template, existing_install};
use crate::support::{Ctx, app::pump};

const WORKER: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "another_material_during_a_held_solve_keeps_the_solve",
            seed: existing_install,
            run: another_material_during_a_held_solve_keeps_the_solve,
        },
        Scenario {
            name: "an_edit_builds_no_stone_on_the_window_thread",
            seed: existing_install,
            run: an_edit_builds_no_stone_on_the_window_thread,
        },
    ]
}

/// The History tab of the inspector; its list is only filled while the tab is on screen.
const HISTORY_TAB: i32 = 4;

/// Types `angle`, holds a solve of it, picks another material and writes a note, and with
/// `jump_back` takes both back through the History list; the held solve is the one that ends
/// as solved.
///
/// Nothing is pumped from the angle edit to the reading of the strip: the frame of the edit
/// cannot land in between, so no masts of the design are at hand and the solve is still needed.
fn a_held_solve_is_kept(ctx: &mut Ctx<'_>, ui: &MainWindow, angle: &str, jump_back: bool) -> bool {
    let editor = ui.global::<EditorModel>();
    let history = ui.global::<HistoryModel>();
    editor.invoke_inline_set_angle(1, angle.into());
    history.invoke_opened();
    let start = history.get_current_position();
    let hold = harness_support::AUTO_SOLVE_WORKERS.block();
    editor.invoke_solve();
    let landed = harness_support::solve_generation();
    let applied = editor.invoke_apply_named_material("Sapphire".into(), 0.0) == 0;
    let identity = editor
        .get_tier_form_identities()
        .row_data(0)
        .unwrap_or_default();
    editor.invoke_commit_tier_note(identity, "n".into());
    if jump_back {
        // The list is read anew, so that the jump is not refused as outdated.
        history.invoke_opened();
        history.invoke_jump(start);
    }
    // Read at once: the preview worker is not held, and its frame may say "solved" soon.
    let running = editor.get_solve_running();
    let status = editor.get_status_text();
    ctx.expect(
        applied && running && status.starts_with("Solving"),
        "solve-kept-running",
        format!("applied {applied}, running {running}, strip {status:?}"),
    );
    if !ctx.wait_for("the solve's worker is held", WORKER, || hold.waiting() == 1) {
        return false;
    }
    hold.release();
    ctx.wait_for("the held solve ends as solved", WORKER, || {
        harness_support::solve_generation() > landed
            && !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
    });
    pump(300);
    ctx.expect(
        harness_support::solve_generation() == landed + 1
            && harness_support::solved_masts_match_design(),
        "solved-without-another-press",
        format!(
            "{} results landed, state {:?}",
            harness_support::solve_generation() - landed,
            editor.get_solve_state()
        ),
    );
    true
}

fn another_material_during_a_held_solve_keeps_the_solve(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(0);
    editor.set_inspector_collapsed(false);
    editor.set_inspector_tab(HISTORY_TAB);
    pump(200);
    if !a_held_solve_is_kept(ctx, &ui, "41.3", false) {
        return;
    }
    // Back to the material of before, then the same with both steps taken back.
    let history = ui.global::<HistoryModel>();
    history.invoke_opened();
    history.invoke_jump(history.get_current_position() - 2);
    pump(300);
    if !a_held_solve_is_kept(ctx, &ui, "41.4", true) {
        return;
    }
    ctx.check_health("a change of the look during a held solve");
}

/// Types `angle` into the first row and waits for the picture of the edit and `state`.
fn edit_and_wait(ctx: &mut Ctx<'_>, ui: &MainWindow, angle: &str, state: SolverState) {
    let editor = ui.global::<EditorModel>();
    let measured = harness_support::stones_measured_here();
    editor.invoke_inline_set_angle(1, angle.into());
    ctx.wait_for("the edit lands", WORKER, || {
        Some(harness_support::preview_job_generation()) == harness_support::editor_generation()
            && editor.get_solve_state() == state
            && !editor.get_solve_running()
    });
    pump(300);
    ctx.expect(
        harness_support::stones_measured_here() == measured,
        "no-stone-for-an-edit",
        format!(
            "the edit measured {} stones on the window thread",
            harness_support::stones_measured_here() - measured
        ),
    );
}

/// The panel says what one solve of the live design gives.
fn expect_the_panel_of_the_design(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>) {
    let Some(design) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "the editor has no live design");
        return;
    };
    let Ok(solved) = design.solve() else {
        ctx.expect(false, "live-solve", "the live design does not solve");
        return;
    };
    let (status, _) = status_text_and_is_problem_from_solved(&design, &solved);
    let readout = SolvedReadout::of(&design, &solved, design.meta.refractive_index);
    let (_, counts) = manufacturability_warnings_counted(&design, Some(&solved));
    let materials = SheetMaterials {
        custom: &[],
        specific_gravity: &[],
    };
    let (volume, carat, _, _) = yield_report_texts_from_solved(&design, &solved, materials);
    let facets = i32::try_from(facet_count_from_solved(&design, &solved)).unwrap_or(i32::MAX);
    ctx.expect(
        editor.get_status_text().as_str() == status
            && editor.get_proportions_table_pct().as_str() == readout.proportions.0
            && editor.get_volumetric_yield_text().as_str() == volume
            && editor.get_carat_weight_text().as_str() == carat
            && usize::try_from(editor.get_manufacturability_warning_count()).ok()
                == Some(counts.findings)
            && editor.get_facet_count() == facets,
        "panel-of-the-design",
        format!(
            "shown {:?}, table {:?}, facets {}",
            editor.get_status_text(),
            editor.get_proportions_table_pct(),
            editor.get_facet_count()
        ),
    );
}

fn check_stale_masts(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let identities = editor.get_tier_form_identities();
    let (unchanged, edited) = (identities.row_data(0), identities.row_data(1));
    let before = editor.get_tiers().row_data(0).map(|row| row.mast);
    ctx.expect(
        unchanged.is_some() && edited.is_some() && unchanged != edited
            && before.as_deref().is_some_and(|mast| !mast.is_empty() && mast != "-"),
        "stale-mast-fixture",
        format!("untouched and edited tier IDs {unchanged:?}/{edited:?}, clean mast {before:?}"),
    );
    editor.set_auto_solve_budget_ms(0);
    pump(100);
    edit_and_wait(ctx, ui, "41.4", SolverState::Stale);
    let shown = editor.get_tiers();
    ctx.expect(
        editor.get_tier_form_identities().row_data(0) == unchanged
            && editor.get_tier_form_identities().row_data(1) == edited
            && shown.row_data(1).is_some_and(|row| row.mast == "-")
            && shown.row_data(0).map(|row| row.mast) == before,
        "table-keeps-dashes",
        "the edited tier did not stay unmeasured or an untouched tier lost its last mast",
    );
}

fn click_draws_only_the_overlay(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.invoke_pick_tier(0);
    if !ctx.wait_for("the first tier is the selection anchor", WORKER, || {
        editor.get_selected_tier_index() == 0 && harness_support::solid_view_unsettled().is_none()
    }) {
        return;
    }
    let panels = harness_support::panels_built();
    let plans = harness_support::preview_jobs_landed();
    let Some(generation) = harness_support::editor_generation() else {
        ctx.expect(false, "overlay-generation", "the selection anchor has no live design");
        return;
    };
    let old_facets = harness_support::lit_facets();
    let images = harness_support::observe_solid_images();
    let mark = images.mark();
    editor.invoke_select_tier_range(2);
    let drawn = ctx.wait_for("the clicked group draws its facet overlay", WORKER, || {
        let lit = harness_support::lit_facets();
        let marked: Vec<_> = editor.get_tiers().iter()
            .filter(|row| row.multi_selected).map(|row| row.index).collect();
        marked == [0, 1, 2]
            && !lit.is_empty() && lit != old_facets
            && images.delivered_facet_overlay_since(mark, generation)
    });
    ctx.expect(
        drawn && harness_support::panels_built() == panels
            && harness_support::preview_jobs_landed() == plans
            && harness_support::editor_generation() == Some(generation),
        "no-panel-for-a-click",
        format!("the selection changed the design or worked out a panel: {}", images.describe_since(mark)),
    );
}

fn an_edit_builds_no_stone_on_the_window_thread(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();

    editor.set_auto_solve_budget_ms(300);
    pump(300);
    edit_and_wait(ctx, &ui, "41.3", SolverState::Solved);
    expect_the_panel_of_the_design(ctx, &editor);

    check_stale_masts(ctx, &ui);

    editor.set_auto_solve_budget_ms(300);
    let held_off = harness_support::hold_auto_solve_off();
    pump(100);
    edit_and_wait(ctx, &ui, "41.3", SolverState::Solved);
    expect_the_panel_of_the_design(ctx, &editor);

    click_draws_only_the_overlay(ctx, &ui);
    drop(held_off);
    ctx.check_health("an edit builds no stone on the window thread");
}
