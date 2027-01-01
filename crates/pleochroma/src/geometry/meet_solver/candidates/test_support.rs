//! Shared test code of the vertex enumeration: a slow scalar oracle and probe batches.
//!
//! The oracle works on plain arrays with its own dot, cross, intersection and
//! classification, and writes its own limits. It shares no function with the full
//! enumeration or the incremental cache.

use super::{SolvePlane, blank_planes};
use crate::simd::{BLANK_OWNER, PlanesSoA64, TripleBatch};
use glam::DVec3;

/// The solver's feasibility slack, written out.
pub(in crate::geometry::meet_solver) const RESIDUAL: f64 = 1e-5;

/// The solver's smallest accepted `|det|`, written out.
pub(in crate::geometry::meet_solver) const SMALLEST_DET: f64 = 1e-6;

/// One real plane `normal . x <= offset` with its `(owner, instance)` identity.
#[derive(Clone, Copy)]
pub(in crate::geometry::meet_solver) struct OraclePlane {
    pub owner: usize,
    pub instance: usize,
    pub normal: [f64; 3],
    pub offset: f64,
}

/// One vertex the oracle keeps.
pub(in crate::geometry::meet_solver) struct OracleVertex {
    pub key: [(usize, usize); 3],
    pub point: [f64; 3],
    pub violated: Option<usize>,
    /// Position of the triple among all triples, rejected ones included.
    pub ordinal: usize,
}

const fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0].mul_add(b[0], a[1].mul_add(b[1], a[2] * b[2]))
}

const fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1].mul_add(b[2], -(a[2] * b[1])),
        a[2].mul_add(b[0], -(a[0] * b[2])),
        a[0].mul_add(b[1], -(a[1] * b[0])),
    ]
}

/// Cramer's rule, with the determinant, finiteness and bounding limits.
fn intersect(first: &OraclePlane, second: &OraclePlane, third: &OraclePlane) -> Option<[f64; 3]> {
    let bc = cross(second.normal, third.normal);
    let ca = cross(third.normal, first.normal);
    let ab = cross(first.normal, second.normal);
    let det = dot(first.normal, bc);
    if det.is_nan() || det.abs() < SMALLEST_DET {
        return None;
    }
    let offsets = [first.offset, second.offset, third.offset];
    let point: [f64; 3] =
        std::array::from_fn(|axis| dot([bc[axis], ca[axis], ab[axis]], offsets) / det);
    point
        .iter()
        .all(|value| value.is_finite() && value.abs() <= 65.0)
        .then_some(point)
}

/// The distinct owners whose half-spaces `point` leaves, ascending.
fn violators(planes: &[OraclePlane], point: [f64; 3]) -> Vec<usize> {
    let mut owners: Vec<usize> = planes
        .iter()
        .filter(|plane| dot(plane.normal, point) - plane.offset > RESIDUAL)
        .map(|plane| plane.owner)
        .collect();
    owners.sort_unstable();
    owners.dedup();
    owners
}

/// Every surviving vertex of `planes` inside the blank box of half extent 64, in
/// ascending `(owner, instance)` triple order.
pub(in crate::geometry::meet_solver) fn oracle_vertices(
    planes: &[OraclePlane],
) -> Vec<OracleVertex> {
    let mut sorted = planes.to_vec();
    sorted.sort_by_key(|plane| (plane.owner, plane.instance));
    let mut found = Vec::new();
    let mut ordinal = 0;
    for (i, first) in sorted.iter().enumerate() {
        for (j, second) in sorted.iter().enumerate().skip(i + 1) {
            for third in sorted.iter().skip(j + 1) {
                let position = ordinal;
                ordinal += 1;
                let Some(point) = intersect(first, second, third) else {
                    continue;
                };
                let outside_blank = point.iter().any(|value| value.abs() - 64.0 > RESIDUAL);
                let owners = violators(&sorted, point);
                if outside_blank || owners.len() > 1 {
                    continue;
                }
                found.push(OracleVertex {
                    key: [first, second, third].map(|plane| (plane.owner, plane.instance)),
                    point,
                    violated: owners.first().copied(),
                    ordinal: position,
                });
            }
        }
    }
    found
}

