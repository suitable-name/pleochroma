//! Exact-point aggregation and spatial connectivity for the strict weld relation.

use std::{cmp::Ordering, collections::HashMap, mem::size_of};

use glam::DVec3;

use crate::{
    cast::f64_to_i32,
    geometry::predicates::{CANDIDATE_BYTE_LIMIT, ENUMERATION_LIMIT},
};

use super::{BrepError, MeetCandidate, WeldedVertex};

/// Deterministic limits for the expensive stages of B-rep reconstruction.
#[derive(Clone, Copy, Debug)]
pub struct BrepLimits {
    /// Maximum conservative operation charge for the plane-triple walk and diagnostics.
    pub enumeration_work: usize,
    /// Maximum candidate bytes, including conservative indexing and weld scratch.
    pub candidate_bytes: usize,
    /// Combined limit on neighbor-cell probes and narrow distance comparisons.
    pub weld_work: usize,
}

impl Default for BrepLimits {
    fn default() -> Self {
        Self {
            enumeration_work: ENUMERATION_LIMIT,
            candidate_bytes: CANDIDATE_BYTE_LIMIT,
            weld_work: 16 * 1024 * 1024,
        }
    }
}

/// Work done by one successful reconstruction, independent of hash iteration order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrepWork {
    /// Operations charged for triple enumeration and diagnostics.
    pub enumeration_work: usize,
    /// Number of feasible real-plane triples passed to the welder.
    pub feasible_triples: usize,
    /// Number of distinct points after exact preaggregation.
    pub distinct_points: usize,
    /// Number of probes of adjacent cell keys (including absent keys).
    pub cell_probes: usize,
    /// Number of exact point-to-point distance comparisons across cells.
    pub distance_comparisons: usize,
    /// Number of exact links joining previously disconnected cell components.
    pub cross_cell_links: usize,
    /// Peak retained candidate storage (conservative, including indexing and scratch).
    pub candidate_peak_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Enumeration,
    Candidates,
    Welding,
}

impl Phase {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Enumeration => "triple enumeration",
            Self::Candidates => "candidate storage",
            Self::Welding => "candidate welding",
        }
    }

    pub(super) const fn exhausted(self) -> BrepError {
        BrepError::ResourceLimit { phase: self.name() }
    }
}

#[derive(Debug)]
struct Point {
    best: MeetCandidate,
    witness: DVec3,
    exact: bool,
    planes: Vec<usize>,
}

#[derive(Default)]
pub(super) struct CandidatePoints {
    points: Vec<Point>,
    by_position: HashMap<[u64; 3], usize>,
    // Total number of retained incidence allocation slots.
    incidence_capacity: usize,
    max_raw_length: f64,
    pub(super) work: BrepWork,
}

impl CandidatePoints {
    pub(super) fn insert(
        &mut self,
        candidate: MeetCandidate,
        witness: DVec3,
        exact: bool,
        limit: usize,
    ) -> Result<(), BrepError> {
        self.work.feasible_triples += 1;
        self.max_raw_length = self.max_raw_length.max(candidate.v.length());
        let key = point_key(witness);
        let index = if let Some(&index) = self.by_position.get(&key) {
            index
        } else {
            // Reserve in a fixed geometric sequence. Up to four hash-table
            // slots per point cover slack, control bytes and growth overlap;
            // the rest covers point records, cell order, union and output scratch.
            let index = self.points.len();
            if index == self.points.capacity() {
                let target = index
                    .max(4)
                    .checked_mul(2)
                    .ok_or_else(|| Phase::Candidates.exhausted())?;
                self.check_bytes(target, self.incidence_capacity, limit)?;
                self.points
                    .try_reserve_exact(target - index)
                    .map_err(|_| Phase::Candidates.exhausted())?;
                self.by_position
                    .try_reserve(target - index)
                    .map_err(|_| Phase::Candidates.exhausted())?;
            }
            self.points.push(Point {
                best: candidate,
                witness,
                exact,
                planes: Vec::new(),
            });
            self.by_position.insert(key, index);
            self.work.distinct_points += 1;
            index
        };

        for plane in candidate.planes {
            let planes = &self.points[index].planes;
            let Err(at) = planes.binary_search(&plane) else {
                continue;
            };
            if planes.len() == planes.capacity() {
                let more = planes.len().max(3);
                let capacity = self
                    .incidence_capacity
                    .checked_add(more)
                    .ok_or_else(|| Phase::Candidates.exhausted())?;
                self.check_bytes(self.points.capacity(), capacity, limit)?;
                self.points[index]
                    .planes
                    .try_reserve_exact(more)
                    .map_err(|_| Phase::Candidates.exhausted())?;
                self.incidence_capacity = capacity;
            }
            self.points[index].planes.insert(at, plane);
        }
        self.points[index].exact |= exact;
        let best = &mut self.points[index].best;
        if better(candidate, *best) {
            *best = candidate;
        }
        Ok(())
    }

