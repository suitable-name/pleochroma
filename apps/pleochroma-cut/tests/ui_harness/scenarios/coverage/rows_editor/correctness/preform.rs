//! A waiting Preform draft under the real Undo, solve and Apply: only what was typed stays.

use super::{require, set_width};
use crate::support::app::wait_until;
use pleochroma_cut::{EditorModel, MainWindow, SolverState, gui};
use slint::{ComponentHandle, SharedString};
use std::time::Duration;

/// The offset the scenarios apply, in millimeters.
const OFFSET: &str = "0.123";

/// Runs the four scenarios on the open fixture.
pub(super) fn the_draft_keeps_only_what_was_typed(ui: &MainWindow) -> Result<(), String> {
    an_undone_offset_leaves_the_field_while_another_size_waits(ui)?;
    an_undone_depth_is_not_sent_back_by_apply(ui)?;
    an_offset_the_cutter_typed_or_emptied_stays_through_a_solve(ui)?;
    a_draft_that_no_longer_differs_ends(ui)
}

/// The offset alone, as "Apply Preform" sends it; a nonzero one lands after its solve.
fn commit_offset(editor: &EditorModel<'_>, offset: &str) {
    let empty = SharedString::default;
    editor.invoke_commit_preform(-1, empty(), empty(), empty(), offset.into());
}

/// Drops any draft, so each scenario starts from the design.
fn forget_the_draft(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_preform_y_typed(false);
    editor.set_preform_edit_pending(false);
    editor.set_preform_shape_index(editor.get_applied_preform_shape());
    editor.set_preform_half_width(editor.get_applied_preform_half_width());
    editor.set_preform_length_over_width(editor.get_applied_preform_ratio());
    editor.set_preform_depth(editor.get_applied_preform_depth());
    editor.set_preform_y_offset_mm(editor.get_applied_preform_y());
}

/// Solves and waits until the offset mirror is filled again.
fn solve_for_the_scale(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    editor.set_applied_preform_y(SharedString::default());
    editor.invoke_solve();
    require(
        wait_until(Duration::from_secs(12), || {
            editor.get_solve_state() == SolverState::Solved
                && !editor.get_applied_preform_y().is_empty()
        }),
        "the solve never published the Y-offset",
    )
}

/// Applies [`OFFSET`] as one edit and leaves the design solved.
fn apply_an_offset(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    forget_the_draft(ui);
    set_width(ui, "6")?;
    solve_for_the_scale(ui)?;
    commit_offset(&editor, OFFSET);
    require(
        wait_until(Duration::from_secs(12), || {
            editor.get_applied_preform_y().as_str() == OFFSET
        }),
        "the Y-offset did not apply",
    )?;
    solve_for_the_scale(ui)
}

/// Applies a new depth as one edit; answers the depth before it.
fn apply_a_depth(ui: &MainWindow, depth: &str) -> Result<SharedString, String> {
    let editor = ui.global::<EditorModel>();
    forget_the_draft(ui);
    let before = editor.get_applied_preform_depth();
    require(
        editor.invoke_commit_preform(
            0,
            editor.get_applied_preform_half_width(),
            editor.get_applied_preform_ratio(),
            depth.into(),
            SharedString::default(),
        ),
        "the new depth did not apply",
    )?;
    Ok(before)
}

fn an_undone_offset_leaves_the_field_while_another_size_waits(
    ui: &MainWindow,
) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    // An offset of zero first, so that the Undo has a known value to return to.
    apply_an_offset(ui)?;
    commit_offset(&editor, "0");
    solve_for_the_scale(ui)?;
    commit_offset(&editor, OFFSET);
    require(
        wait_until(Duration::from_secs(12), || {
            editor.get_applied_preform_y().as_str() == OFFSET
        }),
        "the second Y-offset did not apply",
    )?;
    editor.set_preform_half_width("1.9".into());
    editor.set_preform_edit_pending(true);
    editor.invoke_undo();
    solve_for_the_scale(ui)?;
    require(
        editor.get_applied_preform_y().as_str() == "0"
            && editor.get_preform_y_offset_mm().as_str() == "0",
        "Undo left the undone Y-offset in the field or its mirror",
    )?;
    require(
        editor.get_preform_half_width().as_str() == "1.9" && editor.get_preform_edit_pending(),
        "Undo lost the typed half-width",
    )
}

fn an_undone_depth_is_not_sent_back_by_apply(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let old_depth = apply_a_depth(ui, "1.18")?;
    editor.set_preform_half_width("1.7".into());
    editor.set_preform_edit_pending(true);
    editor.invoke_undo();
    require(
        editor.get_preform_depth() == old_depth,
        "Undo left the undone depth in its untouched field",
    )?;
    require(
        editor.invoke_commit_preform(
            0,
            editor.get_preform_half_width(),
            editor.get_preform_length_over_width(),
            editor.get_preform_depth(),
            SharedString::default(),
        ),
        "the typed half-width did not apply",
    )?;
    let (preform, _, _) =
        gui::harness_preform_state().ok_or("the applied preform was not available")?;
    let depth: f64 = old_depth
        .parse()
        .map_err(|error| format!("the depth {old_depth} is not a number: {error}"))?;
    require(
        preform.half_width.to_bits() == 1.7_f64.to_bits()
            && preform.depth.to_bits() == depth.to_bits(),
        "Apply sent the undone depth back",
    )
}

fn an_offset_the_cutter_typed_or_emptied_stays_through_a_solve(
    ui: &MainWindow,
) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    apply_an_offset(ui)?;
    for typed in ["", "0.7"] {
        editor.set_preform_y_offset_mm(typed.into());
        editor.set_preform_y_typed(true);
        editor.set_preform_edit_pending(true);
        solve_for_the_scale(ui)?;
        require(
            editor.get_preform_y_offset_mm().as_str() == typed
                && editor.get_applied_preform_y().as_str() == OFFSET,
            "a solve replaced the typed Y-offset",
        )?;
    }
    Ok(())
}

fn a_draft_that_no_longer_differs_ends(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let old_depth = apply_a_depth(ui, "1.19")?;
    editor.set_preform_depth(old_depth);
    editor.set_preform_edit_pending(true);
    editor.invoke_undo();
    require(
        !editor.get_preform_edit_pending(),
        "an Undo that brought back what was typed left the draft waiting",
    )
}
