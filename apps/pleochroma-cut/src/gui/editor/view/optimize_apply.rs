//! The Optimize result table and the offers beside it. The preview of a candidate is
//! `gui::editor::stone_preview`.
//!
//! The status text, the candidate builders and the weight parser live in
//! `pleochroma_editor::optimize_view`, which the web app shares. The per-tier tables are in
//! [`super::solve_results`].

use crate::{
    MainWindow, OptimizeModel, OptimizeResultRow, gui::editor::optimize_panel,
};
use pleochroma::color::metrics::PatternFigures;
use pleochroma_cut_core::{Design, OptimizeOutcome, OptimizeResult};
use pleochroma_editor::optimize_view::{
    PATTERN_ROWS_NOTE, build_candidate_preview_design, explore_paths_offer,
};
use slint::ComponentHandle;

// Test-only paths to these helpers.
#[cfg(test)]
pub(in crate::gui::editor) use pleochroma_editor::optimize_view::{
    optimize_status_text, parse_optimize_weights,
};

/// The design `outcome` would give: the preview, the compare window and the proposed angles
/// all show this.
///
/// A candidate of the last Optimize run (found by [`optimize_panel::candidate_for_outcome`])
/// is built with its masts and with the tiers that follow a relation moved along
/// ([`build_candidate_preview_design`]); any other outcome falls back to
/// [`pleochroma_editor::optimize_view::build_optimize_preview_design`], which moves the
/// complete certified geometry, including mast changes.
///
/// # Errors
///
/// An outcome without a certificate, or one that no longer fits `design`, is refused with a
/// sentence for the cutter.
pub(in crate::gui::editor) fn try_build_optimize_preview_design(
    design: &Design,
    outcome: &OptimizeOutcome,
) -> Result<Design, String> {
    optimize_panel::candidate_for_outcome(outcome).map_or_else(
        || pleochroma_editor::optimize_view::build_optimize_preview_design(design, outcome),
        |candidate| build_candidate_preview_design(design, &candidate),
    )
}

/// [`pleochroma_editor::optimize_view::optimize_result_rows`], mapped to the
/// Optimize tab's Slint result rows -- each component on its own row, the blended
/// score last, every "after" cell naming its own signed delta and verdict.
pub(in crate::gui::editor) fn optimize_result_rows(
    outcome: &OptimizeOutcome,
) -> Vec<OptimizeResultRow> {
    pleochroma_editor::optimize_view::optimize_result_rows(outcome)
        .into_iter()
        .map(result_row)
        .collect()
}

/// One result line as the Slint result row.
pub(in crate::gui::editor) fn result_row(
    line: pleochroma_editor::optimize_view::OptimizeResultLine,
) -> OptimizeResultRow {
    OptimizeResultRow {
        label: line.label.into(),
        before: line.before.into(),
        after: line.after.into(),
        direction: line.direction,
    }
}

/// The pattern figures of the starting stone and of the shown candidate, measured off the UI
/// thread under the grading tray, ready for [`pattern_result_rows`].
pub(in crate::gui::editor) struct PatternRowFigures {
    /// The pattern figures of the starting stone.
    pub before: PatternFigures,
    /// The pattern figures of the shown candidate.
    pub after: PatternFigures,
    /// The face's Contrast of the two stones (the table-up `aset.contrast`), when both have it.
    pub contrast: Option<(f32, f32)>,
}

/// The pattern rows of the Optimize result, mapped to Slint rows.
///
/// The rows come from [`pleochroma_editor::optimize_view::pattern_result_rows`]; no figures give
/// no rows.
pub(in crate::gui::editor) fn pattern_result_rows(
    figures: Option<&PatternRowFigures>,
) -> Vec<OptimizeResultRow> {
    pleochroma_editor::optimize_view::pattern_result_rows(
        figures.map(|figures| (&figures.before, &figures.after)),
        figures.and_then(|figures| figures.contrast),
    )
    .into_iter()
    .map(result_row)
    .collect()
}

/// Shows or clears the line under the pattern rows: [`PATTERN_ROWS_NOTE`] while `rows_shown`.
pub(in crate::gui::editor) fn show_pattern_rows_note(ui: &MainWindow, rows_shown: bool) {
    let note = if rows_shown { PATTERN_ROWS_NOTE } else { "" };
    ui.global::<OptimizeModel>().set_result_note(note.into());
}

/// Puts the "Explore Paths" offer of a finished run on the Optimize tab.
///
/// The sentence shows when the run changed nothing or little, and nothing otherwise. It never
/// opens Paths by itself.
pub(in crate::gui::editor) fn show_explore_paths_offer(ui: &MainWindow, result: &OptimizeResult) {
    let sentence = explore_paths_offer(result).unwrap_or_default();
    ui.global::<OptimizeModel>()
        .set_paths_offer(sentence.into());
}

/// Takes the offer away, for a new run, a replaced design or an edit that makes the result stale.
pub(in crate::gui::editor) fn clear_explore_paths_offer(ui: &MainWindow) {
    ui.global::<OptimizeModel>().set_paths_offer("".into());
}

/// Registers the offer's click, which opens the Paths mode.
///
/// Called once from `optimize_panel::setup_optimize_panel`.
pub(in crate::gui::editor) fn setup_explore_paths_offer(ui: &MainWindow) {
    ui.global::<OptimizeModel>().on_explore_paths_clicked({
        let ui_weak = ui.as_weak();
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                crate::gui::editor::explore::open_paths(&ui);
            }
        }
    });
}

