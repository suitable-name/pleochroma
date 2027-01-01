//! The Crystal Axis line in the planner's view: its geometry over the rough, and the ray
//! test that picks the point of the rough under the pointer.
//!
//! The axis line runs through the rough's centre along the crystal direction and reaches past
//! its corners at both ends ([`axis_ends`]). [`first_hit`] is where a ray first enters a
//! convex solid of half-spaces and the outward normal of the plane it enters through. A front
//! end draws the line and turns the axis; this module holds the pure geometry.

use glam::DVec3;
use pleochroma_cut_core::{crystal_axis::CrystalOrientation, rough_plan::RoughBase};

/// How far the axis line runs on each side of the centre, as a fraction of the rough's diagonal.
const AXIS_HALF_LENGTH: f64 = 0.6;

/// The two ends of the axis line of `orientation` in the rough frame, the upper one first.
///
/// The line runs through the rough's centre and reaches past its corners at both ends.
#[must_use]
pub fn axis_ends(base: &RoughBase, orientation: &CrystalOrientation) -> (DVec3, DVec3) {
    let half = DVec3::from_array(base.bounding_box_extents()).length() * AXIS_HALF_LENGTH;
    let centre = base.bounding_box_centre();
    let direction = orientation.axis.direction();
    (centre + direction * half, centre - direction * half)
}

/// Where a ray `origin + t * dir` first enters the convex solid `planes`.
///
/// Returns the distance `t` of the entry and the outward normal of the plane it enters
/// through. `None` when the ray misses the solid or leaves it behind the origin.
#[must_use]
pub fn first_hit(planes: &[(DVec3, f64)], origin: DVec3, dir: DVec3) -> Option<(f64, DVec3)> {
    let mut enter = f64::NEG_INFINITY;
    let mut exit = f64::INFINITY;
    let mut normal = None;
    for &(n, d) in planes {
        let slope = n.dot(dir);
        let room = d - n.dot(origin);
        if slope.abs() < 1e-12 {
            // Parallel to the plane: outside it, the ray never gets in.
            if room < 0.0 {
                return None;
            }
            continue;
        }
        let t = room / slope;
        if slope < 0.0 {
            if t > enter {
                enter = t;
                normal = Some(n);
            }
        } else if t < exit {
            exit = t;
        }
    }
    (enter <= exit && exit >= 0.0)
        .then_some(normal)
        .flatten()
        .map(|n| (enter, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_box() -> Vec<(DVec3, f64)> {
        vec![
            (DVec3::X, 1.0),
            (DVec3::NEG_X, 1.0),
            (DVec3::Y, 1.0),
            (DVec3::NEG_Y, 1.0),
            (DVec3::Z, 1.0),
            (DVec3::NEG_Z, 1.0),
        ]
    }

    #[test]
    fn a_ray_enters_a_box_through_the_face_it_meets_first() {
        let (t, normal) =
            first_hit(&unit_box(), DVec3::new(5.0, 0.2, 0.3), DVec3::NEG_X).expect("a hit");
        assert!((t - 4.0).abs() < 1e-12);
        assert_eq!(normal, DVec3::X);
        let (t, normal) =
            first_hit(&unit_box(), DVec3::new(0.0, 7.0, 0.0), DVec3::NEG_Y).expect("a hit");
        assert!((t - 6.0).abs() < 1e-12);
        assert_eq!(normal, DVec3::Y);
    }

    #[test]
    fn a_ray_that_misses_the_box_or_points_away_hits_nothing() {
        assert!(first_hit(&unit_box(), DVec3::new(5.0, 3.0, 0.0), DVec3::NEG_X).is_none());
        assert!(first_hit(&unit_box(), DVec3::new(5.0, 0.0, 0.0), DVec3::X).is_none());
        // Parallel to a face and outside it.
        assert!(first_hit(&unit_box(), DVec3::new(5.0, 2.0, 0.0), DVec3::NEG_X).is_none());
    }

    #[test]
    fn a_slanted_ray_enters_through_the_face_it_reaches_first() {
        let origin = DVec3::new(4.0, 0.5, 0.5);
        let dir = DVec3::new(-1.0, -0.05, 0.0).normalize();
        let (t, normal) = first_hit(&unit_box(), origin, dir).expect("a hit");
        assert_eq!(normal, DVec3::X);
        let point = origin + dir * t;
        assert!((point.x - 1.0).abs() < 1e-9, "{point:?}");
    }

    #[test]
    fn the_axis_runs_through_the_centre_of_the_rough_along_its_direction() {
        let base = RoughBase::Block {
            x_mm: 10.0,
            y_mm: 6.0,
            z_mm: 8.0,
        };
        let orientation = CrystalOrientation::from_angles(90.0, 0.0, None);
        let (tip, tail) = axis_ends(&base, &orientation);
        let centre = base.bounding_box_centre();
        assert!(((tip + tail) / 2.0 - centre).length() < 1e-9);
        assert!((tip - tail).normalize().dot(DVec3::X).abs() > 1.0 - 1e-9);
        // 0.6 of the full diagonal each side.
        let diagonal = DVec3::new(10.0, 6.0, 8.0).length();
        assert!(diagonal.mul_add(-1.2, (tip - tail).length()).abs() < 1e-9);
    }
}
