//! Observer point-of-view camera basis shared by the views of the optical figures.

use crate::optics::raytracer::view_frame;
use glam::Vec3;

/// Distance handed to the frame for the basis only: the basis is the normalised
/// direction towards the origin, so any positive distance yields the same frame.
const BASIS_DISTANCE: f32 = 1.0;

/// Builds the observer-PoV view basis (forward, right, up) from camera yaw/pitch.
///
/// Reads the frame from the same function the render camera builds its basis with, so the
/// gemological metrics are evaluated against the frame that is actually rendered,
/// including its `world_up` choice at and past the poles. It builds no camera; a
/// non-finite angle gives a non-finite frame.
#[must_use]
pub fn camera_view_basis(cam_yaw: f32, cam_pitch: f32) -> (Vec3, Vec3, Vec3) {
    let (_, forward, right, up) = view_frame(cam_yaw, cam_pitch, BASIS_DISTANCE);
    (forward, right, up)
}
