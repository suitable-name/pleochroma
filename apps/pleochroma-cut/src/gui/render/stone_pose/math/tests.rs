use super::*;
use std::f32::consts::PI;

/// A small stone: a girdle ring of four corners, a crown point and a deeper culet.
pub(in crate::gui::render::stone_pose) fn stone() -> Vec<Vec3> {
    vec![
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, 0.7),
        Vec3::new(0.0, 0.0, -0.7),
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::new(0.0, -0.8, 0.0),
    ]
}

/// Whether two rotations agree element by element.
fn same_rotation(a: Mat3, b: Mat3) -> bool {
    (a - b).to_cols_array().iter().all(|v| v.abs() < 1e-4)
}

#[test]
fn a_pose_drag_down_tilts_and_right_turns_at_the_orbit_rate() {
    let pose = pose_drag_step(StonePose::IDENTITY, 0.0, 0.0, 0.0, 100.0);
    assert!((pose.tilt_deg - 45.836_624).abs() < 1e-3);
    assert!(pose.turn_deg.abs() < 1e-3 || (pose.turn_deg - 360.0).abs() < 1e-3);
    let pose = pose_drag_step(StonePose::IDENTITY, 0.0, 0.0, 100.0, 0.0);
    assert!((pose.turn_deg - 45.836_624).abs() < 1e-3);
    assert!(pose.tilt_deg.abs() < 1e-6);
}

#[test]
fn a_pose_drag_down_leans_the_table_towards_the_camera_from_any_side() {
    // The camera looks from +X (yaw 90 degrees): down leans the table towards +X, not to the
    // side, whatever the stone's turn.
    for turn in [0.0_f32, 90.0, 200.0] {
        let posed = StonePose {
            tilt_deg: 0.0,
            turn_deg: turn,
            spin_deg: 0.0,
        };
        let pose = pose_drag_step(posed, PI / 2.0, 0.0, 0.0, 100.0);
        let normal = pose.rotation() * Vec3::Y;
        assert!(normal.x > 0.7, "turn {turn}: {normal:?}");
        assert!(normal.z.abs() < 1e-3, "turn {turn}: {normal:?}");
    }
    // A tilted, turned stone tips about the camera's right axis: the normal's component along
    // that axis stays, and it moves towards the eye.
    let posed = StonePose {
        tilt_deg: 30.0,
        turn_deg: 90.0,
        spin_deg: 10.0,
    };
    let before = posed.rotation() * Vec3::Y;
    let after = pose_drag_step(posed, 0.0, 0.0, 0.0, 40.0).rotation() * Vec3::Y;
    assert!((after.x - before.x).abs() < 1e-4, "{before:?} -> {after:?}");
    assert!(after.z > before.z, "{before:?} -> {after:?}");
}

#[test]
fn a_pose_drag_is_the_camera_relative_rotation_and_never_stops() {
    let right = |yaw: f32| Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    for yaw in [0.0_f32, 0.7, 2.5, -1.2] {
        for posed in [
            StonePose {
                tilt_deg: 170.0,
                turn_deg: 350.0,
                spin_deg: 33.0,
            },
            StonePose {
                tilt_deg: 20.0,
                turn_deg: 45.0,
                spin_deg: 300.0,
            },
        ] {
            // Down past table-down and up past table-up carry on: the result is the drag's
            // rotation of the posed stone, exactly.
            for dy in [100.0_f32, -1000.0] {
                let pose = pose_drag_step(posed, yaw, 0.0, 0.0, dy);
                let expected =
                    Mat3::from_axis_angle(right(yaw), (dy * DEGREES_PER_PIXEL).to_radians())
                        * posed.rotation();
                assert!(
                    same_rotation(pose.rotation(), expected),
                    "yaw {yaw}, dy {dy}: {posed:?} -> {pose:?}"
                );
            }
            // Horizontal is a turntable turn about the world vertical.
            let pose = pose_drag_step(posed, yaw, 0.0, 100.0, 0.0);
            let expected = Mat3::from_rotation_y((100.0 * DEGREES_PER_PIXEL).to_radians())
                * posed.rotation();
            assert!(
                same_rotation(pose.rotation(), expected),
                "{posed:?} -> {pose:?}"
            );
        }
    }
}

#[test]
fn a_pose_drag_follows_a_rolled_picture_and_ignores_non_finite_deltas() {
    // A quarter roll sends a horizontal drag along the picture's vertical: it tips the upright
    // table back from the camera at yaw 0.
    let pose = pose_drag_step(
        StonePose {
            tilt_deg: 90.0,
            turn_deg: 0.0,
            spin_deg: 0.0,
        },
        0.0,
        PI / 2.0,
        100.0,
        0.0,
    );
    assert!((pose.tilt_deg - (90.0 - 45.836_624)).abs() < 1e-2);
    let posed = StonePose {
        tilt_deg: 10.0,
        turn_deg: 20.0,
        spin_deg: 30.0,
    };
    assert_eq!(pose_drag_step(posed, 0.0, 0.0, f32::NAN, 1.0), posed);
}

