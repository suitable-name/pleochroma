//! The tier/undo/redo/preform/yield edit callbacks ([`tier_actions`]), and the Deep
//! Solve/Optimize/Adopt start/cancel/apply callbacks ([`solve_actions`]) -- one
//! `setup_*` function per Slint callback, wired up by `super::setup_editor_callbacks`.
//! See this group's own `mod.rs` doc comment for the "`History` is the only thing that
//! mutates `Design`" rule every callback here that edits the design upholds via
//! `EditorState::apply`.
//!
//! [`tier_actions`] holds the everyday tier and history editing. [`solve_actions`] holds
//! the off-thread, cancellable actions: Deep Solve, Optimize and Adopt. `adoption_notice` is
//! the toast both groups show after an Adopt: how far the adopted meets land from the pinned
//! depths.

mod adoption_notice;
mod retarget_actions;
mod solve_actions;
mod tier_actions;

pub(in crate::gui::editor) use retarget_actions::{
    RetargetCompareInputs, RetargetKeepGuard, baseline_clone, baseline_marker,
    current_retarget_guard, discard_retarget_preview, fill_baseline_masts, hold_reference_snapshot,
    install_baseline, original_for_compare, release_snapshot, retarget_compare_inputs,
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
    FIXED_CYLINDER_PREFORM_SIDES, letterbox_margin, logical_to_pick_pixels,
};
pub(in crate::gui::editor) use tier_actions::{
    HistoryMove, clear_selected_facet, map_to_pick_coordinates, pick_margin,
    pick_pixels_to_logical, publish_selected_tier, refresh_after_history_move, refresh_after_jump,
    refresh_after_renumbering_move, resubmit_facet_overlay, selected_facet_id,
    setup_anchor_explainer_dismiss_callback, setup_angle_live_preview_callback,
    setup_apply_cheater_offset_callback, setup_apply_design_material_callback,
    setup_apply_design_meta_callback, setup_apply_preform_callback,
    setup_apply_preform_y_offset_callback, setup_apply_symmetry_callback,
    setup_apply_tier_note_callback, setup_apply_yield_inputs_callback,
    setup_duplicate_tier_callback, setup_explore_command_callbacks, setup_gear_apply_callback,
    setup_gear_remap_cancel_callback, setup_gear_remap_confirm_callback,
    setup_inline_set_angle_callback, setup_load_selected_callback,
    setup_material_guess_set_callback, setup_material_suggestion_accept_callback,
    setup_material_suggestion_dismiss_callback, setup_new_design_create_callback,
    setup_nudge_angle_callback, setup_printed_proportions_callback, setup_redo_callback,
    setup_remove_tier_callback, setup_save_tier_callback, setup_solid_facet_click_callback,
    setup_solid_facet_hover_callback, setup_solid_selected_tier_changed_callback,
    setup_solve_callback, setup_stone_tab_callbacks, setup_tier_filter_callback,
    setup_toggle_detach_callback, setup_toggle_multi_select_callback, setup_undo_callback,
};
// The library asks the editor whether it holds a row (`editor_holds_row`) and opens a clicked row
// (`open_selection_if_safe`); the Rough Planner hands the editor a stone (`planned_stone`, reached
// as `gui::editor::planned_stone`).
pub(in crate::gui) use tier_actions::{editor_holds_row, open_selection_if_safe, planned_stone};
