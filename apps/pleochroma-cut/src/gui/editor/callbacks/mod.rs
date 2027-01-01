//! The editor's callbacks, one `setup_*` function per Slint callback, wired up by
//! `super::setup_editor_callbacks`. Every callback here that edits the design does
//! so through the session and its `History` (see the parent module), so each edit can be undone.
//!
//! Four groups:
//! - [`tier_actions`]: the everyday tier, preform, yield and history editing.
//! - [`solve_actions`]: the off-thread, cancellable actions Deep Solve, Optimize and Adopt.
//! - [`retarget_actions`]: the Retarget dialog, Set as Baseline and Compare to Baseline.
//! - `adoption_notice`: the toast shown after an Adopt, how far the adopted meets land from
//!   the pinned depths.

pub(in crate::gui::editor) mod adoption_notice;
mod retarget_actions;
mod solve_actions;
mod tier_actions;

pub(in crate::gui) use tier_actions::{
    BUSY_EDIT_TEXT, Settled, ask_unsaved, discard_then_drain, discard_typed_edits,
    drain_pending_edits, drain_queued_edits, settle_edits, unapplied_form, unsaved_question,
};
pub(in crate::gui::editor) use tier_actions::settle_in_place;
pub(in crate::gui::editor) use tier_actions::{ask, replace_question};
// The window and fixtures of the editor's callback tests.
#[cfg(test)]
pub(in crate::gui::editor) mod test_window;

#[cfg(test)]
pub(in crate::gui::editor) use retarget_actions::{hold_original_before_retarget, release_snapshot};
pub(in crate::gui::editor) use retarget_actions::carry_over as carry_over_retarget_search;
pub(in crate::gui::editor) use retarget_actions::{
    CompareQuestion, RetargetCompareInputs, baseline_clone, baseline_marker, fill_baseline_masts,
    hold_reference_snapshot, install_baseline,
    original_for_compare, release_window_state as release_retarget, retarget_compare_inputs,
    setup_retarget_apply_callback, setup_retarget_close_callback, setup_retarget_open_callback,
    setup_retarget_proposal_changed_callback, setup_snapshot_callbacks, snapshot_for_compare,
};
pub(in crate::gui::editor) use solve_actions::{
    clear_analysis_results, setup_adopt_meet_callback, setup_batch_tilt_for_open_design_callback,
    setup_deep_solve_callback, setup_deep_solve_cancel_callback, setup_deep_solve_pin_callback,
    setup_optimize_apply_callback, setup_optimize_callback, setup_optimize_cancel_callback,
    setup_optimize_preview_callback,
};
#[cfg(test)]
pub(in crate::gui::editor) use tier_actions::{
    FIXED_CYLINDER_PREFORM_SIDES, contain_pick_transform, letterbox_margin, logical_to_pick_pixels,
    selected_row_after,
};
pub(in crate::gui::editor) use tier_actions::{
    HistoryMove, TierEditPorts, add_facet, offset_tiers, rotate_tier, clear_selected_facet, map_to_pick_coordinates, pick_margin,
    pick_pixels_to_logical, pick_scale, publish_selected_tier,
    refresh_after_jump, refresh_after_renumbering_move, resubmit_facet_overlay, selected_facet_id,
    setup_anchor_explainer_dismiss_callback, setup_angle_live_preview_callback,
    setup_material_row_callbacks, setup_tier_annotation_callbacks,
    setup_apply_preform_callback, setup_apply_symmetry_callback, setup_commit_specific_gravity_callback,
    setup_design_sheet_callbacks,
    setup_duplicate_tier_callback, setup_explore_command_callbacks, setup_gear_apply_callback,
    setup_gear_remap_cancel_callback, setup_gear_remap_confirm_callback,
    setup_inline_set_angle_callback, setup_load_selected_callback,
    setup_material_guess_set_callback, setup_material_suggestion_accept_callback,
    setup_material_suggestion_dismiss_callback, setup_new_design_create_callback,
    setup_nudge_angle_callback, setup_printed_proportions_callback, setup_redo_callback,
    setup_remove_tier_callback, setup_save_tier_callback, setup_solid_facet_click_callback,
    setup_solid_facet_hover_callback, setup_solid_selected_tier_changed_callback,
    setup_solve_callback, setup_stone_tab_callbacks, setup_tier_filter_callback,
    setup_tier_list_callbacks, setup_toggle_multi_select_callback, setup_typed_drafts,
    setup_undo_callback,
};
// The library asks the editor whether it holds a row (`editor_holds_row`) and opens a clicked row
// (`open_selection_if_safe`); the Rough Planner hands the editor a stone (`planned_stone`, reached
// as `gui::editor::planned_stone`).
pub(in crate::gui) use tier_actions::{editor_holds_row, open_selection_if_safe, planned_stone};
// A held library row is judged again when the design moves; "Back to <name>" gives up a click
// that still waits for a Solve.
pub(in crate::gui::editor) use tier_actions::{look_at_held_row, stop_solve_retry};
// The manual Design Paths commands let go of their session and worker with the window.
pub(in crate::gui::editor) use tier_actions::release_explore_commands;
pub(in crate::gui::editor) use tier_actions::{
    tier_builder_design_moved, tier_builder_preview_changed,
};
