//! The Angle Sweep dialog's Two Tiers mode, shared by the desktop and the browser: what the
//! mode shows and decides, without a GUI toolkit.
//!
//! - [`state`]: what the mode remembers between callbacks, its form check and the question
//!   about a long sweep with tilt averages.
//! - [`text`]: the heat map's legend texts, the readout, the axis labels, the status lines
//!   and the mode's sentences.
//!
//! The heat map's pixels are [`super::heatmap`]; a front end keeps its worker thread, its
//! window state and the mapping of these plain views onto its own row types.

pub mod state;
pub mod text;

#[cfg(test)]
mod tests;

pub use crate::sweep::dialog::{CSV_COPIED, DESIGN_MOVED_ON, SAVE_CSV_TITLE};
pub use state::{
    Checked2d, Pick2d, SavedForm, TILT_CONFIRM_CELLS, TwoTierDialog, axis_fields, check_2d,
    default_b_choice, default_fields_2d, figures_of, needs_tilt_confirm, refusal_text,
    tilt_question,
};
pub use text::{
    HeatView, NO_CHANGE, NOT_SHOWN, READOUT_HINT_2D, REFINE_TIMES_FINER, Readout, STOPPING,
    SWEEP_STOPPED_UNEXPECTEDLY, axis_label, cell_figures, center_of, csv_file_name_2d,
    csv_saved_text, figure_label, finished_status, heat_view, legend_texts,
    pair_used_text, readout, readout_figures, result_title, running_status, use_refusal,
};
