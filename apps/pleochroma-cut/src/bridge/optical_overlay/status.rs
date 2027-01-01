//! Writing the overlay's state into `OpticalModel`. The states and the status line's words are
//! `pleochroma_editor::optical_view::status`, shared with the browser.
use crate::{MainWindow, OpticalModel};
use pleochroma_editor::optical_view::status::{Status, text};
use slint::ComponentHandle;

/// The status and the detail last written into the window.
pub(super) type Line = (Status, String);

/// Writes the status line when it differs from the last one written.
pub(super) fn set(ui: &MainWindow, line: &mut Line, status: Status, detail: &str) {
    if line.0 == status && line.1 == detail {
        return;
    }
    line.0 = status;
    detail.clone_into(&mut line.1);
    ui.global::<OpticalModel>()
        .set_status(text(status, detail).into());
}
