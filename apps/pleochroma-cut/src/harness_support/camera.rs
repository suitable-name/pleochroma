//! What the harness reads of the active viewport's camera and light.

/// The current camera pose (yaw, pitch in radians, distance) of the active viewport.
///
/// # Panics
///
/// Panics if the viewport camera handles have not been registered yet.
#[must_use]
pub fn camera_pose() -> (f32, f32, f32) {
    crate::gui::render::camera_handles::camera_pose().expect("camera not registered")
}

/// The pan of the active viewport: where the stone sits in the picture, `[x, y]` in image
/// half-heights (x right, y up).
///
/// # Panics
///
/// Panics if the viewport camera handles have not been registered yet.
#[must_use]
pub fn camera_pan() -> [f32; 2] {
    crate::gui::render::camera_handles::camera_pan().expect("camera not registered")
}

/// The framing shift of the active viewport, in image half-heights.
///
/// # Panics
///
/// Panics if the viewport camera handles have not been registered yet.
#[must_use]
pub fn camera_frame_shift() -> f32 {
    crate::gui::render::camera_handles::camera_frame_shift().expect("camera not registered")
}

/// Reads the light direction (yaw and pitch in radians) after real viewport input.
///
/// # Panics
///
/// Panics when the camera has not been registered (before the main window is set up).
#[must_use]
pub fn light_pose() -> (f32, f32) {
    crate::gui::render::camera_handles::light_pose().expect("camera not registered")
}

/// Returns what `set_view(5)` (Fit) would set for the current view and stone size.
///
/// # Panics
///
/// Panics if the viewport camera handles have not been registered yet.
#[must_use]
pub fn fit_distance_now() -> f32 {
    crate::gui::render::camera_handles::fit_distance_now().expect("camera not registered")
}