/// Checks one production vertex against the oracle's: position within 1e-9 and violator.
pub(in crate::geometry::meet_solver) fn assert_vertex(
    label: &str,
    point: DVec3,
    violated: Option<usize>,
    want: &OracleVertex,
) {
    for (got, expected) in point.to_array().iter().zip(want.point) {
        assert!(
            (got - expected).abs() < 1e-9,
            "{label}: {point:?} != {:?} at key {:?}",
            want.point,
            want.key
        );
    }
    assert_eq!(
        violated, want.violated,
        "{label}: violator at {:?}",
        want.key
    );
}

/// The blank planes followed by `planes`, which must be in `(owner, instance)` order.
pub(in crate::geometry::meet_solver) fn solve_planes(planes: &[OraclePlane]) -> Vec<SolvePlane> {
    let mut arrangement = blank_planes();
    arrangement.extend(planes.iter().map(|plane| SolvePlane {
        n: DVec3::from_array(plane.normal),
        m: plane.offset,
        owner: plane.owner,
    }));
    arrangement
}

/// Unit normal number `k` of a set of generic directions with the given `y` component.
pub(in crate::geometry::meet_solver) fn cone_normal(k: u32, y: f64) -> DVec3 {
    let angle = f64::from(k).mul_add(0.7, 0.2);
    DVec3::new(angle.cos(), y, angle.sin()).normalize()
}

/// `count` planes, each with its own owner, whose last three are `x, y, z <= 1`.
///
/// The planes before them are too far out to cut the corner `(1, 1, 1)`, so the last
/// triple of every enumeration order forms a vertex.
pub(in crate::geometry::meet_solver) fn ladder(count: u32) -> Vec<OraclePlane> {
    let far = count - 3;
    let mut planes: Vec<OraclePlane> = (0..far)
        .map(|k| {
            let y = if k.is_multiple_of(2) { 0.6 } else { -0.6 };
            OraclePlane {
                owner: 0,
                instance: 0,
                normal: cone_normal(k, y).to_array(),
                offset: f64::from(k).mul_add(0.01, 3.0),
            }
        })
        .collect();
    planes.extend([DVec3::X, DVec3::Y, DVec3::Z].map(|normal| OraclePlane {
        owner: 0,
        instance: 0,
        normal: normal.to_array(),
        offset: 1.0,
    }));
    for (owner, plane) in planes.iter_mut().enumerate() {
        plane.owner = owner;
    }
    planes
}

/// Adds a lane whose planes `x = point.x`, `y = point.y`, `z = point.z` meet in `point`.
pub(in crate::geometry::meet_solver) const fn push_point(batch: &mut TripleBatch, point: DVec3) {
    batch.push(
        (DVec3::X, point.x),
        (DVec3::Y, point.y),
        (DVec3::Z, point.z),
    );
}

/// Adds a lane whose determinant is exactly `det` and whose point is `(0.25, 0.5, 1)`.
pub(in crate::geometry::meet_solver) const fn push_determinant(batch: &mut TripleBatch, det: f64) {
    batch.push(
        (DVec3::X, 0.25),
        (DVec3::Y, 0.5),
        (DVec3::new(0.0, 0.0, det), det),
    );
}

/// The determinant and finiteness probe: eight lanes, of which lanes 0, 2 and 6 survive.
pub(in crate::geometry::meet_solver) fn guard_probe() -> TripleBatch {
    let mut batch = TripleBatch::default();
    push_determinant(&mut batch, SMALLEST_DET);
    push_determinant(&mut batch, SMALLEST_DET.next_down());
    push_determinant(&mut batch, -SMALLEST_DET);
    push_determinant(&mut batch, -SMALLEST_DET.next_down());
    push_determinant(&mut batch, f64::NAN);
    push_point(&mut batch, DVec3::new(0.0, 0.0, f64::NAN));
    push_point(&mut batch, DVec3::splat(0.5));
    push_determinant(&mut batch, 0.0);
    batch
}

/// The points [`guard_probe`] keeps, by lane.
pub(in crate::geometry::meet_solver) const GUARD_SURVIVORS: [(usize, [f64; 3]); 3] = [
    (0, [0.25, 0.5, 1.0]),
    (2, [0.25, 0.5, 1.0]),
    (6, [0.5, 0.5, 0.5]),
];

