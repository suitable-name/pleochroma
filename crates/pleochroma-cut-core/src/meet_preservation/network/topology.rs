//! Canonical incidence topology shared by capture and candidate validation.
//!
//! Junctions come from the f64 plane arrangement itself, clustered at the
//! preservation tolerance, never from the welded display mesh: the mesh welds
//! vertices at `VERTEX_DEDUP` in units normalised by the *preform's* largest offset,
//! so for a rough much larger than the stone it can merge the triple points of a
//! four-plane meet that the (stone-sized) tolerance still tells apart, and a plane
//! of that meet then silently drops out of the junction's support. Faces are
//! re-derived from the junction list for the same reason.
//!
//! Two radii are in play. Meets are *identified* at `identify` (`3e-4` of the stone,
//! `network.rs`): plane-triple points within it are one junction, and a plane within it
//! of the junction is in its support, with the largest such miss kept as the junction's
//! `slack`. The *reproduction* bar stays the preservation tolerance (`2e-6` of the
//! stone): a candidate must meet every original junction to that slack plus the
//! tolerance. A junction's position is one point of its meet, so a junction with a slack
//! of its own that is not found there is read a second time where its basis triple
//! crosses, row by row against the original's rows (`checks.rs`, `correspond_with`).
//! A junction's support is every plane within `identify` of its point, so the junction
//! beside a flat corner can list that corner's planes and the corner is then dropped as
//! covered (`drop_covered`), although it lies far outside the radius: a candidate's corner
//! that an original junction needs is given back in a third reading (`restore_covered`).
//! There is no band of refused near-misses between the two:
//! a plane beyond `identify` is no member of the meet and is protected by its own
//! junction, and the input's own quantisation (5-decimal `GemCad` 4.x masts) and the
//! `f32` production planes are at most `2e-5` of the stone.
use super::{Junction, Plane, PreservationViolation, polygon_area};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::SolveControl,
    stone_metrics::{
        FeasiblePlaneTriple, FeasibleTripleError, SolidIncompleteReason,
        feasible_plane_triples_checked,
    },
};

const TOPOLOGY_WORK_LIMIT: usize = 200_000_000;
const TOPOLOGY_BYTE_LIMIT: usize = 64 * 1024 * 1024;
const CANCEL_STRIDE: usize = 256;

const RESOURCE_LIMIT: PreservationViolation =
    PreservationViolation::GeometryIncomplete(SolidIncompleteReason::ResourceLimit);

/// Bounds topology work and cumulative collection reservations after obtaining the triples.
struct TopologyWork<'a> {
    control: SolveControl<'a>,
    operations_left: usize,
    bytes_left: usize,
    until_poll: usize,
}

impl<'a> TopologyWork<'a> {
    const fn new(control: SolveControl<'a>, operations: usize, bytes: usize) -> Self {
        Self {
            control,
            operations_left: operations,
            bytes_left: bytes,
            until_poll: 0,
        }
    }

    fn charge(&mut self, cost: usize) -> Result<(), PreservationViolation> {
        if cost >= self.until_poll {
            self.check_cancelled()?;
            self.until_poll = CANCEL_STRIDE;
        } else {
            self.until_poll -= cost;
        }
        self.operations_left = self
            .operations_left
            .checked_sub(cost)
            .ok_or(RESOURCE_LIMIT)?;
        Ok(())
    }

    fn check_cancelled(&self) -> Result<(), PreservationViolation> {
        if self.control.is_cancelled() {
            Err(PreservationViolation::Cancelled)
        } else {
            Ok(())
        }
    }

    fn reserve<T>(
        &mut self,
        values: &mut Vec<T>,
        needed: usize,
    ) -> Result<(), PreservationViolation> {
        if needed <= values.capacity() {
            return Ok(());
        }
        let target = values.capacity().saturating_mul(2).max(needed);
        let size = std::mem::size_of::<T>();
        let bytes = target.checked_mul(size).ok_or(RESOURCE_LIMIT)?;
        if bytes > self.bytes_left {
            return Err(RESOURCE_LIMIT);
        }
        self.charge(values.len())?;
        values
            .try_reserve_exact(target - values.len())
            .map_err(|_| RESOURCE_LIMIT)?;
        let bytes = values.capacity().checked_mul(size).ok_or(RESOURCE_LIMIT)?;
        self.bytes_left = self.bytes_left.checked_sub(bytes).ok_or(RESOURCE_LIMIT)?;
        Ok(())
    }
}

