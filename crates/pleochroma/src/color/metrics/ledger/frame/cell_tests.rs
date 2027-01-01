//! Cells by hand at unequal row and column, the grid domain and the limits of the angle.

use glam::Vec3;

use super::*;

/// The `f32` next to the quarter turn, `steps` representable values away.
const fn beside_face_up(steps: i32) -> f32 {
    f32::from_bits(FACE_UP_PITCH.to_bits().wrapping_add_signed(steps))
}

/// Fails when a column and a row are exchanged, the picture's `down` points up, or a
/// pose next to a pole loses its yaw branch.
///
/// Half square 2, grid 4: the cells are 1 wide, so column 3 is at 1.5 and row 1 at -0.5, and
/// with the half-cell shift at 2 and 0. With a radius of 3 the ray starts 6 before the plane.
#[test]
fn asymmetric_cells_follow_frame() {
    let unshifted = pattern_cell_point(2.0, 4, false, 1, 3);
    assert_eq!(unshifted, (1.5, -0.5));
    assert_eq!(pattern_cell_point(2.0, 4, true, 1, 3), (2.0, 0.0));

    let ray = |pitch: f32| {
        view_cell_ray(PoseFrame::of(0.0, pitch), 2.0, 3.0, 4, 3, 1, false).expect("a cell")
    };
    let above = ray(FACE_UP_PITCH);
    assert_eq!(above.origin, Vec3::new(1.5, 6.0, -0.5));
    assert_eq!(above.dir, Vec3::new(0.0, -1.0, 0.0));
    // Seen from below the columns stay and the rows turn over.
    let below = ray(-FACE_UP_PITCH);
    assert_eq!(below.origin, Vec3::new(1.5, -6.0, 0.5));
    assert_eq!(below.dir, Vec3::new(0.0, 1.0, 0.0));
    for steps in [-1, 1] {
        let near = ray(beside_face_up(steps));
        assert!(near.origin.distance(above.origin) < 1.0e-5, "{near:?}");
        assert!(near.dir.distance(above.dir) < 1.0e-6, "{near:?}");
        assert!(
            near.dir.z != 0.0,
            "a pose beside the quarter turn is tilted"
        );
    }
}

/// Fails when a grid outside 1 to 256 or a cell outside the grid gets a ray.
#[test]
fn a_cell_outside_the_grid_domain_has_no_ray() {
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let ray = |grid, i, j| view_cell_ray(frame, 1.0, 1.0, grid, i, j, false);
    assert!(ray(1, 0, 0).is_some());
    assert!(ray(256, 255, 255).is_some());
    assert!(ray(0, 0, 0).is_none());
    assert!(ray(257, 0, 0).is_none());
    assert!(ray(4, 4, 0).is_none());
    assert!(ray(4, 0, 4).is_none());
}

/// Fails when parallel, orthogonal or opposite directions are not 0, 90 and 180 degrees,
/// or a separation too small for an `acos` of the dot product reads as none.
///
/// The last pair is 1e-4 radians apart: its `f32` cosine rounds to one.
#[test]
fn the_separation_keeps_its_limits() {
    assert_eq!(separation_deg(Vec3::X, Vec3::X), 0.0);
    assert!((separation_deg(Vec3::X, Vec3::Z) - 90.0).abs() < 1.0e-12);
    assert!((separation_deg(Vec3::Y, Vec3::NEG_Y) - 180.0).abs() < 1.0e-12);
    let near = Vec3::new(1.0, 1.0e-4, 0.0);
    assert_eq!(Vec3::X.dot(near.normalize()).to_bits(), 1.0_f32.to_bits());
    // atan(1e-4) in degrees.
    assert!((separation_deg(Vec3::X, near) - 0.005_729_577_9).abs() < 1.0e-8);
}
