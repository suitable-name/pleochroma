//! Numerically bounded vertices and stable binding-plane incidence.

use std::{
    cmp::Ordering,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    mem::size_of,
};

use glam::DVec3;

use crate::geometry::predicates::{
    BoundedPoint, CANDIDATE_BYTE_LIMIT, ENUMERATION_LIMIT, WorkBudget,
};

use super::{
    types::SolidIncompleteReason,
    vertices::{FEASIBLE_VERTEX_CALLS, TripleWalkFailure, walk_feasible_triples},
};

/// Lower than the schedule solver's threshold. The binding calculation
/// refines the candidate and certifies its incidence independently.
const BINDING_DET_FLOOR: f64 = 1e-10;

pub(super) struct BindingVertex {
    pub(super) v: DVec3,
    pub(super) incident: Vec<usize>,
    det: f64,
    next: Option<usize>,
}

#[derive(Default)]
struct BindingVertices {
    vertices: Vec<BindingVertex>,
    by_incidence: HashMap<u64, usize>,
    by_exact_point: HashMap<[u64; 3], usize>,
    incidence_slots: usize,
}

impl BindingVertices {
    fn insert(
        &mut self,
        estimate: BoundedPoint,
        det: f64,
        incident: &[usize],
        work: &WorkBudget,
    ) -> Result<(), SolidIncompleteReason> {
        let mut hasher = DefaultHasher::new();
        incident.hash(&mut hasher);
        let key = hasher.finish();
        let head = self.by_incidence.get(&key).copied();
        let mut node = head;
        while let Some(index) = node {
            charge(work, 1)?;
            let previous = &mut self.vertices[index];
            if previous.incident == incident {
                // Equality of these certified active sets proves equality of
                // the intersection: each set contains an independent triple.
                if det.abs() > previous.det.abs() {
                    previous.v = estimate.value;
                    previous.det = det;
                }
                return Ok(());
            }
            node = previous.next;
        }

        let index = self.vertices.len();
        if index == self.vertices.capacity() {
            let target = index
                .max(4)
                .checked_mul(2)
                .ok_or(SolidIncompleteReason::ResourceLimit)?;
            candidate_bytes(target, Some(self.incidence_slots))?;
            self.vertices
                .try_reserve_exact(target - index)
                .map_err(|_| SolidIncompleteReason::ResourceLimit)?;
            self.by_incidence
                .try_reserve(target - index)
                .map_err(|_| SolidIncompleteReason::ResourceLimit)?;
            self.by_exact_point
                .try_reserve(target - index)
                .map_err(|_| SolidIncompleteReason::ResourceLimit)?;
        }
        let slots = candidate_bytes(
            self.vertices.capacity(),
            self.incidence_slots.checked_add(incident.len()),
        )?;
        let mut active = Vec::new();
        active
            .try_reserve_exact(incident.len())
            .map_err(|_| SolidIncompleteReason::ResourceLimit)?;
        active.extend_from_slice(incident);
        self.incidence_slots = slots;
        self.vertices.push(BindingVertex {
            v: estimate.value,
            det,
            incident: active,
            next: head,
        });
        self.by_incidence.insert(key, index);
        if estimate.is_exact_axis() {
            self.by_exact_point.insert(point_key(estimate.value), index);
        }
        Ok(())
    }

    fn accept(
        &mut self,
        planes: &[(DVec3, f64)],
        triple: [usize; 3],
        det: f64,
        initial: DVec3,
        active: &mut Vec<usize>,
        work: &WorkBudget,
    ) -> Result<(), SolidIncompleteReason> {
        let point = BoundedPoint::from_triple(planes, triple, det, initial);
        if point.is_exact_axis()
            && let Some(&index) = self.by_exact_point.get(&point_key(point.value))
        {
            let previous = &mut self.vertices[index];
            if det.abs() > previous.det.abs() {
                previous.det = det;
            }
            return Ok(());
        }
        let defining = triple.map(|index| planes[index]);
        active.clear();
        for (index, &plane) in planes.iter().enumerate() {
            charge(work, 1)?;
            if triple.contains(&index) {
                active.push(index);
                continue;
            }
            match point.side(plane, defining, det) {
                Ordering::Greater => return Ok(()),
                Ordering::Less => {}
                Ordering::Equal => active.push(index),
            }
        }
        self.insert(point, det, active, work)
    }
}

fn point_key(point: DVec3) -> [u64; 3] {
    point
        .to_array()
        .map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}

fn candidate_bytes(
    count: usize,
    incidence_slots: Option<usize>,
) -> Result<usize, SolidIncompleteReason> {
    let incidence_slots = incidence_slots.ok_or(SolidIncompleteReason::ResourceLimit)?;
    let records = count.checked_mul(
        2 * size_of::<BindingVertex>()
            + 4 * (size_of::<([u64; 3], usize)>() + 4 * size_of::<usize>()),
    );
    let incidence = incidence_slots.checked_mul(2 * size_of::<usize>());
    let bytes = records
        .zip(incidence)
        .and_then(|(records, incidence)| records.checked_add(incidence))
        .ok_or(SolidIncompleteReason::ResourceLimit)?;
    if bytes > CANDIDATE_BYTE_LIMIT {
        return Err(SolidIncompleteReason::ResourceLimit);
    }
    Ok(incidence_slots)
}

fn charge(work: &WorkBudget, cost: usize) -> Result<(), SolidIncompleteReason> {
    work.charge(cost)
        .ok_or(SolidIncompleteReason::ResourceLimit)
}

pub(super) fn binding_vertices(
    planes: &[(DVec3, f64)],
    work: &WorkBudget,
) -> Result<Vec<BindingVertex>, TripleWalkFailure<SolidIncompleteReason>> {
    FEASIBLE_VERTEX_CALLS.with(|c| c.set(c.get() + 1));
    let mut acc = BindingVertices::default();
    let mut active = Vec::new();
    active
        .try_reserve_exact(planes.len())
        .map_err(|_| TripleWalkFailure::Interrupted(SolidIncompleteReason::ResourceLimit))?;
    walk_feasible_triples(
        planes,
        BINDING_DET_FLOOR,
        true,
        || SolidIncompleteReason::ResourceLimit,
        |cost| charge(work, cost),
        |triple, det, initial| {
            if triple[2] >= planes.len() {
                return Ok(());
            }
            acc.accept(planes, triple, det, initial, &mut active, work)
        },
    )?;
    Ok(acc.vertices)
}

pub(super) const fn new_budget() -> WorkBudget {
    WorkBudget::new(ENUMERATION_LIMIT)
}
