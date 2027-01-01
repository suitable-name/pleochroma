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

use glam::DVec3;
use pleochroma::{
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

/// What the fan needs to know of a stone, in model units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StoneExtent {
    /// The girdle half-width.
    pub(super) half_width: f32,
    /// The radius of the sphere around the model origin that holds every vertex; zero when
    /// the design does not measure.
    pub(super) radius: f32,
}

impl StoneExtent {
    /// The extent of a design that did not measure.
    pub(super) const UNMEASURED: Self = Self {
        half_width: FALLBACK_HALF_WIDTH,
        radius: 0.0,
    };
}

thread_local! {
    /// The last design measured on this thread, as `(hash_planes, plane_count, extent)`.
    ///
    /// Measuring enumerates every plane triple, far more expensive than one evaluation,
    /// while a sweep evaluates the same design hundreds of times in a row. The extent
    /// is a pure function of the planes, so reusing it changes no result. The plane count
    /// corroborates the hash, mirroring the CPU fan's cache: a hash collision between designs
    /// with different plane counts must not reuse the wrong extent.
    static LAST_MEASURED: Cell<Option<(u64, usize, StoneExtent)>> = const { Cell::new(None) };
}

/// The extent of `planes`: [`StoneExtent::UNMEASURED`] when the design does not measure.
fn stone_extent(planes: &[GpuFacetPlane]) -> StoneExtent {
    let key = (hash_planes(planes), planes.len());
    let cached = LAST_MEASURED
        .with(Cell::get)
        .filter(|&(hash, count, _)| (hash, count) == key);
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
        .map_or(StoneExtent::UNMEASURED, |(metrics, vertices)| StoneExtent {
            half_width: (metrics.width_axis * 0.5) as f32,
            radius: vertices.iter().map(|v| v.length()).fold(0.0, f64::max) as f32,
        });
    LAST_MEASURED.with(|slot| slot.set(Some((key.0, key.1, extent))));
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
    measured: bool,
}

impl FanGeometry {
    /// The fan for a stone of the given girdle half-width and bounding radius.
    pub(super) fn from_extent(extent: StoneExtent) -> Self {
        let girdle_standoff = STANDOFF_HALF_WIDTHS * extent.half_width;
        Self {
            girdle_standoff,
            standoff: girdle_standoff.max(BOUNDING_MARGIN * extent.radius),
            lateral: OUTLINE_COVERAGE * extent.half_width / GRID_DISC_RADIUS_SQ.sqrt(),
            measured: extent.radius > 0.0,
        }
    }

    /// The fan for a stone with the given facet planes.
    pub(super) fn for_planes(planes: &[GpuFacetPlane]) -> Self {
        Self::from_extent(stone_extent(planes))
    }

    pub(super) fn is_finite(self) -> bool {
        let half_width = self.half_width();
        let limit = f32::MAX.sqrt() / 8.0;
        half_width > 0.0
            && self.standoff > 0.0
            && self.standoff < limit
            && self.lateral > 0.0
            && self.lateral < limit
            && super::tone::MAX_PATH_HALF_WIDTHS * half_width / super::tone::PATH_BINS as f32 > 0.0
    }

    pub(super) const fn is_measured(self) -> bool {
        self.measured
    }

    pub(super) const fn cuda_parameters(self) -> (f32, f32) {
        (self.standoff, self.lateral)
    }

    /// The measured girdle half-width in model units, the length scale the face-up tone's
    /// path histogram is laid out in.
    pub(super) fn half_width(self) -> f32 {
        self.girdle_standoff / STANDOFF_HALF_WIDTHS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    /// An axis-aligned box with the given half extents, as outward-facing planes.
    fn box_planes(hx: f32, hy: f32, hz: f32) -> Vec<GpuFacetPlane> {
        vec![
            GpuFacetPlane::try_new(Vec3::X, -hx).expect("valid box plane"),
            GpuFacetPlane::try_new(Vec3::NEG_X, -hx).expect("valid box plane"),
            GpuFacetPlane::try_new(Vec3::Y, -hy).expect("valid box plane"),
            GpuFacetPlane::try_new(Vec3::NEG_Y, -hy).expect("valid box plane"),
            GpuFacetPlane::try_new(Vec3::Z, -hz).expect("valid box plane"),
            GpuFacetPlane::try_new(Vec3::NEG_Z, -hz).expect("valid box plane"),
        ]
    }

    #[test]
    fn a_long_stone_starts_its_rays_outside_the_bounding_sphere() {
        let planes = box_planes(4.0, 1.0, 1.0);
        let radius = (4.0_f32 * 4.0 + 1.0 + 1.0).sqrt();
        let fan = FanGeometry::for_planes(&planes);
        assert!(fan.cuda_parameters().0 > radius);
        assert!(fan.cuda_parameters().0 > STANDOFF_HALF_WIDTHS * fan.half_width());
    }

    #[test]
    fn a_stone_of_ordinary_proportions_keeps_the_girdle_stand_off() {
        let planes = box_planes(1.0, 1.0, 1.0);
        let fan = FanGeometry::for_planes(&planes);
        assert_eq!(fan.cuda_parameters().0.to_bits(), 2.5_f32.to_bits());
        assert_eq!(fan.half_width().to_bits(), 1.0_f32.to_bits());
    }

    #[test]
    fn the_stand_off_is_the_larger_of_the_girdle_and_the_bounding_sphere() {
        let extent = StoneExtent {
            half_width: 2.0,
            radius: 9.0,
        };
        let fan = FanGeometry::from_extent(extent);
        assert_eq!(
            fan.cuda_parameters().0.to_bits(),
            (1.01_f32 * 9.0).to_bits()
        );
        let narrow = FanGeometry::from_extent(StoneExtent {
            half_width: 2.0,
            radius: 1.0,
        });
        assert_eq!(narrow.cuda_parameters().0.to_bits(), 5.0_f32.to_bits());
        assert_eq!(
            FanGeometry::from_extent(StoneExtent::UNMEASURED)
                .cuda_parameters()
                .0
                .to_bits(),
            2.5_f32.to_bits()
        );
    }
}
