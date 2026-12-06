//! Design Paths as view data for the desktop app (blueprint 7.1, "Editor crate").
//!
//! Nothing here measures, solves or draws: it turns the inert results of
//! `pleochroma_cut_core::explore` into plain data (strings, numbers, flags, small enums) that the
//! Slint model mirrors field by field, and turns the form's choices into the core's request.
//!
//! - [`form`]: [`RunForm`] to [`pleochroma_cut_core::explore::ExploreConfig`] and
//!   `ExploreOptions`, the labels and the estimate line (screen A).
//! - [`text`]: every sentence: weaknesses, paths, results, stages, refusals.
//! - [`cards`]: the weakness rows, the path cards, the "Your design now" tile and [`ResultView`]
//!   (screens A and B).
//! - [`figures`]: the figure rows with "same", the region bars, the picture pose and the sheet
//!   changes (screen C).
//! - [`apply`]: a path as one undoable edit, or a path up to one of its steps.
//!
//! A path holds one move, or several steps when the run looked deeper; the cards name the steps and
//! [`step_rows`] lists them with what each step changed.
//!
//! Every threshold-like number here (the noise bands) is a start value until the owner's
//! calibration sessions.

pub mod apply;
pub mod cards;
pub mod figures;
pub mod form;
pub mod text;

#[cfg(test)]
mod tests;

pub use apply::{
    ApplyError, ApplyPlan, apply_label, apply_step_label, plan_apply, plan_apply_step,
};
pub use cards::{
    BadgeTone, BadgeView, BaseTileView, CardView, ChipView, ResultView, RockLayer, StepRowView,
    WeaknessRowView, base_tile, card_view, card_views, further_inputs, further_weaknesses,
    result_view, step_rows, weakness_rows,
};
pub use figures::{
    Direction, FigureGroupView, FigureInputs, FigureRowView, FigureSpec, RegionBarView,
    RegionSplit, RockedPose, SheetChangeRowView, SheetChangeTag, figure_groups, region_bars,
    rocked_pose, sheet_change_rows,
};
pub use form::{
    BlockChoice, RunForm, RunSize, TiltRating, estimate_seconds, estimate_text, measured_rate,
};
pub use text::{TriedRowView, refusal_sentence, stage_text};
