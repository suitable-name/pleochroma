//! The browser's command palette: the command table and the rows it lists.
//!
//! The table lives here as plain data, with one [`WebAction`] per command, so its search, its
//! availability reasons and the guide locks are tested natively; the page runs each action
//! through the same Slint calls its menu item or control uses (`editor::commands`). The shape
//! of a command, the checks it lists and the rows built from them are the shared core in
//! `pleochroma_editor::commands`.

mod table;
pub use table::WEB_COMMANDS;

use pleochroma_editor::commands::{
    recents::Recents,
    rows::{PaletteRow, entries, rows_for},
    search::Ranker,
    state::CommandState,
};
use pleochroma_editor::long_jobs::LongJob;

/// The long jobs behind the page's three running flags, in start order.
#[must_use]
pub fn running_jobs(solve: bool, deep: bool, optimize: bool) -> Vec<LongJob> {
    [
        (solve, LongJob::Solve),
        (deep, LongJob::DeepSolve),
        (optimize, LongJob::Optimize),
    ]
    .into_iter()
    .filter_map(|(on, job)| on.then_some(job))
    .collect()
}

/// What the browser does when a palette command runs.
///
/// One variant per command of [`WEB_COMMANDS`]. The page matches every variant in one
/// exhaustive `match`, so a command added to the table cannot go unhandled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebAction {
    /// File > New Design...
    FileNew,
    /// File > Open...
    FileOpen,
    /// File > Library...
    FileLibrary,
    /// File > Save .asc
    FileSaveAsc,
    /// File > Save Design (.psdd)
    FileSave,
    /// File > Save to Library
    FileSaveLibrary,
    /// File > Export .gcs
    FileExportGcs,
    /// File > Download Cutting Sheet (HTML)
    FileSheetHtml,
    /// File > Download Cutting Sheet (PDF)
    FileSheetPdf,
    /// File > Download Diagram PNG
    FileDiagramPng,
    /// File > Export PNG...
    FileExportPng,
    /// File > Render Jobs...
    FileRenderJobs,
    /// Edit > Undo
    EditUndo,
    /// Edit > Redo
    EditRedo,
    /// Edit > Edit as Text...
    EditAsText,
    /// Edit > Preferences...
    EditPreferences,
    /// Use the Simple Interface
    EditSimpleInterface,
    /// Use the Advanced Interface
    EditAdvancedInterface,
    /// The Render tab (Alt+1)
    ViewTabRender,
    /// The Solid tab (Alt+2)
    ViewTabSolid,
    /// The Diagram tab (Alt+3)
    ViewTabDiagram,
    /// The Solid tab's Slice pill (S)
    ViewSlice,
    /// The Solid tab's Snap pill
    ViewSnap,
    /// The Tilt Performance dialog
    ViewTiltCurve,
    /// Duplicate the selected tier (Ctrl+D)
    TierDuplicate,
    /// Delete the selected tier
    TierDelete,
    /// Move the selected tier earlier (Alt+Up)
    TierMoveUp,
    /// Move the selected tier later (Alt+Down)
    TierMoveDown,
    /// Adopt all imported meets
    TierAdoptAll,
    /// Solve (F5)
    SolveRun,
    /// Deep Solve
    SolveDeep,
    /// Design > Optimize Angles...
    SolveOptimize,
    /// Design > Retarget for Material...
    SolveRetarget,
    /// The Baseline menu's Set as Baseline
    SolveSnapshot,
    /// The Baseline menu's Compare to Baseline
    SolveCompare,
    /// Design > Design Settings...
    ToolsDesignSettings,
    /// Design > Material Reference...
    ToolsMaterialReference,
    /// Edit > Angle Sweep...
    ToolsAngleSweep,
    /// Design > Cutting Mode... (Alt+C)
    ToolsCuttingMode,
    /// Library > Plan Rough...
    LibraryPlanRough,
    /// Library > Selected Design > Exclude from or Include in Planner
    LibraryPlannerExcluded,
    /// Help > Guided Walkthrough
    HelpWalkthrough,
    /// Help > Tutorials...
    HelpTutorials,
    /// Help > User Guide
    HelpManual,
    /// Help for This Screen: the browser's User Guide, its only manual page.
    HelpContext,
    /// Help > Glossary
    HelpGlossary,
    /// Help > Keyboard Shortcuts (?)
    HelpShortcuts,
    /// Help > Licenses
    HelpLicenses,
}

/// The rows the browser palette shows for `query`: the ranked indices into [`WEB_COMMANDS`]
/// and one row per command with its reason when it cannot run in `state`.
///
/// A fresh [`Ranker`] is used; a session keeps one across keystrokes through
/// [`web_rows_with`].
#[must_use]
pub fn web_rows(
    query: &str,
    recents: &Recents,
    state: &CommandState,
) -> (Vec<usize>, Vec<PaletteRow>) {
    web_rows_with(&mut Ranker::default(), query, recents, state)
}

/// [`web_rows`] with the caller's [`Ranker`], so a session folds the command table once
/// instead of on every query.
#[must_use]
pub fn web_rows_with(
    ranker: &mut Ranker,
    query: &str,
    recents: &Recents,
    state: &CommandState,
) -> (Vec<usize>, Vec<PaletteRow>) {
    let entries = entries(WEB_COMMANDS);
    let order = ranker.rank(query, &entries, recents.ids());
    let rows = rows_for(&order, WEB_COMMANDS, |command| {
        command.requirements_hold(state)
    });
    (order, rows)
}

#[cfg(test)]
mod tests;
