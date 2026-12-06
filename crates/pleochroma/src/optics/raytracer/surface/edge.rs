//! Abraded edges: a band of ground surface along every facet edge.
//!
//! In a band of width `width` (model units, measured along the facet) around every edge the
//! surface is Ground with roughness `alpha`. The band is found with a nearest-plane search: for a
//! convex polyhedron, a facet's edges are exactly where another half-space boundary comes within
//! reach, and the distance to that edge along the facet is the distance to the plane divided by
//! the sine of the angle between the two normals.
//!
//! The optional TIS boost dulls the polish next to the band. It raises the roughness of a
//! polished (or ideal) facet to `halo_rq_nm` at the band's rim and lets it fall to nothing over
//! one more band width, so the total integrated scatter grows toward the edge.

use glam::Vec3;

use crate::geometry::plane::GpuFacetPlane;

/// The abraded-edge setting of a render.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeAbrasion {
    /// The width of the band in model units; `0` switches the band off.
    pub width: f32,
    /// The GGX roughness of the band.
    pub alpha: f32,
    /// The TIS boost: the RMS roughness in nanometres the polish next to the band is raised to at
    /// the band's rim; `0` switches the boost off.
    pub halo_rq_nm: f32,
}

impl EdgeAbrasion {
    /// No abrasion.
    pub const NONE: Self = Self {
        width: 0.0,
        alpha: 0.0,
        halo_rq_nm: 0.0,
    };

    /// `true` when the ground band exists.
    #[must_use]
    pub fn ground_active(&self) -> bool {
        self.width > 0.0 && self.alpha > 0.0
    }

    /// `true` when the TIS boost exists.
    #[must_use]
    pub fn boost_active(&self) -> bool {
        self.width > 0.0 && self.halo_rq_nm > 0.0
    }

    /// `true` when the abrasion changes anything at all.
    #[must_use]
    pub fn active(&self) -> bool {
        self.ground_active() || self.boost_active()
    }

    /// The roughness floor (nm Rq) of a polish at `distance` from the nearest edge
    /// ([`edge_distance`]):
    /// `halo_rq_nm` up to the band's width, falling linearly to `0` over one more width.
    #[must_use]
    pub fn wear_rq_nm(&self, distance: f32) -> f32 {
        if !self.boost_active() {
            return 0.0;
        }
        let t = ((distance - self.width) / self.width).clamp(0.0, 1.0);
        self.halo_rq_nm * (1.0 - t)
    }
}

/// The smallest `sin` of the angle between two facet normals that [`along_facet_distance`]
/// divides by: facets closer to parallel than this have no edge within reach.
const MIN_EDGE_SIN: f32 = 1e-3;

/// The distance from `point` on the facet with normal `facet_normal` to the line where that
/// facet meets `plane`, measured along the facet: the signed distance to `plane`, negated as in
/// `shading_normal_near_edge`, divided by the sine of the angle between the two normals.
fn along_facet_distance(facet_normal: Option<Vec3>, plane: &GpuFacetPlane, point: Vec3) -> f32 {
    let normal = Vec3::from_array(plane.normal);
    let to_plane = -(plane.d + normal.dot(point));
    let Some(facet_normal) = facet_normal else {
        return to_plane;
    };
    let cos = facet_normal.dot(normal);
    let sin = cos.mul_add(-cos, 1.0).max(0.0).sqrt().max(MIN_EDGE_SIN);
    to_plane / sin
}

/// The normal of facet `facet_idx`, when it names a plane.
fn facet_normal(planes: &[GpuFacetPlane], facet_idx: usize) -> Option<Vec3> {
    planes
        .get(facet_idx)
        .map(|plane| Vec3::from_array(plane.normal))
}

/// The signed distance of `point` on facet `facet_idx` to the nearest OTHER facet's edge,
/// measured along the facet.
///
/// Negated so that it is zero at a shared edge and positive inside the stone (the convention of
/// `shading_normal_near_edge`). `f32::INFINITY` for a stone with one plane. Planar stones only.
#[must_use]
pub fn edge_distance(planes: &[GpuFacetPlane], point: Vec3, facet_idx: usize) -> f32 {
    let own = facet_normal(planes, facet_idx);
    planes
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != facet_idx)
        .map(|(_, plane)| along_facet_distance(own, plane, point))
        .fold(f32::INFINITY, f32::min)
}

