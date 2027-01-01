//! The words of the badge "Tilt to Window", the same in the desktop's and the browser's tilt
//! dialog.

use pleochroma::color::metrics::TiltToWindow;

/// The badge's text; `None` while the tilt to window is not known, when there is no badge.
///
/// The state chooses between the two texts, never the number, so a crossing at 90 degrees
/// reads `Tilt to Window 90\u{b0}`. The degrees have one decimal, and none when the value
/// rounds to a whole number.
#[must_use]
pub fn tilt_to_window_text(window: TiltToWindow) -> Option<String> {
    match window {
        TiltToWindow::Unavailable => None,
        TiltToWindow::Never => Some("No window to 90\u{b0}".to_owned()),
        TiltToWindow::Crossed(degrees) => {
            let shown = (degrees * 10.0).round() / 10.0;
            Some(format!("Tilt to Window {shown}\u{b0}"))
        }
    }
}
