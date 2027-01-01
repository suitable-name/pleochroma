//! Hinge points: where a tier's facet touches the girdle, and the mast that keeps it there.
//!
//! Changing a facet's angle while leaving its mast alone tilts the plane about the
//! stone's centre line, so the facet swings away from the girdle: a steeper crown drops
//! its girdle edge, a steeper pavilion lifts its own, and the girdle band between them
//! can shrink to nothing. A cutter re-cutting a facet at a new angle does the opposite:
//! the facet is tilted about the edge where it meets the girdle, and that edge stays put.
//!
//! This module supplies the geometry for that:
//!
//! - [`tier_hinges`] finds, for every flat crown or pavilion tier, the pivot point on the
//!   girdle side of the tier's first live facet in the SOLVED stone. The girdle OUTLINE is
//!   the contract: for a facet that touches the girdle walls
//!   at the ring's maximal radius, the centroid of those outline vertices, so the
//!   junctions the meet-preservation gate holds stay where they are; for a facet whose
//!   wall vertices are all inside the maximal radius, its extreme wall vertex (the highest
//!   one for a crown facet, the lowest for a pavilion facet); for any other facet, its
//!   vertex nearest the girdle (the midpoint of the edge when two vertices tie).
//! - [`mast_through`] gives the mast of the plane with a new angle that passes through
//!   such a point, using the same plane convention as
//!   `StandardGemCuts::from_asc_schedule`: normal `(sin t cos p, +-cos t, sin t sin p)`
//!   (plus for crown, minus for pavilion), plane `n . x = |mast|`.
//!
//! Only the point's distance from the centre line and its height matter: the plane
//! family with a fixed azimuth `p` and a changing `t` that passes through a point turns
//! about the horizontal line through that point, tangent to the girdle. Sliding the point
//! along that line changes nothing.
//!
//! The azimuth is read from the solved plane's own normal, not recomputed from the
//! index list, so a gear index offset and a cheater offset are already in it.
//!
//! Also here: [`tier_plane_ranges`] and [`solid_facets_in`], which say which planes belong
//! to which tier and which of them reach the solid's surface. Retarget's validity checks
//! use them to tell a facet that survived from one that vanished.

use super::{
    AlignedMasts, Design, girdle_band::corner_resolution, is_girdle_angle, is_horizontal_angle,
};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    plane::tier_is_crown_side,
    stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh},
};
use pleochroma_formats::asc::{AscLineEnding, AscSchedule, AscTier};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

/// A plane whose normal has a vertical component this small is a girdle wall.
const WALL_NORMAL_Y_EPS: f64 = 1e-6;

/// Which side of the girdle a facet plane faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FacetSide {
    /// The normal points up (positive angle, or the table).
    Crown,
    /// The normal points down (negative angle, or the culet).
    Pavilion,
}

impl FacetSide {
    /// The side a tier at `angle_deg` is on, by the one rule every plane builder shares
    /// (`pleochroma::geometry::plane::tier_is_crown_side`).
    #[must_use]
    pub const fn of_angle_deg(angle_deg: f64) -> Self {
        if tier_is_crown_side(angle_deg) {
            Self::Crown
        } else {
            Self::Pavilion
        }
    }
}

/// The pivot of one tier's facet on the girdle side, in the solved stone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TierHinge {
    /// The pivot point of the tier's first live facet (see the module docs for the rule).
    pub point: DVec3,
    /// The facet's azimuth, radians: the direction of its normal's horizontal part.
    pub azimuth_rad: f64,
    /// Which side of the girdle the facet is on.
    pub side: FacetSide,
    /// `true` when the facet has a whole edge on a girdle wall (two or more wall vertices):
    /// it is one of the facets that bound the girdle band, so it depends on no other facet
    /// for its position. A facet that only touches the wall at a point, or not at all,
    /// sits between those and the table or culet.
    pub wall_edge: bool,
}

/// The mast of the plane with slope `angle_deg` (magnitude; the side comes from `side`) and
/// azimuth `azimuth_rad` that passes through `hinge`.
///
/// The plane is `n . x = mast` with `n = (sin t cos p, +-cos t, sin t sin p)`, plus for
/// [`FacetSide::Crown`] and minus for [`FacetSide::Pavilion`] -- the convention
/// `StandardGemCuts::from_asc_schedule` builds its planes with. The result is the plane
/// offset, which is negative only when `hinge` lies on the far side of the stone's centre;
/// a caller that stores it as a mast should refuse such a value.
#[must_use]
pub fn mast_through(angle_deg: f64, azimuth_rad: f64, side: FacetSide, hinge: DVec3) -> f64 {
    let (sin_t, cos_t) = angle_deg.abs().to_radians().sin_cos();
    let (sin_p, cos_p) = azimuth_rad.sin_cos();
    let vertical = match side {
        FacetSide::Crown => cos_t,
        FacetSide::Pavilion => -cos_t,
    };
    let radial = cos_p.mul_add(hinge.x, sin_p * hinge.z);
    sin_t.mul_add(radial, vertical * hinge.y)
}

