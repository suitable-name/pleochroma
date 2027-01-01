//! One arrangement, including authoritative oriented face rings, shared by
//! mesh extraction and dimensional measurement.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet, hash_map::Entry},
};

use glam::DVec3;

use crate::{
    cast::f64_to_f32,
    geometry::{brep::MAX_PLANES, exact_plane::determinant_sign, predicates::WorkBudget},
};

use super::{
    binding::{BindingVertex, binding_vertices, new_budget},
    closing::{Shell, close_shell},
    face_rings::face_rings,
    mesh::FaceRing,
    pow2_scale_norm,
    types::{SolidIncompleteReason, SolidStatus},
    vertices::{TripleWalkFailure, escaping_planes_with_budget},
};

pub(super) struct Arrangement {
    pub(super) deduped: Vec<(DVec3, f64)>,
    pub(super) origin: Vec<usize>,
    pub(super) scale: f64,
    pub(super) verts: Vec<BindingVertex>,
    #[cfg(any(test, feature = "solid-build-probe"))]
    pub(super) observed: bool,
}

pub(super) enum ArrangeFailure {
    Unbounded {
        deduped: Vec<(DVec3, f64)>,
        origin: Vec<usize>,
    },
    TooFewVertices(usize),
    Incomplete(SolidIncompleteReason),
}

const fn resource_limit() -> ArrangeFailure {
    ArrangeFailure::Incomplete(SolidIncompleteReason::ResourceLimit)
}

/// The arrangement alone, without its face rings, for tests of the arrangement step.
#[cfg(test)]
pub(super) fn try_arrange(
    planes: &[(DVec3, f64)],
    preform_count: usize,
) -> Result<Arrangement, ArrangeFailure> {
    arrange_with_budget(planes, preform_count, &new_budget())
}

/// The closed shell of `planes` (see [`close_shell`]), with the failure unmapped.
pub(super) fn try_arrange_shell(
    planes: &[(DVec3, f64)],
    preform_count: usize,
) -> Result<Shell, ArrangeFailure> {
    shell_with_budget(planes, preform_count, &new_budget())
}

fn shell_with_budget(
    planes: &[(DVec3, f64)],
    preform_count: usize,
    work: &WorkBudget,
) -> Result<Shell, ArrangeFailure> {
    let arr = arrange_with_budget(planes, preform_count, work)?;
    close_shell(arr, work).map_err(ArrangeFailure::Incomplete)
}

fn arrange_with_budget(
    planes: &[(DVec3, f64)],
    preform_count: usize,
    work: &WorkBudget,
) -> Result<Arrangement, ArrangeFailure> {
    #[cfg(any(test, feature = "solid-build-probe"))]
    let observed = super::build_probe::observes(planes);
    #[cfg(any(test, feature = "solid-build-probe"))]
    if observed {
        super::build_probe::record(|counts| counts.arrangements += 1);
    }
    if planes.len() > MAX_PLANES {
        return Err(resource_limit());
    }
    let (deduped, origin, scale) = prepare_planes(planes, preform_count, work)?;
    let verts = match binding_vertices(&deduped, work) {
        Ok(verts) => verts,
        Err(TripleWalkFailure::Unbounded) => {
            return Err(ArrangeFailure::Unbounded { deduped, origin });
        }
        Err(TripleWalkFailure::Interrupted(reason)) => {
            return Err(ArrangeFailure::Incomplete(reason));
        }
    };
    if verts.len() < 4 || !publishable_positions(&verts, scale) {
        return Err(ArrangeFailure::TooFewVertices(verts.len()));
    }
    Ok(Arrangement {
        deduped,
        origin,
        scale,
        verts,
        #[cfg(any(test, feature = "solid-build-probe"))]
        observed,
    })
}

pub(super) fn publishable_positions(vertices: &[BindingVertex], scale: f64) -> bool {
    let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    for vertex in vertices {
        if !reversible_scale(vertex.v, scale) {
            return false;
        }
        lo = lo.min(vertex.v);
        hi = hi.max(vertex.v);
    }
    ((hi - lo) * scale).is_finite()
}

fn reversible_scale(point: DVec3, scale: f64) -> bool {
    point.to_array().into_iter().all(|coordinate| {
        let in_units = coordinate * scale;
        in_units.is_finite() && in_units / scale == coordinate
    })
}