/// The bounding probe, one point per lane: for each axis and sign the point at 65 and
/// the next float beyond it. Even positions are inside, odd ones outside.
pub(in crate::geometry::meet_solver) fn bound_points() -> Vec<DVec3> {
    let mut points = Vec::new();
    for axis in 0..3 {
        for sign in [1.0_f64, -1.0] {
            for value in [65.0_f64, 65.0_f64.next_up()] {
                let mut point = [0.5; 3];
                point[axis] = sign * value;
                points.push(DVec3::from_array(point));
            }
        }
    }
    points
}

/// The point of lane `lane` in [`tail_batch`].
pub(in crate::geometry::meet_solver) fn tail_point(lane: usize) -> DVec3 {
    let step = u32::try_from(lane + 1).expect("a lane index");
    DVec3::new(f64::from(step) * 0.1, 0.25, 0.5)
}

/// Eight distinct lanes of which only the first `len` are occupied, `rejected` among them
/// with a zero determinant. Lanes past `len` hold acceptable triples that must not show.
pub(in crate::geometry::meet_solver) fn tail_batch(
    len: usize,
    rejected: Option<usize>,
) -> TripleBatch {
    let mut batch = TripleBatch::default();
    for lane in 0..crate::simd::TRIPLE_LANES {
        if rejected == Some(lane) {
            push_determinant(&mut batch, 0.0);
        } else {
            push_point(&mut batch, tail_point(lane));
        }
    }
    batch.len = len;
    batch
}

/// The one plane of the tail probe: `x <= 0.35` of owner 99, which lanes 3 and up leave.
pub(in crate::geometry::meet_solver) fn tail_bank() -> PlanesSoA64 {
    let mut bank = PlanesSoA64::with_capacity(1);
    bank.push(DVec3::X, 0.35, 99);
    bank
}

/// Eleven planes for the residual probes.
///
/// Unrotated, owner 1 has `x <= 0` in slots 0, 8 and 10, owner 2 has `y <= 0` in slot 7
/// and the blank has `z <= 0` in slot 9; all others are far away. Slots 8 to 10 are the
/// tail of both vector widths, so `rotation` 0 and 8 put each role in a full lane and in
/// a tail lane.
pub(in crate::geometry::meet_solver) fn residual_bank(rotation: usize) -> PlanesSoA64 {
    let mut slots = [(DVec3::X, 10.0, 9_u32); 11];
    for slot in [0, 8, 10] {
        slots[slot] = (DVec3::X, 0.0, 1);
    }
    slots[7] = (DVec3::Y, 0.0, 2);
    slots[9] = (DVec3::Z, 0.0, BLANK_OWNER);
    slots.rotate_left(rotation);
    let mut bank = PlanesSoA64::with_capacity(slots.len());
    for (normal, offset, owner) in slots {
        bank.push(normal, offset, owner);
    }
    bank
}

/// Six lanes against [`residual_bank`] with residual `r`: owner 1 (three planes), owner
/// 2, both owners, the blank, owner 1 and the blank, and a clean point last.
pub(in crate::geometry::meet_solver) fn residual_batch(r: f64) -> TripleBatch {
    let mut batch = TripleBatch::default();
    for point in [
        [r, -1.0, -1.0],
        [-1.0, r, -1.0],
        [r, r, -1.0],
        [-1.0, -1.0, r],
        [r, -1.0, r],
        [-1.0, -1.0, -1.0],
    ] {
        push_point(&mut batch, DVec3::from_array(point));
    }
    batch
}

/// `(lane, violated)` of the survivors of [`residual_batch`]; `beyond` says whether the
/// residual exceeds [`RESIDUAL`].
pub(in crate::geometry::meet_solver) const fn residual_survivors(
    beyond: bool,
) -> &'static [(usize, Option<usize>)] {
    if beyond {
        &[(0, Some(1)), (1, Some(2)), (5, None)]
    } else {
        &[
            (0, None),
            (1, None),
            (2, None),
            (3, None),
            (4, None),
            (5, None),
        ]
    }
}
