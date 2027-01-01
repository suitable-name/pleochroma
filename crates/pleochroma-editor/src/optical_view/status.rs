//! The status words of Optical Diagnostics.

use pleochroma::color::metrics::OpticalImage;

/// The detail shown while the view is being orbited and no map lies on it.
pub const CAMERA_MOVING: &str = "Camera Moving";

/// The detail shown until the beauty frame of the current scene is on screen.
pub const WAITING_FOR_FRAME: &str = "Waiting for a Matching Beauty Frame";

/// The detail of an enabled overlay that is not shown (a hidden tab, the Solid view).
pub const SUSPENDED_SOLID: &str = "Solid Hatching Shows Critical-Angle Risk";

/// The detail of a published pass: its size and its samples per pixel.
#[must_use]
pub fn pass_detail(map: &OpticalImage) -> String {
    format!(
        "{} x {} - {} Samples/Pixel",
        map.width, map.height, map.samples
    )
}

/// The line shown in place of the limitations when a pass failed with `reason`.
#[must_use]
pub fn failed_pass(reason: &str) -> String {
    format!("Diagnostic Pass: {reason}")
}

/// The state of the diagnostic overlay whose status line is shown.
///
/// The numeric value is the status code a front end stores beside the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    /// The overlay is switched off.
    Off = 0,
    /// A pass or a matching beauty frame is pending.
    Updating = 1,
    /// The single-sample draft pass is shown.
    Draft = 2,
    /// The refined pass is shown.
    Ready = 3,
    /// No overlay can be shown: the scene is refused or the pass failed.
    Unavailable = 4,
    /// The overlay is enabled but not shown (hidden tab, Solid view).
    Suspended = 5,
}

/// The status line: the state's name, then the detail after a dash.
///
/// Details are Title Case. An empty detail gives the state's name alone.
#[must_use]
pub fn text(status: Status, detail: &str) -> String {
    let label = match status {
        Status::Off => "Off",
        Status::Updating => "Updating",
        Status::Draft => "Draft / Refining",
        Status::Ready => "Ready",
        Status::Unavailable => "Unavailable",
        Status::Suspended => "Suspended",
    };
    if detail.is_empty() {
        label.to_string()
    } else {
        format!("{label} - {detail}")
    }
}