type PreparedPlanes = (Vec<(DVec3, f64)>, Vec<usize>, f64);

fn prepare_planes(
    planes: &[(DVec3, f64)],
    preform_count: usize,
    work: &WorkBudget,
) -> Result<PreparedPlanes, ArrangeFailure> {
    let mut rescaled = Vec::new();
    rescaled
        .try_reserve_exact(planes.len())
        .map_err(|_| resource_limit())?;
    // Rescale each equation by a power of two, keeping the coefficients of
    // representable equations exact and the dominant normal component near 1.
    for &(n, m) in planes {
        if !n.is_finite() || n == DVec3::ZERO || !m.is_finite() {
            return Err(ArrangeFailure::TooFewVertices(0));
        }
        let divisor = pow2_scale_norm(n.abs().max_element());
        let rescaled_plane = (
            DVec3::new(n.x / divisor, n.y / divisor, n.z / divisor),
            m / divisor,
        );
        if !reversible_scale(rescaled_plane.0, divisor)
            || rescaled_plane.0 * divisor != n
            || !rescaled_plane.1.is_finite()
            || rescaled_plane.1 * divisor != m
        {
            return Err(ArrangeFailure::TooFewVertices(0));
        }
        rescaled.push(rescaled_plane);
    }
    let scale = pow2_scale_norm(super::max_abs_offset(&rescaled));
    let mut kept: Vec<(DVec3, f64)> = Vec::new();
    let mut origin: Vec<usize> = Vec::new();
    kept.try_reserve_exact(planes.len())
        .map_err(|_| resource_limit())?;
    origin
        .try_reserve_exact(planes.len())
        .map_err(|_| resource_limit())?;
    for (index, (n, m)) in rescaled.into_iter().enumerate() {
        let offset = m / scale;
        if offset * scale != m {
            return Err(ArrangeFailure::TooFewVertices(0));
        }
        let mut parallel = None;
        for (face, &(normal, prior_offset)) in kept.iter().enumerate() {
            work.charge(1).ok_or_else(resource_limit)?;
            // A tilted pair merges only where the planes coincide: a tilt moves a plane by
            // at most `slack * scale` over the stone, so offsets further apart than that are
            // two facets, one of which may bind elsewhere.
            let coincide = (offset * scale / n.length() - prior_offset * scale / normal.length())
                .abs()
                <= ROUNDED_NORMAL_SLACK * scale;
            let slack = if coincide { ROUNDED_NORMAL_SLACK } else { 0.0 };
            if let Some((a, b)) = parallel_scales(n, normal, slack) {
                parallel = Some((face, a, b, prior_offset));
                break;
            }
        }
        if let Some((face, a, b, previous)) = parallel {
            let comparison = minor_order(offset, a, previous, b);
            let prior_is_cut = origin[face] >= preform_count;
            let is_cut = index >= preform_count;
            let (incoming, existing) = (
                offset * scale / n.length(),
                previous * scale / kept[face].0.length(),
            );
            let (cut_offset, wall_offset) = if is_cut {
                (incoming, existing)
            } else {
                (existing, incoming)
            };
            let close = comparison == Ordering::Equal
                || (is_cut != prior_is_cut && rounded_cut_alias(cut_offset, wall_offset));
            if comparison == Ordering::Less {
                kept[face] = (n, offset);
            }
            if (close && is_cut && !prior_is_cut)
                || (comparison == Ordering::Less && (!close || is_cut == prior_is_cut))
            {
                origin[face] = index;
            }
        } else {
            kept.push((n, offset));
            origin.push(index);
        }
    }
    Ok((kept, origin, scale))
}

/// How far two plane directions may differ, as a difference of their minor-to-major
/// component ratios, and still be one direction: `2^-22`.
///
/// The cut pipeline builds a normal from `f32` trigonometry, so a cut that lies in an axis
/// wall is tilted by the rounding of its angle (`cos(90 degrees)` in `f32` is `-4.4e-8`),
/// at most about `1.2e-7`, while the wall's normal is exact. Facets a design keeps apart
/// differ by far more (one degree is `1.7e-2`). Without this slack a cut
/// that lies in a preform wall is a second plane, with a face of its own beside the wall's.
const ROUNDED_NORMAL_SLACK: f64 = 1.0 / 4_194_304.0;

