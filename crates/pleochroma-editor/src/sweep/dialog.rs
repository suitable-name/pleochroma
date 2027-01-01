//! The Angle Sweep dialog's rules, shared by the desktop and the browser: what the dialog
//! shows and decides, without a GUI toolkit.
//!
//! - [`form`]: which tiers the combo offers, the range a tier starts with, and what the three
//!   number fields add up to.
//! - [`state`]: what the dialog remembers between callbacks (rows, selection, lines).
//! - [`text`]: the table rows, chart lines and sentences, and the dialog's constants.
//!
//! The sweep itself is [`crate::sweep`]; a front end keeps its worker thread, its window state
//! and the mapping of these plain views onto its own row types.

pub mod form;
pub mod state;
pub mod text;

#[cfg(test)]
mod tests;

pub use form::{
    Checked, Fields, Opening, TierChoice, check, choice_label, combo_index_of, default_choice,
    default_fields, left_out_notice, open, refine_combos, retier, tier_choices,
};
pub use state::{DEFAULT_SHOWN, Pick, RowStep, SweepDialog, columns_of, followed};
pub use text::{
    CSV_COPIED, DASH_PX, DEFAULT_PLOT_PX, DESIGN_MOVED_ON, GAP_PX, NOTHING_TO_SWEEP, READOUT_HINT,
    SAVE_CSV_TITLE, SweepCellView, SweepColumnView, SweepLegendView, SweepPathView, SweepRowView,
    TIER_GONE, USE_LABEL, angle_used_text, axis_labels, chart_x, column_views, csv_file_name,
    dash_path, finished_status, form_notice, is_dashed, legend_views, path_views, readout,
    result_title, running_status, status_label, table_views, use_label, use_refusal,
};
