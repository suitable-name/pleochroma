//! The tier-list row builders, as Slint `EditorTierItem`s: thin adapters over
//! `pleochroma_editor::view_model::rows` (shared with the web app), which builds
//! the plain `TierRow`s -- see that module for what each builder does and when a
//! caller uses it.

use super::row_format::tier_items_from_rows;
use crate::EditorTierItem;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::view_model::rows;

// Only the identity pins (a test module) still read the tagged findings.
#[cfg(test)]
pub(in crate::gui::editor) use pleochroma_editor::view_model::rows::manufacturability_warnings_tagged;

#[cfg(test)]
std::thread_local! {
    /// The full manufacturability passes the row builder ran on this thread.
    static CHECKS_RUN_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The full manufacturability passes the row builder ran on this thread so far.
#[cfg(test)]
#[must_use]
pub(in crate::gui::editor) fn checks_run_here() -> usize {
    CHECKS_RUN_HERE.get()
}

/// Counts the full pass the shared row builder runs on the calling thread: it does so for a
/// design without concave tools that is given no findings.
#[cfg(any(test, feature = "ui-harness"))]
fn note_check_run(
    design: &Design,
    warnings: Option<&[pleochroma_cut_core::ManufacturabilityWarning]>,
) {
    if warnings.is_none() && design.concave_tiers.is_empty() {
        #[cfg(test)]
        CHECKS_RUN_HERE.set(CHECKS_RUN_HERE.get() + 1);
        #[cfg(feature = "ui-harness")]
        crate::harness_support::note_check_run();
    }
}

/// [`rows::tier_items_stale_with_last_solved`] as Slint rows.
#[must_use]
pub(in crate::gui::editor) fn tier_items_stale_with_last_solved(
    design: &Design,
    n_d: f64,
    last_solved: Option<&rows::LastSolve>,
    dirty: &std::collections::BTreeSet<usize>,
) -> Vec<EditorTierItem> {
    tier_items_from_rows(rows::tier_items_stale_with_last_solved(
        design,
        n_d,
        last_solved,
        dirty,
    ))
}

/// [`rows::tier_items`] as Slint rows (solves `design` once).
pub(in crate::gui::editor) fn tier_items(design: &Design, n_d: f64) -> Vec<EditorTierItem> {
    tier_items_from_rows(rows::tier_items(design, n_d))
}

/// [`rows::tier_items_from_result`] as Slint rows: the rows of a solve the caller already
/// holds, failed or not, without solving again.
pub(in crate::gui::editor) fn tier_items_from_result(
    design: &Design,
    solved: &Result<Vec<SolvedTier>, pleochroma_cut_core::DesignSolveError>,
    n_d: f64,
) -> Vec<EditorTierItem> {
    tier_items_from_rows(rows::tier_items_from_result(design, solved, n_d))
}

/// [`rows::tier_items_from_solved`] as Slint rows.
///
/// # Panics
///
/// `solved` must have one entry per tier `design` currently has, in the same
/// order -- see [`rows::tier_items_from_solved`].
#[cfg(test)]
pub(in crate::gui::editor) fn tier_items_from_solved(
    design: &Design,
    solved: &[SolvedTier],
    n_d: f64,
) -> Vec<EditorTierItem> {
    tier_items_from_rows(rows::tier_items_from_solved(design, solved, n_d))
}

/// [`rows::tier_items_from_solved_with_warnings`] as Slint rows: the rows of a UI thread,
/// whose manufacturability findings come from the worker's pass (`warnings`) instead of
/// being worked out here.
///
/// # Panics
///
/// As [`rows::tier_items_from_solved_with_warnings`].
pub(in crate::gui::editor) fn tier_items_from_solved_with_warnings(
    design: &Design,
    solved: &[SolvedTier],
    n_d: f64,
    warnings: Option<&[pleochroma_cut_core::ManufacturabilityWarning]>,
) -> Vec<EditorTierItem> {
    #[cfg(any(test, feature = "ui-harness"))]
    note_check_run(design, warnings);
    tier_items_from_rows(rows::tier_items_from_solved_with_warnings(
        design, solved, n_d, warnings,
    ))
}