    fn check_bytes(
        &mut self,
        points: usize,
        incidence: usize,
        limit: usize,
    ) -> Result<(), BrepError> {
        let bytes_per_point = 2 * size_of::<Point>()
            + 4 * (size_of::<([u64; 3], usize)>() + 8)
            + size_of::<([i32; 3], usize)>()
            + size_of::<WeldedVertex>()
            + size_of::<MeetCandidate>()
            + 3 * size_of::<usize>();
        // Allow both copies of the active incidence during consolidation
        // and the temporary allocation used when a buffer grows.
        let bytes = points
            .checked_mul(bytes_per_point)
            .zip(incidence.checked_mul(4 * size_of::<usize>()))
            .and_then(|(points, incidence)| points.checked_add(incidence))
            .ok_or_else(|| Phase::Candidates.exhausted())?;
        if bytes > limit {
            return Err(Phase::Candidates.exhausted());
        }
        self.work.candidate_peak_bytes = self.work.candidate_peak_bytes.max(bytes);
        Ok(())
    }

    pub(super) fn contains_exact(&self, witness: DVec3) -> bool {
        self.by_position
            .get(&point_key(witness))
            .is_some_and(|&index| self.points[index].exact)
    }

    pub(super) const fn max_length(&self) -> f64 {
        self.max_raw_length
    }

    pub(super) fn weld(
        mut self,
        radius: f64,
        limit: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(Vec<MeetCandidate>, Vec<WeldedVertex>, BrepWork), BrepError> {
        drop(self.by_position);
        let mut order = empty_with_capacity(self.points.len())?;
        let mut parent = empty_with_capacity(self.points.len())?;
        for (index, point) in self.points.iter().enumerate() {
            order.push((cell(point.witness, radius), index));
            parent.push(index);
        }
        order.sort_unstable();
        link_cells(
            &self.points,
            &order,
            &mut parent,
            radius,
            &mut self.work,
            limit,
            cancelled,
        )?;
        let (candidates, welded) = consolidate(self.points, &mut parent)?;
        Ok((candidates, welded, self.work))
    }
}

fn point_key(point: DVec3) -> [u64; 3] {
    point
        .to_array()
        .map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}

fn empty_with_capacity<T>(size: usize) -> Result<Vec<T>, BrepError> {
    let mut list = Vec::new();
    list.try_reserve_exact(size)
        .map_err(|_| Phase::Candidates.exhausted())?;
    Ok(list)
}

fn better(candidate: MeetCandidate, best: MeetCandidate) -> bool {
    candidate
        .det
        .abs()
        .total_cmp(&best.det.abs())
        .then_with(|| best.planes.cmp(&candidate.planes))
        .then_with(|| position_order(best.v, candidate.v))
        == Ordering::Greater
}

fn position_order(a: DVec3, b: DVec3) -> Ordering {
    a.x.total_cmp(&b.x)
        .then_with(|| a.y.total_cmp(&b.y))
        .then_with(|| a.z.total_cmp(&b.z))
}

fn cell(position: DVec3, radius: f64) -> [i32; 3] {
    if radius == 0.0 {
        return [0; 3];
    }
    // Side 0.55*r gives a diameter strictly below r and fewer than two cell
    // widths per possible link, both with slack for quotient rounding.
    // The radius is relative to the maximum norm, so cell keys fit in i32.
    position
        .to_array()
        .map(|v| f64_to_i32((v / (radius * 0.55)).floor()))
}

const fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn join(parent: &mut [usize], a: usize, b: usize) {
    let (a, b) = (root(parent, a), root(parent, b));
    parent[a.max(b)] = a.min(b);
}

struct Links<'a> {
    points: &'a [Point],
    order: &'a [([i32; 3], usize)],
    radius: f64,
    work: &'a mut BrepWork,
    limit: usize,
}