/// Whose topology is being resolved; decides who an error blames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    /// The operation's original design.
    Baseline,
    /// A proposed design measured against the captured network.
    Candidate,
}

fn fail(role: Role, reason: &str) -> PreservationViolation {
    match role {
        Role::Baseline => PreservationViolation::InvalidBaseline(reason.into()),
        Role::Candidate => PreservationViolation::CandidateTopology(reason.into()),
    }
}

/// The junctions of the arrangement `surfaces`.
///
/// Every feasible plane-triple point is clustered within `identify` (the first point
/// of a cluster is its position), with the support set `{planes of every triple in the
/// cluster} + {planes within identify of the position}`. `extent` is the stone's size
/// (see [`feasible_plane_triples_checked`]). Each junction records its `slack`, the largest
/// distance of a support plane from its position: zero up to rounding for an exact
/// meet, the input's own quantisation for an imported one.
///
/// Junctions whose support another junction carries in full are dropped last (see
/// `drop_covered`), for both roles, so the list is the same canonical set that
/// `MeetPreservationBaseline::validate` maps back onto: no original junction has a
/// second candidate point carrying its whole support.
pub(super) fn arrangement_junctions(
    surfaces: &[Plane],
    extent: f64,
    identify: f64,
    role: Role,
    control: &SolveControl<'_>,
) -> Result<Vec<Junction>, PreservationViolation> {
    let triples =
        feasible_plane_triples_checked(surfaces, extent, control).map_err(|error| match error {
            FeasibleTripleError::Unbounded => {
                fail(role, "the planes do not enclose a finite stone")
            }
            FeasibleTripleError::Cancelled => PreservationViolation::Cancelled,
            FeasibleTripleError::ResourceLimit => RESOURCE_LIMIT,
        })?;
    let mut work = TopologyWork::new(*control, TOPOLOGY_WORK_LIMIT, TOPOLOGY_BYTE_LIMIT);
    junctions_from_triples(surfaces, identify, role, triples, &mut work)
}

struct Cluster {
    point: DVec3,
    support: Vec<usize>,
}

fn junctions_from_triples(
    surfaces: &[Plane],
    identify: f64,
    role: Role,
    triples: Vec<FeasiblePlaneTriple>,
    work: &mut TopologyWork<'_>,
) -> Result<Vec<Junction>, PreservationViolation> {
    let mut clusters = Vec::new();
    for (triple, point) in triples {
        work.charge(surfaces.len().saturating_add(1))?;
        // The triple walk admits a wider slack than the preservation tolerance.
        if inside(point, surfaces, identify) {
            add_triple(&mut clusters, point, triple, identify, work)?;
        }
    }
    let mut junctions = Vec::new();
    work.reserve(&mut junctions, clusters.len())?;
    for Cluster { point, mut support } in clusters {
        work.charge(surfaces.len())?;
        for (index, (normal, offset)) in surfaces.iter().enumerate() {
            if (normal.dot(point) - offset).abs() <= identify {
                insert_support(&mut support, index, work)?;
            }
        }
        if support.len() < 3 {
            return Err(fail(role, "unresolved boundary support"));
        }
        let basis = best_basis_with(surfaces, &support, |cost| work.charge(cost))?
            .ok_or_else(|| fail(role, "rank-deficient junction"))?;
        work.charge(support.len())?;
        let slack = support
            .iter()
            .map(|&s| (surfaces[s].0.dot(point) - surfaces[s].1).abs())
            .fold(0.0, f64::max);
        junctions.push(Junction {
            point,
            support,
            basis,
            slack,
        });
    }
    let junctions = drop_covered(junctions, work)?;
    work.check_cancelled()?;
    Ok(junctions)
}

fn add_triple(
    clusters: &mut Vec<Cluster>,
    point: DVec3,
    triple: [usize; 3],
    identify: f64,
    work: &mut TopologyWork<'_>,
) -> Result<(), PreservationViolation> {
    for cluster in clusters.iter_mut() {
        work.charge(1)?;
        if cluster.point.distance(point) <= identify {
            for plane in triple {
                insert_support(&mut cluster.support, plane, work)?;
            }
            return Ok(());
        }
    }
    let mut support = Vec::new();
    work.reserve(&mut support, triple.len())?;
    support.extend(triple);
    let next_len = clusters.len() + 1;
    work.reserve(clusters, next_len)?;
    clusters.push(Cluster { point, support });
    Ok(())
}

