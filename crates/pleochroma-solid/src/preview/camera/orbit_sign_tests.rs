//! The orbit drag against the real projection: a drag to the right moves the front of the
//! stone to the right on screen, upright or upside down, and a wheel step is a fixed
//! fraction of the distance whatever the stone's size.

use super::{OrbitDrag, band::FreeBand, orbit_distance_bounds_in, zoom_step};
use crate::{preview::CameraPose, raster::project_point};
use glam::Vec3;
use pleochroma::optics::raytracer::{Camera, DEFAULT_FOV_DEG};

const SIZE: (u32, u32) = (200, 200);

fn pose(pitch: f32) -> CameraPose {
    CameraPose {
        roll: 0.0,
        pan: [0.0, 0.0],
        yaw: 0.6,
        pitch,
        distance: 3.0,
    }
}

fn camera_of(pose: CameraPose) -> Camera {
    Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)
        .expect("a fixed pose is a valid camera")
}

/// The screen x of `point` seen from `pose`.
fn screen_x(pose: CameraPose, point: Vec3) -> f32 {
    project_point(&camera_of(pose), point, SIZE.0, SIZE.1)
        .expect("the point of the unit sphere is in front of the camera")
        .0
}

/// The point of the unit sphere that faces the camera of `pose`: the one nearest to it.
fn facing_point(pose: CameraPose) -> Vec3 {
    let camera = camera_of(pose);
    let mut best: Option<(f32, Vec3)> = None;
    for step_a in 0..72 {
        for step_b in 1..36 {
            let azimuth = step_a as f32 * std::f32::consts::TAU / 72.0;
            let polar = step_b as f32 * std::f32::consts::PI / 36.0;
            let point = Vec3::new(
                polar.sin() * azimuth.cos(),
                polar.cos(),
                polar.sin() * azimuth.sin(),
            );
            if let Some((_, _, depth)) = project_point(&camera, point, SIZE.0, SIZE.1)
                && best.is_none_or(|(nearest, _)| depth < nearest)
            {
                best = Some((depth, point));
            }
        }
    }
    best.expect("some point of the sphere is in front of the camera")
        .1
}

/// A drag of +20 px to the right moves the front of the stone to the right on screen, at a
/// pitch short of the pole and past it (upside down). Taking the sign from the press and
/// the yaw step are pinned by their own tests; this one fixes the CONVENTION against the
/// projection, so a flipped sign cannot be pinned as it is.
///
/// Fails when the horizontal sign of `OrbitDrag::step` is flipped, upright or upside down.
#[test]
fn a_drag_to_the_right_moves_the_front_of_the_stone_to_the_right() {
    for pitch in [0.5_f32, 2.5] {
        let before = pose(pitch);
        let point = facing_point(before);
        let after = OrbitDrag::begin(before).step(before, 20.0, 0.0);
        assert!(
            screen_x(after, point) > screen_x(before, point),
            "pitch {pitch}: the front followed the hand to the left"
        );
    }
}

/// The same wheel step is the same fraction of the distance for a small stone and a large
/// one (not a fixed length).
///
/// Fails when the step becomes a length in model units.
#[test]
fn a_wheel_step_is_the_same_fraction_of_the_distance_for_small_and_large_stones() {
    let mut fractions = Vec::new();
    for radius in [0.4_f64, 7.0] {
        let (min, max) = orbit_distance_bounds_in(radius, FreeBand::FULL);
        let distance = (min * max).sqrt();
        let moved = zoom_step(distance, 20.0, radius, FreeBand::FULL);
        fractions.push((distance - moved) / distance);
    }
    assert!(fractions[0] > 0.0, "scrolling up moves closer");
    assert!(
        (fractions[0] - fractions[1]).abs() < 1e-5,
        "the fraction differs with the stone: {fractions:?}"
    );
}