/// The cut pipeline stores a mast as f32 while the preform keeps its f64
/// mast. Alias the cut only if both round to one `f32`; merely facing the same direction
/// with a nearby offset is insufficient.
///
/// The cut's offset arrives divided by its normal's length, which for an `f32`-normalized
/// normal is not exactly one (about `1e-8` off), so the cut is compared as the `f32` it
/// rounds to and must lie within `2^-24` of it.
fn rounded_cut_alias(cut: f64, wall: f64) -> bool {
    let (rounded_wall, rounded_cut) = (f64_to_f32(wall), f64_to_f32(cut));
    rounded_wall.is_finite()
        && (rounded_wall != 0.0 || wall == 0.0)
        && rounded_wall == rounded_cut
        && (f64::from(rounded_cut) - cut).abs() <= cut.abs() / 16_777_216.0
}

/// The scales of two planes' dominant components when their normals face one direction:
/// exactly, or within `slack` on each minor-to-major ratio.
fn parallel_scales(normal: DVec3, other: DVec3, slack: f64) -> Option<(f64, f64)> {
    if normal == other {
        return Some((1.0, 1.0));
    }
    if normal.dot(other) <= 0.0 {
        return None;
    }
    let a = normal.abs();
    let axis = if a.x >= a.y && a.x >= a.z {
        0
    } else {
        1 + usize::from(a.z > a.y)
    };
    let (left, right) = (normal[axis], other[axis]);
    if left.signum() != right.signum() || right == 0.0 {
        return None;
    }
    (0..3)
        .filter(|&i| i != axis)
        .all(|i| {
            minor_order(normal[i], left, other[i], right) == Ordering::Equal
                || (normal[i] / left - other[i] / right).abs() <= slack
        })
        .then_some((left.abs(), right.abs()))
}

