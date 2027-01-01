//! The tolerance and the stability test of the planar edge-rounding comparison.

use glam::Vec3;

use super::ROUNDING_RADIUS;
use crate::geometry::GpuFacetPlane;

/// The rounding error of one signed plane distance `-(d + n . p)` on the GPU, against the CPU:
/// 8 times `f32::EPSILON`. Distances here are at most the rounding radius plus the stone's size
/// (about 1), the plane test is one dot product of three products and `d`, and the GPU may
/// contract those into FMAs, so a few `EPSILON` of a unit-size sum bound it.
pub(super) const DISTANCE_ROUNDING: f32 = 8.0 * f32::EPSILON;

/// Absolute tolerance per component of the planar edge rounding against the CPU's
/// `shading_normal_near_edge`.
///
/// Derivation: the normal is `normalize(lerp(n, bisector, smooth_t))` with
/// `t = 1 - distance / radius` and `smooth_t = t * t * (3 - 2 t)`. The slope of the smoothstep
/// is at most 1.5, so a distance error of [`DISTANCE_ROUNDING`] moves `smooth_t` by at most
/// `1.5 / radius * DISTANCE_ROUNDING`, and a component of the unit blend by no more than that.
/// With a radius of 0.04 this is about 3.6e-5.
pub(super) const PLANAR_ROUNDING_TOLERANCE: f32 = 1.5 / ROUNDING_RADIUS * DISTANCE_ROUNDING;

/// Whether the plane the planar rounding picks as the nearest neighbour of a hit on `facet` at
/// `point` is the same on the CPU and the GPU.
///
/// It takes the two smallest signed distances over the planes other than `facet`. The choice is
/// stable when the nearest plane is out of reach of the rounding (`>= ROUNDING_RADIUS +
/// DISTANCE_ROUNDING`, no plane is chosen) or when the second plane is farther than the nearest
/// by more than `2 * DISTANCE_ROUNDING` (the order cannot flip). A point near two edges at once
/// (a point on the bisector of two neighbour planes near a vertex) is not stable: either
/// implementation may blend toward a different plane, and the two answers differ by far more
/// than [`PLANAR_ROUNDING_TOLERANCE`].
pub(super) fn nearest_plane_is_stable(planes: &[GpuFacetPlane], point: Vec3, facet: usize) -> bool {
    let (mut nearest, mut second) = (f32::INFINITY, f32::INFINITY);
    for (i, plane) in planes.iter().enumerate() {
        if i == facet {
            continue;
        }
        let dist = -(plane.d + Vec3::from_array(plane.normal).dot(point));
        if dist < nearest {
            second = nearest;
            nearest = dist;
        } else if dist < second {
            second = dist;
        }
    }
    nearest >= ROUNDING_RADIUS + DISTANCE_ROUNDING || second - nearest > 2.0 * DISTANCE_ROUNDING
}
