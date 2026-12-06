//! Scale of the analytical ray fan: how far from the view axis the grid's rays start,
//! derived from the stone being measured.
//!
//! The 18x18 grid lives in unit coordinates `(u, v)`; [`FanGeometry`] maps a cell to a
//! ray origin in model units. The mapping is proportional to the stone's measured girdle
//! half-width, so the sampled disc reaches [`OUTLINE_COVERAGE`] of a face-up round
//! outline whatever size the design was solved at, instead of a fixed disc that stops
//! short of the crown rim on a wide stone and overshoots a small one. For an elongated
//! outline the measured width is the short axis, so the disc spans that axis and the
//! ends of the long axis stay outside it. The stand-off of the ray origins grows with the
//! stone's bounding sphere, so a long stone's rays also start outside it at every tilt.

use std::cell::Cell;

use glam::{DVec3, Vec3};

use crate::{
    geometry::{plane::GpuFacetPlane, stone_metrics::measure_solid_with_vertices},
    render_setup::hash_planes,
};

/// Squared radius, in the grid's unit coordinates, beyond which a cell is skipped.
pub(super) const GRID_DISC_RADIUS_SQ: f32 = 0.70;

/// Fraction of the girdle half-width the outermost sampled cell reaches.
const OUTLINE_COVERAGE: f32 = 0.95;

/// Distance from the stone's centre back to the plane the rays start on, in girdle
/// half-widths. Scaling it with the stone puts every ray origin outside a stone of
/// ordinary proportions; [`BOUNDING_MARGIN`] covers the elongated ones.
const STANDOFF_HALF_WIDTHS: f32 = 2.5;

/// The stand-off is at least this multiple of the radius of the sphere around the model
/// origin that holds every vertex of the solid, so a ray origin is outside the stone at
/// every tilt however long the stone is.
const BOUNDING_MARGIN: f32 = 1.01;

/// Half-width assumed when the design does not measure (an unfinished plane set).
const FALLBACK_HALF_WIDTH: f32 = 1.0;

thread_local! {
    /// The last design measured on this thread, as `(hash_planes, plane count, extent)`.
    ///
    /// Measuring enumerates every plane triple, far more expensive than one evaluation,
    /// while a sweep evaluates the same design hundreds of times in a row. The extent
    /// is a pure function of the planes, so reusing it changes no result. The plane count
    /// corroborates the hash.
    static LAST_MEASURED: Cell<Option<(u64, usize, StoneExtent)>> = const { Cell::new(None) };
}

/// What the fan needs to know of a stone, in model units.
#[derive(Clone, Copy, Debug)]
struct StoneExtent {
    /// The girdle half-width.
    half_width: f32,
    /// The radius of the sphere around the model origin that holds every vertex; zero when
    /// the design does not measure.
    radius: f32,
}

/// The extent of `planes`: [`FALLBACK_HALF_WIDTH`] and a zero radius when the design does
/// not measure.
#[expect(
    clippy::cast_possible_truncation,
    reason = "f32 is the metrics geometry precision; a stone width in model units is in the normal float range"
)]
fn stone_extent(planes: &[GpuFacetPlane]) -> StoneExtent {
    let key = hash_planes(planes);
    let cached = LAST_MEASURED
        .with(Cell::get)
        .filter(|&(hash, count, _)| hash == key && count == planes.len());
    if let Some((_, _, extent)) = cached {
        return extent;
    }
    let converted: Vec<(DVec3, f64)> = planes
        .iter()
        .map(|p| {
            (
                DVec3::new(
                    f64::from(p.normal[0]),
                    f64::from(p.normal[1]),
                    f64::from(p.normal[2]),
                ),
                -f64::from(p.d),
            )
        })
        .collect();
    let extent = measure_solid_with_vertices(&converted)
        .filter(|(metrics, _)| metrics.width_axis.is_finite() && metrics.width_axis > 0.0)
        .map_or(
            StoneExtent {
                half_width: FALLBACK_HALF_WIDTH,
                radius: 0.0,
            },
            |(metrics, vertices)| StoneExtent {
                half_width: (metrics.width_axis * 0.5) as f32,
                radius: vertices.iter().map(|v| v.length()).fold(0.0, f64::max) as f32,
            },
        );
    LAST_MEASURED.with(|slot| slot.set(Some((key, planes.len(), extent))));
    extent
}

/// Where the fan's rays start, for one stone: the view-plane offset of a unit-grid cell
/// and the stand-off of that plane from the stone's centre.
#[derive(Clone, Copy, Debug)]
pub(super) struct FanGeometry {
    /// [`STANDOFF_HALF_WIDTHS`] girdle half-widths, the length scale of the stone.
    girdle_standoff: f32,
    /// Distance of the ray-origin plane from the stone's centre, along the view axis.
    standoff: f32,
    /// Model units per unit of grid coordinate in the view plane.
    lateral: f32,
}