/// The planes each tier contributes, as index ranges into [`Design::planes_from_solved`]'s
/// combined list (the preform's planes come first, so the first range starts after them).
///
/// A tier whose plane duplicated an earlier tier's contributes fewer planes than it has
/// indices, so the ranges are the authoritative count, not `indices.len()`.
///
/// The ranges depend on the design's gear index offset: it turns every plane's azimuth in
/// `f32`, and a duplicate test at the edge of its tolerance can fall either way once the
/// planes are rounded differently. So the schedule here carries the design's own index
/// offset, the one [`Design::planes_from_solved`] builds its planes with, and the ranges are
/// the same planes' counts, not those of a stone with index offset `0`.
///
/// The ranges are the counts of the planes [`Design::planes_with_provenance`] names, so they
/// follow its dedup (which runs on the planes as drawn, cheater turns included).
#[must_use]
pub fn tier_plane_ranges_aligned(design: &Design, masts: &AlignedMasts<'_>) -> Vec<Range<usize>> {
    let schedule = bare_schedule(design, masts.as_slice());
    let boundaries = design.turned_tier_plane_boundaries(&schedule);
    let preform_len = design.preform.plane_count();
    let mut start = 0;
    boundaries
        .iter()
        .map(|&end| {
            let range = preform_len + start..preform_len + end;
            start = end;
            range
        })
        .collect()
}

/// [`tier_plane_ranges_aligned`] for a mast list the caller has not proven aligned.
///
/// For tests and the `pleochroma-ai` crate only: production code builds an [`AlignedMasts`]
/// ([`AlignedMasts::try_new`]) and reports a mismatch through its own error path.
///
/// # Panics
///
/// Same alignment contract as [`Design::planes_from_solved`]: `solved` must have one entry
/// per tier.
#[must_use]
pub fn tier_plane_ranges(design: &Design, solved: &[SolvedTier]) -> Vec<Range<usize>> {
    let masts = AlignedMasts::try_new(design, solved).unwrap_or_else(|e| {
        panic!(
            "tier_plane_ranges: `solved` ({} masts) is not aligned with this design's current \
             {} tier(s)",
            e.got_tiers, e.expected_tiers
        )
    });
    tier_plane_ranges_aligned(design, &masts)
}

/// The schedule [`tier_plane_ranges`] counts planes from. Only the angle, mast and indices of a
/// tier decide which planes are duplicates of an earlier tier's, so it carries nothing else: no
/// names, notes, headers or material lookup (it is not a build of the full schedule).
pub(crate) fn bare_schedule(design: &Design, solved: &[SolvedTier]) -> AscSchedule {
    AscSchedule {
        gemcad_version: String::new(),
        gear_teeth: design.meta.gear_teeth,
        gear_index_offset: design.meta.gear_index_offset,
        symmetry_order: design.meta.symmetry_order,
        mirror: design.meta.mirror,
        refractive_index: design.meta.refractive_index,
        headers: Vec::new(),
        footnotes: Vec::new(),
        tiers: design
            .tiers
            .iter()
            .zip(solved)
            .map(|(tier, solved)| {
                AscTier::new(tier.angle_deg, solved.mast, "", tier.indices.clone())
            })
            .collect(),
        warnings: Vec::new(),
        line_ending: AscLineEnding::default(),
    }
}

/// The set of plane indices whose face reaches the surface of `mesh`.
fn live_planes(mesh: &SolidMesh) -> BTreeSet<usize> {
    mesh.rings
        .iter()
        .filter(|(_, ring)| ring.len() >= 3)
        .map(|&(plane, _)| plane)
        .collect()
}

/// The vertex of `points` with the extreme height (the highest when `highest`, else the
/// lowest). Vertices whose heights differ by no more than `resolution` (the stone's
/// [`corner_resolution`]) are tied and are combined into the midpoint of their bounding
/// box, which is the midpoint of the edge when two vertices are tied and the vertex itself
/// when one is.
fn extreme_point(points: &[DVec3], highest: bool, resolution: f64) -> Option<DVec3> {
    let key = |v: &DVec3| if highest { -v.y } else { v.y };
    let best = points.iter().map(key).fold(f64::INFINITY, f64::min);
    if !best.is_finite() {
        return None;
    }
    let (low, high) = points.iter().filter(|v| key(v) <= best + resolution).fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(lo, hi), v| (lo.min(*v), hi.max(*v)),
    );
    Some((low + high) * 0.5)
}