fn insert_support(
    support: &mut Vec<usize>,
    plane: usize,
    work: &mut TopologyWork<'_>,
) -> Result<(), PreservationViolation> {
    // The sorted union bounds what is retained even when many triples share the support.
    let comparisons = support.len().bit_width() + 1;
    work.charge(comparisons as usize)?;
    if let Err(at) = support.binary_search(&plane) {
        work.charge(support.len() - at + 1)?;
        let next_len = support.len() + 1;
        work.reserve(support, next_len)?;
        support.insert(at, plane);
    }
    Ok(())
}

/// Whether every index of the sorted, deduplicated `small` is also in `big`.
fn is_subset(small: &[usize], big: &[usize]) -> bool {
    let mut rest = big.iter();
    small.iter().all(|wanted| rest.any(|have| have == wanted))
}

/// The junctions that no other junction covers.
///
/// A junction whose support is a subset of another's is that meet seen from an
/// ill-conditioned plane triple (two nearly parallel normals land the point along an
/// edge of the stone), or the same meet clustered a second time because the triple
/// points of a many-plane meet scatter over more than one radius. Every plane of the
/// covered junction passes through the covering junction's point to `identify`, so the
/// covering junction already states that meet in full; keeping both makes the
/// correspondence in `MeetPreservationBaseline::validate` ambiguous (an original
/// junction would find two candidate points carrying its whole support),
/// and an unchanged design would be refused as detached. Equal supports keep the
/// first junction in the arrangement's deterministic order.
///
/// Capture and candidate validation both call this through [`arrangement_junctions`],
/// so they cannot disagree about it. One consequence: a candidate in which an original
/// many-plane meet reappears as two full-support clusters more than `identify` apart
/// keeps only the first cluster, so the meet maps to it instead of being refused as
/// ambiguous; the reported residuals still measure that point against every plane.
fn drop_covered(
    mut junctions: Vec<Junction>,
    work: &mut TopologyWork<'_>,
) -> Result<Vec<Junction>, PreservationViolation> {
    let mut keep = Vec::new();
    work.reserve(&mut keep, junctions.len())?;
    for (at, junction) in junctions.iter().enumerate() {
        let mut covered = false;
        for (other_at, other) in junctions.iter().enumerate() {
            work.charge(1)?;
            if other_at != at && (junction.support.len() < other.support.len() || other_at < at) {
                work.charge(junction.support.len().saturating_add(other.support.len()))?;
                if is_subset(&junction.support, &other.support) {
                    covered = true;
                    break;
                }
            }
        }
        keep.push(!covered);
    }
    let mut keep = keep.into_iter();
    junctions.retain(|_| keep.next().unwrap_or_default());
    Ok(junctions)
}

/// The best-conditioned plane triple of a support set.
pub(super) fn best_basis(surfaces: &[Plane], support: &[usize]) -> Option<[usize; 3]> {
    best_basis_with(
        surfaces,
        support,
        |_| Ok::<(), std::convert::Infallible>(()),
    )
    .unwrap_or_else(|never| match never {})
}

fn best_basis_with<E>(
    surfaces: &[Plane],
    support: &[usize],
    mut charge: impl FnMut(usize) -> Result<(), E>,
) -> Result<Option<[usize; 3]>, E> {
    let mut basis = None;
    let mut best = 1e-8;
    for (i, &a) in support.iter().enumerate() {
        for (k, &b) in support.iter().enumerate().skip(i + 1) {
            charge(support.len() - k)?;
            for &c in support.iter().skip(k + 1) {
                let det = surfaces[a].0.dot(surfaces[b].0.cross(surfaces[c].0)).abs();
                if det > best {
                    best = det;
                    basis = Some([a, b, c]);
                }
            }
        }
    }
    Ok(basis)
}

