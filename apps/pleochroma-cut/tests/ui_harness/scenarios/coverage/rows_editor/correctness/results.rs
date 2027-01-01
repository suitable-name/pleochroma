//! Rows for the ticks of the tier table and for the results of a solve.

use super::{angle_rows, require};
use crate::support::app::{pump, wait_until};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::*;
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec,
    native::{DesignExtras, design_to_string},
};
use slint::{ComponentHandle, Model, SharedString};
use std::time::Duration;

/// "Clear" empties the group of ticked rows, and nothing brings it back.
pub(super) fn clear_empties_the_group(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    editor.invoke_toggle_multi_select(0);
    editor.invoke_toggle_multi_select(1);
    require(
        editor.get_multi_selected_count() == 2,
        "two tiers could not be ticked",
    )?;
    editor.invoke_clear_multi_select();
    pump(500);
    require(
        editor.get_multi_selected_count() == 0,
        "Clear left tiers ticked",
    )
}

/// Two ticked tiers make "Only Selected Tiers" available; after "Clear" the tab says that no
/// tier is selected.
pub(super) fn clearing_the_group_tells_the_optimize_tab(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    solve_and_wait(&editor)?;
    let [(first, _, _), (second, _, _)] = angle_rows(ui)?;
    editor.invoke_toggle_multi_select(first);
    editor.invoke_toggle_multi_select(second);
    editor.set_optimize_only_selected(true);
    optimize.invoke_settings_edited();
    require(
        wait_until(Duration::from_secs(10), || editor.get_optimize_available()),
        "two ticked tiers cannot be optimized",
    )?;
    editor.invoke_clear_multi_select();
    let available = editor.get_optimize_available();
    let hint = editor.get_optimize_hint();
    editor.set_optimize_only_selected(false);
    optimize.invoke_settings_edited();
    require(!available, "Clear left Optimize available for no tier")?;
    require(
        hint.contains("no tier is selected"),
        &format!("the hint after Clear reads {hint:?}"),
    )
}

/// The count, the marked rows and the lit facets of the ticked tiers.
fn shown_group(ui: &MainWindow) -> (i32, Vec<i32>, Vec<u32>) {
    let editor = ui.global::<EditorModel>();
    let marked = editor
        .get_tiers()
        .iter()
        .filter(|row| row.multi_selected)
        .map(|row| row.index)
        .collect();
    (
        editor.get_multi_selected_count(),
        marked,
        harness_support::lit_facets(),
    )
}

/// Ctrl+click on three rows and Shift+click from the first to the third show the same group.
pub(super) fn ctrl_and_shift_click_show_the_same_group(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    solve_and_wait(&editor)?;
    // The selection change is handled on the next turn and empties the group.
    editor.set_selected_tier_index(0);
    pump(500);
    for row in 0..3 {
        editor.invoke_toggle_multi_select(row);
    }
    let ticked = shown_group(ui);
    require(
        ticked.0 == 3 && ticked.1 == [0, 1, 2] && !ticked.2.is_empty(),
        &format!("three ticked rows show {ticked:?}"),
    )?;
    editor.invoke_clear_multi_select();
    editor.invoke_select_tier_range(2);
    let ranged = shown_group(ui);
    editor.invoke_clear_multi_select();
    require(
        ranged == ticked,
        &format!("the range shows {ranged:?}, the ticks showed {ticked:?}"),
    )
}

/// A design of one tier with four indices.
fn one_tier_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: -41.0,
        name: "P1".to_owned(),
        indices: vec![12.0, 36.0, 60.0, 84.0],
        constraint: MeetConstraint::ScaleReference(1.0),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.ensure_tier_ids();
    design
}

/// The half-width and depth in millimeters and the offset's field.
fn millimeter_texts(editor: &EditorModel<'_>) -> [SharedString; 3] {
    [
        editor.get_preform_half_width_mm_text(),
        editor.get_preform_depth_mm_text(),
        editor.get_preform_y_offset_mm(),
    ]
}

/// Presses Solve and waits until the design reads as solved.
fn solve_and_wait(editor: &EditorModel<'_>) -> Result<(), String> {
    editor.invoke_solve();
    require(
        wait_until(Duration::from_secs(30), || {
            !editor.get_solve_running() && editor.get_solve_state() == SolverState::Solved
        }),
        "the design did not solve",
    )?;
    pump(200);
    Ok(())
}

/// The wired Solve brings the millimeters back while no preview frame pushes anything.
pub(super) fn a_solve_brings_the_millimeters_back_without_a_frame(
    ui: &MainWindow,
) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let path = std::env::current_dir()
        .map_err(|error| format!("no working directory: {error}"))?
        .join("harness_one_tier.psdd");
    let original = one_tier_design();
    let text = design_to_string(&original, None, &DesignExtras::default())
        .map_err(|error| error.to_string())?;
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    require(harness_support::pending_picker_answers() == 0, "an older picker answer is still queued")?;
    let before = harness_support::design_revision();
    let opened = harness_support::opened_designs().len();
    let wanted = [path.display().to_string()];
    editor.set_auto_solve_budget_ms(0);
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    pump(200);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    require(
        wait_until(Duration::from_secs(30), || {
            editor.get_tiers().row_count() == 1 && !editor.get_solve_running()
                && harness_support::design_revision().zip(before)
                    .is_some_and(|(current, old)| current.0 != old.0)
                && harness_support::opened_designs().get(opened..) == Some(wanted.as_slice())
                && harness_support::pending_picker_answers() == 0
                && harness_support::editor_design().is_some_and(|live| {
                    live.tiers == original.tiers && live.tier_ids_eq(&original)
                })
        }),
        "the exact one-tier design did not replace the previous document through the picker",
    )?;
    require(
        editor.invoke_commit_stone_width("6".into()).is_empty(),
        "the girdle width was refused",
    )?;
    pump(200);
    solve_and_wait(&editor)?;

    let _held = harness_support::hold_preview_rows();
    editor.invoke_inline_set_angle(0, "40".into());
    require(
        wait_until(Duration::from_secs(5), || {
            millimeter_texts(&editor).iter().all(SharedString::is_empty)
        }),
        "the edit did not blank the millimeter texts",
    )?;
    solve_and_wait(&editor)?;
    require(
        millimeter_texts(&editor).iter().all(|text| !text.is_empty()),
        "the Solve did not bring the millimeter texts back",
    )
}