/// The centroid of the ring's girdle OUTLINE vertices: the wall vertices (`on_wall`) whose
/// distance from the centre line is within `resolution` of the ring's maximal radius. `None`
/// when the ring has no such vertex.
///
/// `resolution` is the length below which two points of the solved stone cannot be told apart
/// ([`corner_resolution`]: 1e-5 of the stone's largest plane offset, the finest length the
/// mesh resolves). It is relative to the stone's scale, like the mesh's own tolerances, and
/// about 30 times the measured f32 noise between the vertices of one corner (3e-7 of that
/// offset, see `girdle_band`'s module docs) and 10 times the mesh's vertex merge.
fn outline_centroid(ring: &[DVec3], on_wall: &[DVec3], resolution: f64) -> Option<DVec3> {
    let radius = |v: &DVec3| v.x.hypot(v.z);
    let max_radius = ring.iter().map(radius).fold(f64::NEG_INFINITY, f64::max);
    let outline: Vec<DVec3> = on_wall
        .iter()
        .copied()
        .filter(|v| radius(v) >= max_radius - resolution)
        .collect();
    if outline.is_empty() {
        return None;
    }
    let count = outline.len() as f64;
    Some(outline.iter().copied().sum::<DVec3>() / count)
}

/// The pivot of a facet ring.
///
/// The girdle OUTLINE is the contract: the junctions at the stone's maximal radius, and their
/// height, are what the meet-preservation gate holds, so the hinge keeps them. A ring with wall
/// vertices at the ring's maximal radius (the outline corners of its girdle edge) pivots at the
/// centroid of those vertices: a convex combination, so it lies on the facet plane, and for a
/// symmetric facet it is a horizontal pair or a single corner, so the turned plane keeps the
/// outline exactly.
///
/// A ring with wall vertices but none at its maximal radius pivots at its extreme wall
/// vertex: the highest for a crown facet, the lowest for a pavilion facet. A ring that
/// touches no wall pivots at its vertex nearest the girdle: the lowest for a crown facet,
/// the highest for a pavilion facet.
///
/// The flag says whether the ring has a whole edge on a wall (two or more wall vertices).
///
/// `resolution` is the stone's [`corner_resolution`]: the tolerance for "on a wall", for "at
/// the maximal radius" and for two vertices of one height.
fn hinge_of_ring(
    ring: &[DVec3],
    side: FacetSide,
    walls: &[(DVec3, f64)],
    resolution: f64,
) -> Option<(DVec3, bool)> {
    let on_wall: Vec<DVec3> = ring
        .iter()
        .copied()
        .filter(|vertex| {
            walls
                .iter()
                .any(|&(normal, offset)| (normal.dot(*vertex) - offset).abs() <= resolution)
        })
        .collect();
    if on_wall.is_empty() {
        return extreme_point(ring, side == FacetSide::Pavilion, resolution)
            .map(|point| (point, false));
    }
    let point = outline_centroid(ring, &on_wall, resolution)
        .or_else(|| extreme_point(&on_wall, side == FacetSide::Crown, resolution))?;
    Some((point, on_wall.len() >= 2))
}

/// [`tier_hinges`] over planes and a mesh the caller has already built (`planes` from
/// [`Design::planes_from_aligned`], `mesh` from `build_solid_mesh(planes)`).
///
/// Maps a tier's position in [`Design::tiers`] to its hinge. Left out: horizontal tiers
/// (the table and the culet have no girdle corners to hinge on), girdle tiers, and any tier
/// none of whose facets reach the surface.
#[must_use]
pub fn tier_hinges_in(
    design: &Design,
    masts: &AlignedMasts<'_>,
    planes: &[(DVec3, f64)],
    mesh: &SolidMesh,
) -> BTreeMap<usize, TierHinge> {
    let ranges = tier_plane_ranges_aligned(design, masts);
    let rings: BTreeMap<usize, &Vec<DVec3>> = mesh
        .rings
        .iter()
        .filter(|(_, ring)| ring.len() >= 3)
        .map(|(plane, ring)| (*plane, ring))
        .collect();
    let walls: Vec<(DVec3, f64)> = planes
        .iter()
        .copied()
        .filter(|(normal, _)| normal.y.abs() <= WALL_NORMAL_Y_EPS)
        .collect();
    let resolution = corner_resolution(planes);
    let mut hinges = BTreeMap::new();
    for (tier_index, (tier, range)) in design.tiers.iter().zip(&ranges).enumerate() {
        if is_horizontal_angle(tier.angle_deg) || is_girdle_angle(tier.angle_deg) {
            continue;
        }
        let side = FacetSide::of_angle_deg(tier.angle_deg);
        let first_live = range
            .clone()
            .find_map(|plane| rings.get(&plane).map(|ring| (plane, *ring)));
        let Some((plane, ring)) = first_live else {
            continue;
        };
        let Some((point, wall_edge)) = hinge_of_ring(ring, side, &walls, resolution) else {
            continue;
        };
        let Some(&(normal, _)) = planes.get(plane) else {
            continue;
        };
        hinges.insert(
            tier_index,
            TierHinge {
                point,
                azimuth_rad: normal.z.atan2(normal.x),
                side,
                wall_edge,
            },
        );
    }
    hinges
}