#[test]
fn face_the_camera_turns_to_the_eye_and_keeps_the_spin() {
    // The default camera: yaw 0, pitch 0.45 rad (25.8 degrees) leaves 64.2 degrees of tilt.
    let pose = face_camera_pose(0.0, 0.45, 0.0, [0.0, 0.0], 40.0)
        .expect("a fixed pose is a valid camera");
    assert!(pose.turn_deg.abs() < 1e-3 || (pose.turn_deg - 360.0).abs() < 1e-3);
    assert!((pose.tilt_deg - (90.0 - 0.45_f32.to_degrees())).abs() < 1e-3);
    assert!((pose.spin_deg - 40.0).abs() < 1e-6);
    // Yaw 90 degrees looks from +X.
    let pose = face_camera_pose(PI / 2.0, 0.0, 0.0, [0.0, 0.0], 0.0)
        .expect("a fixed pose is a valid camera");
    assert!((pose.turn_deg - 90.0).abs() < 1e-3);
    assert!((pose.tilt_deg - 90.0).abs() < 1e-3);
}

#[test]
fn product_shot_sets_the_camera_and_faces_it() {
    let shot = product_shot(&stone(), 0.6, 25.0, 16.0 / 9.0).expect("a stone with corners");
    assert!((shot.pitch - 15.0_f32.to_radians()).abs() < 1e-6);
    assert!(shot.roll.abs() < f32::EPSILON);
    assert!((shot.yaw - 0.6).abs() < f32::EPSILON);
    assert!((shot.pose.spin_deg - 25.0).abs() < 1e-4);
    // The table faces the eye: about 75 degrees of tilt, turned towards the yaw (the pan
    // moves the eye a little off the unpanned direction).
    assert!(shot.pose.tilt_deg > 60.0 && shot.pose.tilt_deg < 90.0);
    assert!((shot.pose.turn_deg - 0.6_f32.to_degrees()).abs() < 12.0);
}

#[test]
fn product_shot_fits_twice_the_bounding_radius() {
    let shot = product_shot(&stone(), 0.0, 0.0, 1.5).expect("a stone with corners");
    // The farthest corner is 1.0 from the origin.
    let wanted = fit_distance_for_view(2.0, 1.5);
    assert!((shot.distance - wanted).abs() < 1e-4);
    assert!(shot.distance > fit_distance_for_view(1.0, 1.5));
}

#[test]
fn product_shot_puts_the_contact_point_at_the_picture_centre() {
    let vertices = stone();
    let shot = product_shot(&vertices, 0.6, 0.0, 16.0 / 9.0).expect("a stone with corners");
    let contact = contact_point(&vertices, shot.pose);
    let camera = Camera::new(shot.yaw, shot.pitch, shot.distance, DEFAULT_FOV_DEG)
        .expect("a product shot is a valid camera")
        .with_roll(shot.roll)
        .with_pan(shot.pan);
    let ray = contact - camera.origin;
    let depth = ray.dot(camera.forward);
    let x = ray.dot(camera.right) / (depth * camera.fov_tan);
    let y = ray.dot(camera.up) / (depth * camera.fov_tan);
    assert!(x.abs() < 2e-2 && y.abs() < 2e-2, "contact at ({x}, {y})");
}

#[test]
fn the_contact_point_is_the_lowest_posed_vertex() {
    let vertices = stone();
    assert_eq!(
        contact_point(&vertices, StonePose::IDENTITY),
        Vec3::new(0.0, -0.8, 0.0)
    );
    // Table down: the crown point is the lowest.
    let lying = contact_point(
        &vertices,
        StonePose {
            tilt_deg: 180.0,
            turn_deg: 0.0,
            spin_deg: 0.0,
        },
    );
    assert!((lying.y + 0.5).abs() < 1e-5);
}

#[test]
fn a_point_the_pan_clamp_cannot_reach_stays_in_the_picture() {
    // A point far to the right of a square picture: the pan stops at the picture's edge.
    let pan = pan_for_point(Vec3::new(-100.0, 0.0, 0.0), 0.0, 0.0, 3.0, 1.0)
        .expect("a fixed pose is a valid camera");
    assert!((pan[0] - 1.0).abs() < 1e-6);
    assert!(pan[1].abs() < 1e-6);
}

#[test]
fn a_pose_that_makes_no_camera_has_no_eye_and_no_product_shot() {
    assert!(eye_direction(f32::NAN, 0.0, 0.0, [0.0, 0.0]).is_none());
    assert!(face_camera_pose(f32::NAN, 0.0, 0.0, [0.0, 0.0], 0.0).is_none());
    assert!(pan_for_point(Vec3::ONE, 0.0, 0.0, f32::NAN, 1.0).is_none());
    assert!(product_shot(&stone(), f32::NAN, 0.0, 1.0).is_none());
}

#[test]
fn product_shot_needs_a_stone() {
    assert!(product_shot(&[], 0.0, 0.0, 1.0).is_none());
}