/// A junction's point as its basis triple places it in `surfaces`, and its incidence rows.
///
/// A row is `(n . p - d) / scale` for every support plane outside the basis, in support order. The
/// three basis equations are identities, not independent constraints; keeping their
/// floating-point noise would create spurious derivative directions. `None` when the
/// basis is singular or the point not finite.
pub(super) fn support_rows(
    surfaces: &[Plane],
    junction: &Junction,
    scale: f64,
) -> Option<(DVec3, Vec<f64>)> {
    let [a, b, c] = junction.basis;
    let det = surfaces[a].0.dot(surfaces[b].0.cross(surfaces[c].0));
    if det.abs() <= 1e-8 {
        return None;
    }
    let p = (surfaces[b].0.cross(surfaces[c].0) * surfaces[a].1
        + surfaces[c].0.cross(surfaces[a].0) * surfaces[b].1
        + surfaces[a].0.cross(surfaces[b].0) * surfaces[c].1)
        / det;
    if !p.is_finite() {
        return None;
    }
    let rows = junction
        .support
        .iter()
        .filter(|s| !junction.basis.contains(s))
        .map(|&s| (surfaces[s].0.dot(p) - surfaces[s].1) / scale)
        .collect();
    Some((p, rows))
}

/// Whether the points span an area, i.e. are not all on one line (to `tolerance`).
fn non_collinear(points: &[DVec3], tolerance: f64) -> bool {
    let Some(&first) = points.first() else {
        return false;
    };
    let far = points.iter().copied().fold(first, |best, point| {
        if point.distance(first) > best.distance(first) {
            point
        } else {
            best
        }
    });
    let axis = far - first;
    let length = axis.length();
    length > tolerance
        && points
            .iter()
            .any(|point| axis.cross(*point - first).length() / length > tolerance)
}

/// Each live surface's oriented boundary cycle, as junction indices, at the
/// identification radius. A face is the set of junctions whose support contains its
/// surface, ordered by angle about their centroid in the face plane.
pub(super) fn face_cycles(
    surfaces: &[Plane],
    junctions: &[Junction],
    scale: f64,
    identify: f64,
    role: Role,
) -> Result<Vec<(usize, Vec<usize>)>, PreservationViolation> {
    let mut result = Vec::new();
    for (surface, (normal, _)) in surfaces.iter().enumerate() {
        let members: Vec<usize> = (0..junctions.len())
            .filter(|&index| junctions[index].support.contains(&surface))
            .collect();
        if members.len() < 3 {
            continue;
        }
        let cycle = ordered_by_angle(*normal, &members, junctions);
        let points: Vec<DVec3> = cycle.iter().map(|&index| junctions[index].point).collect();
        // A line contact has no positive-area boundary at our accuracy: it was never a
        // live facet. A formerly live candidate face is still caught by the live-face gate.
        if !non_collinear(&points, identify) {
            continue;
        }
        if polygon_area(&points) <= scale * scale * 1e-12 {
            return Err(fail(role, "degenerate facet"));
        }
        result.push((surface, cycle));
    }
    if result.len() < 4 {
        return Err(fail(role, "insufficient supported boundary faces"));
    }
    Ok(result)
}

/// `members` sorted by angle about their centroid, counter-clockwise about `normal`,
/// in a deterministic in-plane basis (the world axis least aligned with the normal).
fn ordered_by_angle(normal: DVec3, members: &[usize], junctions: &[Junction]) -> Vec<usize> {
    let seed = if normal.x.abs() <= normal.y.abs() && normal.x.abs() <= normal.z.abs() {
        DVec3::X
    } else if normal.y.abs() <= normal.z.abs() {
        DVec3::Y
    } else {
        DVec3::Z
    };
    let basis_u = (seed - normal * normal.dot(seed)).normalize();
    let basis_v = normal.cross(basis_u);
    let centroid = members
        .iter()
        .map(|&index| junctions[index].point)
        .sum::<DVec3>()
        / members.len() as f64;
    let mut keyed: Vec<(f64, usize)> = members
        .iter()
        .map(|&index| {
            let offset = junctions[index].point - centroid;
            (basis_v.dot(offset).atan2(basis_u.dot(offset)), index)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, index)| index).collect()
}

fn inside(point: DVec3, surfaces: &[Plane], tolerance: f64) -> bool {
    point.is_finite() && surfaces.iter().all(|(n, d)| n.dot(point) <= d + tolerance)
}

pub(super) fn supports_face(junctions: &[Junction], cycle: &[usize], surface: usize) -> bool {
    cycle
        .iter()
        .all(|&j| junctions[j].support.contains(&surface))
}

#[cfg(test)]
mod tests;
