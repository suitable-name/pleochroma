//! A camera pan scales with the eye distance without overflowing or underflowing the
//! length of the eye position.

use super::Camera;
use glam::Vec3;

fn camera_at(distance: f32) -> Camera {
    Camera {
        origin: Vec3::new(0.0, 0.0, distance),
        forward: Vec3::NEG_Z,
        right: Vec3::X,
        up: Vec3::Y,
        fov_tan: 0.5,
    }
}

/// The pan moves the eye by `pan * distance * fov_tan` at every scale: at 1e20 a plain
/// squared length overflows to infinity, at 1e-30 it underflows to 0 (no pan at all).
#[test]
fn a_pan_is_proportional_to_the_eye_distance_at_any_scale() {
    for distance in [1.0e-30_f32, 1.0e-10, 1.0, 1.0e10, 1.0e20] {
        let panned = camera_at(distance).with_pan([0.5, 0.0]);
        assert!(panned.origin.is_finite(), "distance {distance}");
        let expected = -0.5 * distance * 0.5;
        let got = panned.origin.x;
        assert!(
            (got - expected).abs() <= 1e-6 * expected.abs(),
            "distance {distance}: moved {got}, expected {expected}"
        );
    }
}

/// A zero pan keeps the camera exactly, and a non-finite eye is never stored.
#[test]
fn a_zero_pan_is_exact_and_the_origin_stays_finite() {
    assert_eq!(
        camera_at(3.0).with_pan([0.0, 0.0]).origin,
        camera_at(3.0).origin
    );
    let huge = camera_at(f32::MAX).with_pan([0.5, 0.5]);
    assert!(huge.origin.is_finite());
}