impl Links<'_> {
    const fn check_work(&self) -> Result<(), BrepError> {
        if self
            .work
            .distance_comparisons
            .saturating_add(self.work.cell_probes)
            >= self.limit
        {
            return Err(Phase::Welding.exhausted());
        }
        Ok(())
    }

    fn contains_link(
        &mut self,
        left: &[([i32; 3], usize)],
        right: &[([i32; 3], usize)],
        cancelled: &impl Fn() -> bool,
    ) -> Result<bool, BrepError> {
        for &(_, a) in left {
            if cancelled() {
                return Err(BrepError::Cancelled);
            }
            for &(_, b) in right {
                self.check_work()?;
                self.work.distance_comparisons += 1;
                if (self.points[a].witness - self.points[b].witness).length() < self.radius {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn connect(
        &mut self,
        key: [i32; 3],
        left: &[([i32; 3], usize)],
        parent: &mut [usize],
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), BrepError> {
        for x in 0..=2 {
            for y in -2..=2 {
                for z in -2..=2 {
                    let neighbor = [key[0] + x, key[1] + y, key[2] + z];
                    if neighbor <= key {
                        continue;
                    }
                    self.check_work()?;
                    self.work.cell_probes += 1;
                    let first = self.order.partition_point(|&(cell, _)| cell < neighbor);
                    let order = self.order;
                    let rest = &order[first..];
                    let count = rest.partition_point(|&(cell, _)| cell == neighbor);
                    if count == 0 || root(parent, left[0].1) == root(parent, rest[0].1) {
                        continue;
                    }
                    if self.contains_link(left, &rest[..count], cancelled)? {
                        join(parent, left[0].1, rest[0].1);
                        self.work.cross_cell_links += 1;
                    }
                }
            }
        }
        Ok(())
    }
}

fn link_cells(
    points: &[Point],
    order: &[([i32; 3], usize)],
    parent: &mut [usize],
    radius: f64,
    work: &mut BrepWork,
    limit: usize,
    cancelled: &impl Fn() -> bool,
) -> Result<(), BrepError> {
    let mut links = Links {
        points,
        order,
        radius,
        work,
        limit,
    };
    for group in order.chunk_by(|a, b| a.0 == b.0) {
        if cancelled() {
            return Err(BrepError::Cancelled);
        }
        for &(_, member) in &group[1..] {
            join(parent, group[0].1, member);
        }
        links.connect(group[0].0, group, parent, cancelled)?;
    }
    Ok(())
}

fn consolidate(
    points: Vec<Point>,
    parent: &mut [usize],
) -> Result<(Vec<MeetCandidate>, Vec<WeldedVertex>), BrepError> {
    let mut candidates = empty_with_capacity(points.len())?;
    let mut groups = empty_with_capacity(points.len())?;
    groups.resize_with(points.len(), || None::<WeldedVertex>);
    for (index, point) in points.into_iter().enumerate() {
        let component = root(parent, index);
        candidates.push(point.best);
        if let Some(group) = &mut groups[component] {
            group
                .incident
                .try_reserve(point.planes.len())
                .map_err(|_| Phase::Candidates.exhausted())?;
            group.incident.extend(point.planes);
            if better(point.best, candidates[group.best]) {
                group.best = index;
            }
        } else {
            groups[component] = Some(WeldedVertex {
                incident: point.planes,
                best: index,
            });
        }
    }
    let mut welded = empty_with_capacity(groups.len())?;
    for mut group in groups.into_iter().flatten() {
        group.incident.sort_unstable();
        group.incident.dedup();
        welded.push(group);
    }
    welded.sort_unstable_by(|a, b| {
        a.incident
            .cmp(&b.incident)
            .then_with(|| position_order(candidates[a.best].v, candidates[b.best].v))
    });
    Ok((candidates, welded))
}
