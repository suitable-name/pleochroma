//! Design Paths as view data for the desktop app and the browser.
//!
//! The form turns the user's choices into an exploration request. The cards and figures turn
//! the results of `pleochroma_cut_core::explore` into plain data for each front end's model.
//! [`sheet_change_rows`] solves the base and path designs to compare their cutting sheets.
//!
//! - [`form`]: [`RunForm`] to [`pleochroma_cut_core::explore::ExploreConfig`] and
//!   `ExploreOptions`, the labels, the estimate line and the material a run rates in (screen A).
//! - [`text`]: the words for weaknesses, paths, results, stages, refusals and control toasts.
//! - [`cards`]: the weakness rows, the path cards, the "Your design now" tile and [`ResultView`]
//!   (screens A and B).
//! - [`figures`]: the figure rows with "same", the region bars, the picture pose and the sheet
//!   changes (screen C).
//! - [`apply`]: a path as one undoable edit, or a path up to one of its steps.
//! - [`session`]: what a Paths view keeps between runs: the form values, the progress, the run cache
//!   and the levels of Explore Further.
//! - [`base`]: what the base of the shown level is called, and whether the level is out of date.
//!
//! A path holds one move, or several steps when the run looked deeper; the cards name the steps and
//! [`step_rows`] lists them with what each step changed.
//!
//! The noise bands of the figures are the crate's own, in [`crate::figure_change`]; a change
//! inside a figure's band reads "same".

pub mod apply;
pub mod base;
pub mod cards;
pub mod figures;
pub mod form;
pub mod observations;
pub mod session;
pub mod text;
pub mod trial_figures;

#[cfg(test)]
pub(crate) mod tests;

pub use apply::{
    ApplyError, ApplyPlan, apply_label, apply_step_label, plan_apply, plan_apply_step, step_title,
};
pub use base::{BaseKind, BaseRows, is_stale, without_links};
pub use cards::{
    BadgeTone, BadgeView, BaseTileView, CardView, ChipView, ResultView, RockLayer, StepRowView,
    WeaknessRowView, base_only_result, base_tile, card_view, card_views, result_view, step_rows,
    weakness_rows,
};
pub use figures::{
    Direction, FigureGroupView, FigureInputs, FigureRowView, FigureSpec, RegionBarView,
    RegionSplit, RockedPose, SheetChangeRowView, SheetChangeTag, breakable_indices, figure_groups,
    region_bars, rocked_pose, sheet_change_rows,
};
pub use form::{
    BlockChoice, RunForm, RunSize, Switch, Switches, TiltRating, estimate_seconds, estimate_text,
    measured_rate, run_material, size_details, size_hints,
};
pub use session::{
    BREADCRUMB_SEPARATOR, CachedRun, FormValues, Level, MAX_REFINE, MAX_SEEDS,
    MAX_STORED_RUNS, MIN_SEEDS, MIN_STEPS, Origin, OwnCounts, RunCache, RunProgress, ancestry_key,
    breadcrumb_text, form_from_values, further_allowed, join_titles, level_is_of_open_document,
    move_selection, own_counts, parse_count, run_paths, selection_after_dismiss,
    selection_after_restore, stage_code, unhidden_positions, visible_indices,
};
pub use text::{TriedRowView, refusal_sentence, stage_text};
pub use trial_figures::figures_against_open;
