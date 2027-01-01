//! Scenarios: a background solve hands the window finished texts, so no stone is built on the
//! window thread and the panel shows what one solve of the design gives.

use std::time::Duration;

use pleochroma_cut::{EditorModel, MainWindow, harness_support};
use pleochroma_editor::{
    optimize_view::facet_count_from_solved,
    view_model::{solved_readout::SolvedReadout, yield_report::cutting_instructions_rows},
};
use slint::{ComponentHandle, Model};

use super::super::{
    Scenario,
    editor::{Card, expect_template_replacement, solved_template},
    existing_install,
};
use crate::support::{Ctx, app::pump};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_background_solve_leaves_no_stone_to_build_on_the_window_thread",
            seed: existing_install,
            run: a_background_solve_leaves_no_stone_to_build_on_the_window_thread,
        },
        Scenario {
            name: "the_panel_shows_the_same_numbers_after_a_background_solve",
            seed: existing_install,
            run: the_panel_shows_the_same_numbers_after_a_background_solve,
        },
    ]
}

/// Waits until the solve after the `landed` results and the preview job of the live design
/// have landed.
fn wait_for_landing(ctx: &mut Ctx<'_>, ui: &MainWindow, landed: usize) -> bool {
    let editor = ui.global::<EditorModel>();
    let solved = ctx.wait_for("the solve lands", Duration::from_secs(30), || {
        harness_support::solve_generation() > landed && !editor.get_solve_running()
    });
    let framed = ctx.wait_for("the preview job lands", Duration::from_secs(30), || {
        Some(harness_support::preview_job_generation()) == harness_support::editor_generation()
    });
    pump(300);
    solved && framed
}

/// Solving the open template and creating another one build no stone on the window thread.
fn a_background_solve_leaves_no_stone_to_build_on_the_window_thread(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(60_000);
    pump(500);
    let measured = harness_support::stones_measured_here();
    let landed = harness_support::solve_generation();
    editor.invoke_solve();
    if !wait_for_landing(ctx, &ui, landed) {
        return;
    }
    ctx.expect(
        harness_support::stones_measured_here() == measured,
        "no-stone-for-a-solve",
        format!(
            "the solve measured {} stones on the window thread",
            harness_support::stones_measured_here() - measured
        ),
    );

    let measured = harness_support::stones_measured_here();
    let landed = harness_support::solve_generation();
    if !expect_template_replacement(ctx, Card::Last, "second-template")
        || !wait_for_landing(ctx, &ui, landed)
    {
        return;
    }
    ctx.expect(
        harness_support::stones_measured_here() == measured,
        "no-stone-for-a-new-design",
        format!(
            "the new design measured {} stones on the window thread",
            harness_support::stones_measured_here() - measured
        ),
    );
    ctx.check_health("background solves measure nothing on the window");
}

/// The texts, the facet count and the cutting rows are those of the live design's solve.
fn the_panel_shows_the_same_numbers_after_a_background_solve(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(60_000);
    let landed = harness_support::solve_generation();
    editor.invoke_solve();
    if !wait_for_landing(ctx, &ui, landed) {
        return;
    }
    let Some(design) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "the editor has no live design");
        return;
    };
    let Ok(solved) = design.solve() else {
        ctx.expect(false, "live-solve", "the live design does not solve");
        return;
    };
    let readout = SolvedReadout::of(&design, &solved, design.meta.refractive_index);
    let shown = (
        editor.get_proportions_table_pct().to_string(),
        editor.get_proportions_crown_height().to_string(),
        editor.get_proportions_pavilion_depth().to_string(),
        editor.get_proportions_total_depth().to_string(),
        editor.get_proportions_length_to_width().to_string(),
    );
    ctx.expect(
        shown == readout.proportions,
        "proportion-texts",
        format!("shown {shown:?}, expected {:?}", readout.proportions),
    );
    let facets = i32::try_from(facet_count_from_solved(&design, &solved)).unwrap_or(i32::MAX);
    ctx.expect(
        editor.get_facet_count() == facets,
        "facet-count",
        format!("shown {}, expected {facets}", editor.get_facet_count()),
    );
    let rows = cutting_instructions_rows(&design, &solved).len();
    ctx.expect(
        editor.get_cutting_rows().row_count() == rows,
        "cutting-rows",
        format!(
            "shown {}, expected {rows}",
            editor.get_cutting_rows().row_count()
        ),
    );
    ctx.check_health("same numbers after a background solve");
}
