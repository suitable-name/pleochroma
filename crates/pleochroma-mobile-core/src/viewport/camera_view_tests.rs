//! The camera pills: Reset is the viewport's own pose restore.

use pleochroma_solid::preview::camera::{self, StandardView};

use super::{FIT_VIEW, RESET_POSE, RESET_VIEW, ViewportState};

/// Reset is the viewport's own pose restore: the shared `camera::standard_view` reads the same
/// index as Turn 90, so forwarding it would turn the image instead of resetting it.
#[test]
fn reset_restores_the_pose_and_is_not_the_shared_turn_view() {
    let mut vp = ViewportState::default();
    vp.set_view(320.0, 200.0, 1.0, false);
    vp.set_standard_view(1);
    let top = vp.camera;
    assert_ne!(top, RESET_POSE);
    assert_ne!(
        camera::standard_view(StandardView::Turn90, top, 1.5, camera::FreeBand::FULL).pose,
        RESET_POSE,
        "the shared Turn 90 view turns the stone about its vertical axis"
    );
    assert_eq!(FIT_VIEW, 5);
    vp.set_standard_view(RESET_VIEW);
    assert_eq!(vp.camera, RESET_POSE);
}

/// An unknown camera pill index leaves the pose alone: it never becomes some
/// other view.
#[test]
fn an_unknown_camera_pill_changes_nothing() {
    let mut vp = ViewportState::default();
    vp.set_view(320.0, 200.0, 1.0, false);
    vp.set_standard_view(1);
    let before = vp.camera;
    vp.set_standard_view(42);
    vp.set_standard_view(-1);
    assert_eq!(vp.camera, before);
}

/// A view that reports NaN (not laid out yet) keeps the last real size.
#[test]
fn a_non_finite_view_size_is_refused() {
    let mut vp = ViewportState::default();
    vp.set_view(320.0, 200.0, 1.0, false);
    let size = vp.raster_size();
    assert!(!vp.set_view(f32::NAN, 200.0, 1.0, false));
    assert!(!vp.set_view(320.0, f32::INFINITY, 1.0, false));
    assert_eq!(vp.raster_size(), size);
}

/// The way up of an orbit drag is taken at its first step: a drag that crosses the pole
/// keeps following the hand.
#[test]
fn an_orbit_drag_keeps_its_direction_across_the_pole() {
    let mut vp = ViewportState::default();
    vp.set_view(320.0, 200.0, 1.0, false);
    vp.camera.pitch = 1.5;
    let yaw = vp.camera.yaw;
    // Vertical steps carry the pitch over the pole (past pi / 2) within one drag.
    vp.orbit(0.0, 20.0);
    assert!(vp.camera.pitch > std::f32::consts::FRAC_PI_2);
    let before = vp.camera.yaw;
    vp.orbit(10.0, 0.0);
    let upright_turn = vp.camera.yaw - before;
    assert!(upright_turn < 0.0, "same direction as at the press");
    assert!((before - yaw).abs() < 1e-6);
}
