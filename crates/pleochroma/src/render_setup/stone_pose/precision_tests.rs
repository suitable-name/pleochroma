//! A tiny tilt survives `from_rotation` and `facing` (the angle comes from `atan2` of the
//! horizontal length, not from `acos` / `asin` of a value that rounds to 1).

use super::{StonePose, Vec3};

/// A 0.01 degree tilt (cos = 0.99999998, which rounds to 1 in `f32`) round-trips through
/// `rotation` and `from_rotation`; an `acos` would read 0.
///
/// Tolerance: the table normal `r * Y` is built from products of `sin(tilt)` and `sin`/`cos` of
/// the turn (its other terms are exact zeros), so it keeps the relative precision of `f32`, an
/// ulp of 2^-24 = 6e-8 per rounding. A handful of roundings (the `to_radians` of the tilt, the
/// sine, the turn factor, the `hypot`, the `atan2`, the `to_degrees`) is below 5 ulp = 3e-7 of
/// the 0.01 degree, which is 3e-9 degree; 1e-7 degree is 30 times that and still 100 times
/// tighter than 0.01 degree.
#[test]
fn a_hundredth_of_a_degree_tilt_survives_from_rotation() {
    for turn in [0.0_f32, 37.0, 200.0] {
        let pose = StonePose {
            tilt_deg: 0.01,
            turn_deg: turn,
            spin_deg: 0.0,
        };
        let back = StonePose::from_rotation(pose.rotation(), StonePose::IDENTITY);
        assert!(
            (back.tilt_deg - 0.01).abs() < 1e-7,
            "turn {turn}: tilt {} (a lost tilt reads 0)",
            back.tilt_deg
        );
        if turn != 0.0 {
            assert!(
                (back.turn_deg - turn).abs() < 0.01,
                "turn {}",
                back.turn_deg
            );
        }
    }
}

/// An eye 0.01 degree off the vertical tilts the table by 0.01 degree; a
/// `90 - asin(y)` would round `y` to 1 and give 0.
///
/// Tolerance: the eye is `(sin a, cos a, 0)` in `f32`, each component with relative error of one
/// ulp (6e-8); `hypot` and `atan2` add one each, so the tilt is within about 4 ulp of its 0.01
/// degree, 2.4e-9 degree; 1e-7 degree leaves a margin of 40.
#[test]
fn an_eye_a_hundredth_of_a_degree_off_the_vertical_tilts_the_table() {
    let angle = 0.01_f32.to_radians();
    let eye = Vec3::new(angle.sin(), angle.cos(), 0.0);
    let pose = StonePose::facing(eye, 0.0);
    assert!(
        (pose.tilt_deg - 0.01).abs() < 1e-7,
        "tilt {} (a lost tilt reads 0)",
        pose.tilt_deg
    );
    // Away from the pole, and below the horizon, nothing moved.
    let level = StonePose::facing(Vec3::new(0.0, 0.5, 1.0), 0.0);
    assert!(
        (level.tilt_deg - 63.434_95).abs() < 1e-3,
        "{}",
        level.tilt_deg
    );
    assert_eq!(StonePose::facing(Vec3::NEG_Y, 0.0).tilt_deg, 90.0);
}