/// Whether `point` on facet `facet_idx` lies within `width` of another facet's edge, measured
/// along the facet, that is, in the band along an edge. Planar stones only.
#[must_use]
pub fn in_edge_band(planes: &[GpuFacetPlane], point: Vec3, facet_idx: usize, width: f32) -> bool {
    let own = facet_normal(planes, facet_idx);
    planes
        .iter()
        .enumerate()
        .any(|(i, plane)| i != facet_idx && along_facet_distance(own, plane, point) < width)
}

/// The ground band as the next-event estimators see it: the planes and the width, so a shadow
/// ray's exit point can be tested against the band the bounce loop would test it against.
#[derive(Clone, Copy)]
pub(crate) struct EdgeBand<'a> {
    pub(crate) planes: &'a [GpuFacetPlane],
    pub(crate) width: f32,
}

impl<'a> EdgeBand<'a> {
    /// The band of a planar stone's abrasion, or `None` when there is no ground band (or tools,
    /// which the band does not cover).
    pub(crate) fn of(
        abrasion: &EdgeAbrasion,
        planes: &'a [GpuFacetPlane],
        has_tools: bool,
    ) -> Option<Self> {
        (abrasion.ground_active() && !has_tools).then_some(Self {
            planes,
            width: abrasion.width,
        })
    }

    /// Whether `point` on facet `facet_idx` is inside the band.
    pub(crate) fn contains(&self, point: Vec3, facet_idx: usize) -> bool {
        in_edge_band(self.planes, point, facet_idx, self.width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plane closer to parallel than [`MIN_EDGE_SIN`] has no edge within reach: its distance is
    /// divided by the clamp, not by a sine near zero.
    #[test]
    fn a_near_parallel_plane_is_far_away_not_infinitely_close() {
        let top = Vec3::new(0.0, 0.0, 0.5);
        // Exactly parallel, 0.1 above the point: the sine is 0 and the clamp divides.
        let parallel = [
            GpuFacetPlane::new(Vec3::Z, -0.5),
            GpuFacetPlane::new(Vec3::Z, -0.6),
        ];
        let distance = edge_distance(&parallel, top, 0);
        assert!(
            (distance - 0.1 / MIN_EDGE_SIN).abs() < 1e-2,
            "parallel: {distance}"
        );
        assert!(!in_edge_band(&parallel, top, 0, 1.0));
        // Tilted by a sine of 8.7e-4, still under the clamp: the same distance.
        let tilted = [
            GpuFacetPlane::new(Vec3::Z, -0.5),
            GpuFacetPlane::new(Vec3::new(8.7e-4, 0.0, 1.0), -0.6),
        ];
        let distance = edge_distance(&tilted, top, 0);
        assert!(
            (distance - 0.1 / MIN_EDGE_SIN).abs() < 1e-2,
            "tilted: {distance}"
        );
        assert!(!in_edge_band(&tilted, top, 0, 1.0));
    }

    /// A facet that faces away from this one (antiparallel normals, as the two faces of a slab)
    /// has sine zero as well: it is far, whatever its offset, and never puts a point in a band.
    #[test]
    fn an_antiparallel_facet_never_puts_a_point_in_the_band() {
        let slab = [
            GpuFacetPlane::new(Vec3::Z, -0.5),
            GpuFacetPlane::new(Vec3::NEG_Z, -0.5),
        ];
        let top = Vec3::new(0.0, 0.0, 0.5);
        // One unit through the slab, divided by the clamp.
        let distance = edge_distance(&slab, top, 0);
        assert!(
            (distance - 1.0 / MIN_EDGE_SIN).abs() < 1.0,
            "antiparallel: {distance}"
        );
        assert!(!in_edge_band(&slab, top, 0, 10.0));
        let band = EdgeBand::of(
            &EdgeAbrasion {
                width: 10.0,
                alpha: 0.3,
                halo_rq_nm: 0.0,
            },
            &slab,
            false,
        )
        .expect("a ground band without tools");
        assert!(!band.contains(top, 0));
    }
}