/// The order of `top_left * bottom_right` relative to `bottom_left * top_right`, resolving exact ties without treating
/// small but representable angles as parallel.
fn minor_order(top_left: f64, top_right: f64, bottom_left: f64, bottom_right: f64) -> Ordering {
    if (top_left == bottom_left && top_right == bottom_right)
        || ((top_left == 0.0 || bottom_right == 0.0) && (bottom_left == 0.0 || top_right == 0.0))
    {
        return Ordering::Equal;
    }
    let main_product = top_left * bottom_right;
    let cross_product = bottom_left * top_right;
    let diff = main_product - cross_product;
    if diff.abs() > 4.0 * f64::EPSILON * (main_product.abs() + cross_product.abs()) {
        return diff.total_cmp(&0.0);
    }
    determinant_sign([
        [top_left, top_right, 0.0, 0.0],
        [bottom_left, bottom_right, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// [`try_arrange_shell`] with a failure as the status a mesh caller reports.
pub(super) fn arrange_shell(
    planes: &[(DVec3, f64)],
    preform_count: usize,
) -> Result<Shell, Box<SolidStatus>> {
    let work = new_budget();
    shell_with_budget(planes, preform_count, &work).map_err(|failure| match failure {
        ArrangeFailure::Unbounded { deduped, origin } => {
            match escaping_planes_with_budget(&deduped, |cost| {
                work.charge(cost)
                    .ok_or(SolidIncompleteReason::ResourceLimit)
            }) {
                Ok(indices) => {
                    let mut escaping: Vec<usize> = indices.into_iter().map(|i| origin[i]).collect();
                    escaping.sort_unstable();
                    escaping.dedup();
                    Box::new(SolidStatus::Unbounded { escaping })
                }
                Err(reason) => Box::new(SolidStatus::Incomplete { reason }),
            }
        }
        ArrangeFailure::TooFewVertices(vertex_count) => Box::new(SolidStatus::Degenerate {
            vertex_count,
            volume: None,
        }),
        ArrangeFailure::Incomplete(reason) => Box::new(SolidStatus::Incomplete { reason }),
    })
}

pub(super) fn try_vec<T>(size: usize) -> Result<Vec<T>, SolidIncompleteReason> {
    let mut list = Vec::new();
    list.try_reserve_exact(size)
        .map_err(|_| SolidIncompleteReason::ResourceLimit)?;
    Ok(list)
}

/// Build each nondegenerate outward ring exactly once, in plane order (see
/// [`face_rings`]: corners are chained by the edges they share), and the volume they
/// bound; a shell that does not close has no volume, so nothing open is ever published.
pub(super) fn rings_and_volume(
    arr: &Arrangement,
) -> Result<(Vec<FaceRing>, f64), SolidIncompleteReason> {
    let rings = face_rings(arr)?;
    let volume = volume_from_rings(arr, &rings)?;
    Ok((rings, volume))
}

pub(super) fn point_key(point: DVec3) -> [u64; 3] {
    point
        .to_array()
        .map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}

type Edge = ([u64; 3], [u64; 3]);

const fn face_root(parents: &mut [usize], mut p: usize) -> usize {
    while parents[p] != p {
        parents[p] = parents[parents[p]];
        p = parents[p];
    }
    p
}

/// Whether the published rings bound one closed, consistently oriented shell.
///
/// The corners are counted from the rings' own points: two exact vertices that round to
/// one `f64` position are one corner of the published surface (a face whose
/// vertices coincide in `f64` does not refuse every design whose planes meet only to
/// rounding, as the meet solver's do).
fn has_closed_shell(rings: &[FaceRing]) -> Result<bool, SolidIncompleteReason> {
    let max_edges = rings
        .iter()
        .flatten()
        .try_fold(0_usize, |total, (ring, _)| total.checked_add(ring.len()))
        .ok_or(SolidIncompleteReason::ResourceLimit)?;
    let mut edges = HashMap::<Edge, (usize, bool, bool)>::new();
    edges
        .try_reserve(max_edges / 2)
        .map_err(|_| SolidIncompleteReason::ResourceLimit)?;
    let mut corners = HashSet::<[u64; 3]>::new();
    corners
        .try_reserve(max_edges / 2 + 1)
        .map_err(|_| SolidIncompleteReason::ResourceLimit)?;
    let mut parents = try_vec(rings.len())?;
    parents.extend(0..rings.len());
    let mut count = 0;
    for (index, face) in rings.iter().enumerate() {
        let Some((ring, _)) = face else { continue };
        count += 1;
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (a, b) = (point_key(*a), point_key(*b));
            if a == b {
                return Ok(false);
            }
            corners.insert(a);
            let forward = a < b;
            let key = if forward { (a, b) } else { (b, a) };
            if edges.len() >= max_edges / 2 && !edges.contains_key(&key) {
                return Ok(false);
            }
            match edges.entry(key) {
                Entry::Vacant(slot) => {
                    slot.insert((index, forward, false));
                }
                Entry::Occupied(mut slot) => {
                    let (other, prior_forward, paired) = slot.get_mut();
                    if *paired || *prior_forward == forward || *other == index {
                        return Ok(false);
                    }
                    *paired = true;
                    let from = face_root(&mut parents, index);
                    let to = face_root(&mut parents, *other);
                    parents[from.max(to)] = from.min(to);
                }
            }
        }
    }
    Ok(count >= 4
        && corners.len().checked_add(count) == edges.len().checked_add(2)
        && edges.values().all(|&(_, _, paired)| paired)
        && rings
            .iter()
            .enumerate()
            .filter(|(index, ring)| ring.is_some() && parents[*index] == *index)
            .count()
            == 1)
}

/// Signed tetrahedral volume in normalized units. A disconnected, open or
/// inconsistently oriented boundary has no accepted volume.
fn volume_from_rings(arr: &Arrangement, rings: &[FaceRing]) -> Result<f64, SolidIncompleteReason> {
    if !has_closed_shell(rings)? {
        return Ok(f64::NAN);
    }
    let origin = arr.verts[0].v;
    Ok(rings
        .iter()
        .flatten()
        .map(|(ring, centre)| {
            let c = *centre - origin;
            ring.iter()
                .zip(ring.iter().cycle().skip(1))
                .map(|(&a, &b)| c.dot((a - *centre).cross(b - *centre)) / 6.0)
                .sum::<f64>()
        })
        .sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversed_or_missing_ring_cannot_publish_a_closed_shell() {
        let planes = [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ]
        .map(|normal| (normal, 1.0));
        let Ok(arr) = try_arrange(&planes, 0) else {
            panic!("cube arrangement");
        };
        let (mut rings, volume) = rings_and_volume(&arr).expect("cube boundary");
        assert!(volume > 7.999_999_999_999_99);
        assert!(has_closed_shell(&rings).expect("check cube edges"));
        rings[0]
            .as_mut()
            .expect("positive-area cube face")
            .0
            .reverse();
        assert!(!has_closed_shell(&rings).expect("check reversed cube edges"));
        rings[0] = None;
        assert!(!has_closed_shell(&rings).expect("check missing cube edges"));
    }

    /// Two exact vertices of a face that round to one `f64` position are one
    /// corner of its ring, so the shell still closes (every position listed twice here).
    #[test]
    fn coincident_positions_of_a_face_are_one_corner_of_a_closed_shell() {
        let planes = [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ]
        .map(|normal| (normal, 1.0));
        let Ok(arr) = try_arrange(&planes, 0) else {
            panic!("cube arrangement");
        };
        let (rings, _) = rings_and_volume(&arr).expect("cube boundary");
        let doubled: Vec<FaceRing> = arr
            .deduped
            .iter()
            .zip(&rings)
            .map(|(&(normal, _), face)| {
                face.as_ref().and_then(|(ring, _)| {
                    let twice: Vec<DVec3> = ring.iter().chain(ring).copied().collect();
                    super::super::mesh::ordered_ring(normal.normalize(), &twice)
                        .expect("small reference fixture")
                })
            })
            .collect();
        for (once, twice) in rings.iter().flatten().zip(doubled.iter().flatten()) {
            assert_eq!(once.0.len(), twice.0.len());
        }
        assert!(has_closed_shell(&doubled).expect("check doubled cube edges"));
    }

    /// A cut that lies in a preform wall with the normal the cut pipeline
    /// builds (`f32` `cos(90 degrees)` leaves `-4.4e-8` in the minor component) is the wall's
    /// plane, and owns its face. Fails when only bit-identical directions merge: the cut is then
    /// a seventh plane with a half face of its own beside the wall's.
    #[test]
    fn a_cut_with_an_f32_tilted_normal_in_a_wall_is_the_wall_and_owns_its_face() {
        let tilt = f64::from((90.0_f32).to_radians().cos());
        assert!(tilt != 0.0 && tilt.abs() < 1e-7);
        let cut = DVec3::new(1.0, tilt, 0.0);
        let mut planes: Vec<(DVec3, f64)> = [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ]
        .map(|normal| (normal, 1.0))
        .to_vec();
        planes.push((cut, 1.0));
        for preform in [6, 0] {
            let Ok(arr) = try_arrange(&planes, preform) else {
                panic!("box arrangement");
            };
            assert_eq!(
                arr.deduped.len(),
                6,
                "preform {preform}: one plane for the wall and the cut"
            );
            let owner = if preform == 6 { 6 } else { 0 };
            assert_eq!(arr.origin[0], owner, "preform {preform}: the face's owner");
        }
    }

    /// A face narrower than the rounding of its corners (here a roof facet
    /// tilted so its strip on the box top is about 1e-14 wide) is a sliver. Its neighbors hold
    /// its corners, so the shell closes only with it, and the solid keeps its volume.
    #[test]
    fn a_sliver_face_joins_the_shell_when_its_neighbors_need_it() {
        let bevel = DVec3::new(0.0, 1.0, 1.0);
        let mut planes: Vec<(DVec3, f64)> = [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ]
        .map(|normal| (normal, 1.0))
        .to_vec();
        // Bevels the edge between +Y and +Z by a strip about 1e-14 wide.
        planes.push((bevel, 2.0 - 1.0e-14));
        let Ok(arr) = try_arrange(&planes, 0) else {
            panic!("sliver arrangement");
        };
        let (rings, volume) = rings_and_volume(&arr).expect("sliver boundary");
        assert!(
            rings.iter().flatten().count() == 7,
            "the bevel strip is published"
        );
        assert!(
            has_closed_shell(&rings).expect("check sliver edges"),
            "the shell closes with the sliver"
        );
        let in_units = volume * arr.scale * arr.scale * arr.scale;
        assert!((in_units - 8.0).abs() < 1e-9, "volume {in_units}");
    }
}