impl FanGeometry {
    /// The fan for a stone with the given facet planes.
    pub(super) fn for_planes(planes: &[GpuFacetPlane]) -> Self {
        let extent = stone_extent(planes);
        let girdle_standoff = STANDOFF_HALF_WIDTHS * extent.half_width;
        Self {
            girdle_standoff,
            standoff: girdle_standoff.max(BOUNDING_MARGIN * extent.radius),
            lateral: OUTLINE_COVERAGE * extent.half_width / GRID_DISC_RADIUS_SQ.sqrt(),
        }
    }

    /// The measured girdle half-width in model units, the length scale the face-up tone's
    /// path histogram is laid out in.
    pub(super) fn half_width(self) -> f32 {
        self.girdle_standoff / STANDOFF_HALF_WIDTHS
    }

    /// The ray origin for grid cell `(u, v)` (each in `[-1, 1]`) seen along the camera
    /// frame `forward`/`right`/`up`.
    pub(super) fn origin(self, forward: Vec3, right: Vec3, up: Vec3, u: f32, v: f32) -> Vec3 {
        -forward * self.standoff + (u * self.lateral) * right + (v * self.lateral) * up
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An axis-aligned box with the given half extents, as outward-facing planes.
    fn box_planes(hx: f32, hy: f32, hz: f32) -> Vec<GpuFacetPlane> {
        vec![
            GpuFacetPlane::new(Vec3::X, -hx),
            GpuFacetPlane::new(Vec3::NEG_X, -hx),
            GpuFacetPlane::new(Vec3::Y, -hy),
            GpuFacetPlane::new(Vec3::NEG_Y, -hy),
            GpuFacetPlane::new(Vec3::Z, -hz),
            GpuFacetPlane::new(Vec3::NEG_Z, -hz),
        ]
    }

    #[test]
    fn a_long_stone_starts_its_rays_outside_the_bounding_sphere() {
        let planes = box_planes(4.0, 1.0, 1.0);
        let radius = (4.0_f32 * 4.0 + 1.0 + 1.0).sqrt();
        let fan = FanGeometry::for_planes(&planes);
        // Looking along the long axis, and across it: the origin is outside either way.
        for (forward, right, up) in [
            (Vec3::X, Vec3::Z, Vec3::Y),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::Y, Vec3::X, Vec3::Z),
        ] {
            let origin = fan.origin(forward, right, up, 0.0, 0.0);
            assert!(
                origin.length() > radius,
                "origin {origin:?} is inside the sphere of radius {radius}"
            );
        }
    }

    #[test]
    fn a_stone_of_ordinary_proportions_keeps_the_girdle_stand_off() {
        let planes = box_planes(1.0, 1.0, 1.0);
        let fan = FanGeometry::for_planes(&planes);
        let origin = fan.origin(Vec3::Z, Vec3::X, Vec3::Y, 0.0, 0.0);
        assert_eq!(origin.length().to_bits(), 2.5_f32.to_bits());
        assert_eq!(fan.half_width().to_bits(), 1.0_f32.to_bits());
    }

    /// A design that does not measure (no planes) falls back to a half-width of one.
    #[test]
    fn a_design_that_does_not_measure_has_the_fallback_half_width() {
        let fan = FanGeometry::for_planes(&[]);
        assert_eq!(fan.half_width().to_bits(), FALLBACK_HALF_WIDTH.to_bits());
        assert_eq!(fan.half_width().to_bits(), 1.0_f32.to_bits());
    }

    /// The outermost cell of the disc (`u^2 + v^2 = 0.70`) starts at 0.95 girdle half-widths
    /// from the view axis, whatever the size of the stone.
    #[test]
    fn the_outermost_cell_reaches_95_percent_of_the_girdle_half_width() {
        for half_width in [1.0_f32, 2.0] {
            let planes = box_planes(half_width, half_width, half_width);
            let fan = FanGeometry::for_planes(&planes);
            let origin = fan.origin(Vec3::Z, Vec3::X, Vec3::Y, GRID_DISC_RADIUS_SQ.sqrt(), 0.0);
            let expected = OUTLINE_COVERAGE * half_width;
            assert!(
                (origin.x - expected).abs() < 1e-5 * half_width,
                "half-width {half_width}: lateral {} against {expected}",
                origin.x
            );
            assert!(origin.y.abs() < 1e-6, "{origin:?}");
        }
    }
}
