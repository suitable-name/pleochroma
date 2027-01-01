//! Pushes [`EditorState`](super::state::EditorState) into the editor panels and the viewport.
//!
//! Solving runs on an explicit action, not on every edit: [`refresh_editor_panel_stale`]
//! shows an edited design without solving it.
//!
//! The submodules: [`panel`] (the solved panel and its proportion and yield texts),
//! [`panel_stale`] (the unsolved counterpart and the Deep Solve and Optimize availability),
//! [`preform_push`] (the Preform tab's fields, which keep what the cutter typed),
//! [`inspector`] (the design settings, the viewport material link and the Tier tab's facet
//! chips), [`viewport`] (the shared GPU and solid-preview viewport), [`solve_results`]
//! (per-tier Deep Solve and Optimize tables), [`optimize_apply`] (the Optimize summary,
//! the candidate builders and the weight parser) and [`tier_rows`] (the ticks and proposed
//! angles of the tier table, and the one push of its rows). This file re-exports what the
//! rest of `gui::editor` reaches through `view::*`.

mod design_label;
mod inspector;
mod kept_findings;
mod optimize_apply;
mod panel;
mod panel_stale;
mod preform_push;
mod solve_results;
mod solved_fields;
mod solved_panel;
#[cfg(test)]
mod test_designs;
mod tier_rows;
mod viewport;

use super::state;

// Re-exported so sibling `callbacks::*` modules can spell this `view::SolidLastSolved`
// (matching how they already reach every other `view::*` helper) rather than reaching
// past this module into `solid_preview::preview_state` directly.
pub(in crate::gui::editor) use crate::gui::solid_preview::preview_state::SolidLastSolved;

// The one name every place that shows the design (title, Baseline, Retarget, Compare) uses.
pub(in crate::gui::editor) use design_label::design_label;
// The export and the render jobs name the open design through this.
pub(in crate::gui) use design_label::open_design_names;
pub(in crate::gui::editor) use inspector::{
    publish_stone_fields, push_material_row, push_new_material_options, push_printed_proportions,
    push_selected_tier_chips, push_stone_fields, refresh_body_colors, refresh_design_settings,
    sync_stone_from_design, sync_viewport_material_link,
    traced_c_axis_available, traced_stone,
};
// The Stone tab's Gem Data card, also pushed for the material a library design is shown in.
pub(in crate::gui) use inspector::push_gem_card;
// The worker's findings of the last solved generation, for a finish-only edit.
pub(in crate::gui::editor) use kept_findings::remember as remember_worker_findings;
pub(in crate::gui::editor) use optimize_apply::{
    PatternRowFigures, clear_explore_paths_offer, optimize_result_rows, pattern_result_rows,
    result_row, setup_explore_paths_offer, show_explore_paths_offer, show_pattern_rows_note,
    try_build_optimize_preview_design,
};
// Test-only paths to these helpers.
#[cfg(test)]
pub(in crate::gui::editor) use optimize_apply::{optimize_status_text, parse_optimize_weights};
// Test-only paths to the text helpers (the byte-identity pins); the app pushes them through
// `push_solved_panel`.
#[cfg(test)]
pub(in crate::gui::editor) use panel::{
    girdle_and_ratio_texts_from_solved, preform_mm_texts_from_solved, proportions_texts_from_solved,
};
pub(in crate::gui::editor) use panel::{
    push_unsolved_fields, refresh_editor_panel,
};
pub use solved_fields::SolvedFields;
pub(in crate::gui::editor) use solved_panel::push_solved_panel;
pub(in crate::gui) use solved_panel::{PanelLook, SolvedPanel, ToolCheck};
pub(in crate::gui::editor) use tier_rows::{RowMarks, push_marked_rows, refresh_row_marks};
// Test-only path to the offset's push.
#[cfg(test)]
pub(in crate::gui::editor) use preform_push::push_preform_y_offset;
pub(in crate::gui::editor) use panel_stale::{
    push_deep_solve_badge, push_not_solved, push_warning_counts, refresh_after_range_change,
    refresh_editor_panel_finish_only, refresh_editor_panel_stale,
};
#[cfg(test)]
pub(in crate::gui::editor) use solve_results::facet_count_from_solved;
pub(in crate::gui::editor) use solve_results::{
    deep_solve_tier_rows, format_deep_solve_report, optimize_change_rows,
};
pub(in crate::gui::editor) use viewport::{
    ReplanSource, planned_frame_size, push_has_design, push_trace_staleness_of,
    reclaim_viewport_for_editor, refresh_all, refresh_all_now, submit_preview_replan,
    submit_preview_replan_chained, submit_preview_replan_for, submit_selection_replan,
};
// `push_late_findings` is also used by `editor::apply_late_findings`.
// `push_stale_content` stays `pub(super)` in `panel_stale`.
pub(in crate::gui::editor) use viewport::push_late_findings;
