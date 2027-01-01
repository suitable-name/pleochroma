//! Releases the state a main window leaves on the UI thread after the window is gone.
//!
//! Window-local holders register themselves. The calls by name close windows, stop
//! searches, advance counters, notify waiting callers, or release a holder that still
//! needs its own cleanup. The app releases this state after its event loop ends, and
//! each main window starts with the previous window's state released.
//!
//! The UI harness also reports the holders still set after shutdown.

use super::{editor, help, library::search, render, render_jobs, rough_plan};

/// Hides the secondary windows kept in thread-local state.
pub(super) fn close_secondary_windows() {
    editor::close_compare_window();
    editor::explore::close_popout_for_app();
    rough_plan::close_planner_window();
    super::material_reference::close_window();
    help::close_help_window();
}

/// Releases the window state left on the current UI thread.
pub fn release_window_state() {
    close_secondary_windows();
    search::cancel_pending_searches();
    editor::release_window_state();
    render::design_lighting::release_window_state();
    render_jobs::view::session::release_window_state();
    super::window_local::release_all();
}

/// Names holders that still retain window state after [`release_window_state`].
/// The UI harness uses this to trace handles surviving a shutdown. UI thread only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn live_holders() -> Vec<&'static str> {
    super::window_local::held()
}
