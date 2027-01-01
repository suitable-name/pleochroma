//! The harness's seam into the Design Paths window. The refused start of a Paths worker is
//! the general thread refusal (`thread_fault`), armed through `refuse_next_thread`.

use super::windows::shown;

/// Fills the shown Paths result up to `count` paths by repeating its first one, for the
/// scenarios of the list. `false` when no shown result has a path.
#[must_use]
pub fn repeat_paths(ui: &crate::MainWindow, count: usize) -> bool {
    crate::gui::harness_repeat_paths(ui, count)
}

/// A clone of the live Paths window, or `None` when never created or closed.
#[must_use]
pub fn paths_window() -> Option<crate::PathsWindow> {
    shown(crate::gui::harness_paths_window())
}
