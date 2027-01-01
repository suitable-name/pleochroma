//! How a scenario closes the window (`ui-harness` only): the title-bar close, its fault seam and
//! the restart the RADV workaround records.

use super::{
    fault_guard::{ArmedFault, OneShot},
    windows::{SecondaryWindow, is_window_open},
};
use crate::{TypedDrafts, gui::MainWindowHandle, harness_effects::windows_left};
use slint::{ComponentHandle, platform::WindowEvent};

/// Requests shutdown and returns the names of windows still open.
///
/// First it discards unapplied text, then it sends the main window the title-bar close request
/// and presses "Discard" if the close question opens. The typed text goes first because the app
/// keeps its window open and explains when it cannot apply the text. The close question scenarios
/// check that behavior separately.
///
/// An empty list is a clean close. The main window can refuse: while the temporary library is
/// being exported, and when the settings cannot be saved. This never closes another window
/// itself: that is the app's job, and a window left open is what the caller wants to know.
#[must_use]
pub fn close_all_windows(handle: &MainWindowHandle) -> Vec<&'static str> {
    let injected = FAIL_NEXT_SHUTDOWN.take_if(|()| true).is_some();
    let ui = &handle.ui;
    ui.global::<TypedDrafts>().invoke_discard_all();
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    if ui.get_close_confirm_open() {
        ui.invoke_close_confirm_discard();
    }
    let others = SecondaryWindow::ALL.map(|which| (which.label(), is_window_open(which)));
    windows_left(ui.window().is_visible(), &others, injected)
}

/// Retires a harness window after the close outcome has been recorded.
pub fn retire_main_window(handle: &MainWindowHandle) {
    super::windows::stop_registered_viewport();
    if handle.ui.window().is_visible() {
        let _ = handle.ui.hide();
    }
}

/// Whether the next [`close_all_windows`] reports a failure (see [`fail_next_shutdown`]).
static FAIL_NEXT_SHUTDOWN: OneShot<()> = OneShot::new();

/// Makes the next [`close_all_windows`] name the window "injected". The windows still close, so
/// the profile can be wiped.
pub fn fail_next_shutdown() -> ArmedFault {
    FAIL_NEXT_SHUTDOWN.arm((), "the failed shutdown")
}

/// Whether the RADV-workaround restart (the question's "Restart With Workaround", Preferences'
/// "Restart Now") was asked for since the last call, and clears the request.
///
/// The harness build only RECORDS the request (`gui::radv_workaround::request_restart`): it never
/// closes the window under test and never starts a process, so a harness run cannot relaunch
/// anything. A scenario reads this to prove the button reached the restart.
#[must_use]
pub fn take_radv_restart_request() -> bool {
    crate::gui::radv_workaround::take_pending_restart().is_some()
}

/// The file a restart would open now: the open design's design file, else the file it was
/// opened from.
#[must_use]
pub fn restart_design_file() -> Option<std::path::PathBuf> {
    crate::gui::radv_workaround::harness_open_design_file()
}