/// The hinge of every flat crown or pavilion tier of the solved stone -- see
/// [`tier_hinges_in`] for what is left out.
///
/// Empty when the stone is not a closed solid, and when `solved` is not one entry per tier of
/// `design` (the masts of another design have no hinges to give).
#[must_use]
pub fn tier_hinges(design: &Design, solved: &[SolvedTier]) -> BTreeMap<usize, TierHinge> {
    AlignedMasts::try_new(design, solved).map_or_else(
        |_| BTreeMap::new(),
        |masts| tier_hinges_aligned(design, &masts),
    )
}

/// [`tier_hinges`] for masts already proven to belong to `design`: empty only when the stone
/// is not a closed solid.
#[must_use]
pub fn tier_hinges_aligned(
    design: &Design,
    masts: &AlignedMasts<'_>,
) -> BTreeMap<usize, TierHinge> {
    let planes = design.planes_from_aligned(masts);
    match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => tier_hinges_in(design, masts, &planes, &mesh),
        _ => BTreeMap::new(),
    }
}

/// [`tier_hinges`] reduced to the points: the centroid of the girdle corners (the girdle
/// outline) of each flat tier's first live facet, keyed by the tier's position in
/// [`Design::tiers`]. Empty as [`tier_hinges`] is.
#[must_use]
pub fn tier_hinge_points(design: &Design, solved: &[SolvedTier]) -> BTreeMap<usize, DVec3> {
    tier_hinges(design, solved)
        .into_iter()
        .map(|(tier, hinge)| (tier, hinge.point))
        .collect()
}

/// How many of one tier's facet planes exist and how many reach the solid's surface.
#[derive(Debug, Clone, PartialEq)]
pub struct TierFacets {
    /// The facet planes the tier contributes.
    pub total: usize,
    /// How many of them have a face on the finished solid.
    pub alive: usize,
    /// The vertical component of the first live facet's normal: positive for a plane
    /// that faces up, negative for one that faces down. `None` without a live facet.
    pub first_live_normal_y: Option<f64>,
}

/// Which facets reach the surface of a solved, closed stone.
#[derive(Debug, Clone, PartialEq)]
pub struct SolidFacets {
    /// One entry per tier, in [`Design::tiers`] order.
    pub tiers: Vec<TierFacets>,
    /// How many of the preform's own planes show a face on the solid. Zero for a stone
    /// that sits entirely inside its rough.
    pub preform_alive: usize,
}

/// Counts the live facets of every tier, from planes and a mesh the caller has already
/// built (`planes` from [`Design::planes_from_aligned`], `mesh` from `build_solid_mesh`).
#[must_use]
pub fn solid_facets_in(
    design: &Design,
    masts: &AlignedMasts<'_>,
    planes: &[(DVec3, f64)],
    mesh: &SolidMesh,
) -> SolidFacets {
    let live = live_planes(mesh);
    let preform_len = design.preform.plane_count();
    let tiers = tier_plane_ranges_aligned(design, masts)
        .into_iter()
        .map(|range| {
            let first_live = range.clone().find(|plane| live.contains(plane));
            TierFacets {
                total: range.len(),
                alive: range.filter(|plane| live.contains(plane)).count(),
                first_live_normal_y: first_live
                    .and_then(|plane| planes.get(plane))
                    .map(|&(normal, _)| normal.y),
            }
        })
        .collect();
    SolidFacets {
        tiers,
        preform_alive: live.iter().filter(|&&plane| plane < preform_len).count(),
    }
}

#[cfg(test)]
mod tests;
