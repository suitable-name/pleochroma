//! Frosted facets of a birefringent stone.
//!
//! The caller draws the sampler of `frosted.rs`; these functions say what its answer leaves. A
//! rough surface scrambles the polarization: a ray it starts carries the whole power, half as
//! light of its mode and half as guest light, both unpolarized, in the first mode.

use glam::Vec3;

use super::{
    super::super::frosted::FrostedEvent, CrystalLeaf, CrystalRay, CrystalStep, LeafPaths, NextRay,
    Rejoin, records::weighted,
};
use crate::optics::{polarization::StokesVector, raytracer::refraction::boundary::BoundaryCrystal};

/// The index the sampler is handed at a frosted hit of `ray` inside the stone: that of the
/// wave of a single-mode ray, the middle index of the crystal for a coherent one.
pub(in crate::color::metrics::ledger) const fn frosted_index(
    ray: &CrystalRay,
    crystal: BoundaryCrystal,
) -> f32 {
    match *ray {
        CrystalRay::Coherent { .. } => crystal.indices.y,
        CrystalRay::Mode { n, .. } => n,
    }
}

/// A frosted facet met from outside by light of intensity `power`, after the sampler was asked
/// with `crystal.indices.y`: a reflected answer is one leaf with all of it, a transmitted one
/// starts one single-mode ray. `rejoin` is the branch of a re-entry.
pub(in crate::color::metrics::ledger) fn frosted_entry(
    power: f32,
    answer: FrostedEvent,
    crystal: BoundaryCrystal,
    rejoin: Option<Rejoin>,
) -> CrystalStep {
    let number = rejoin.map_or(0, |branch| branch.number);
    let record = rejoin.and_then(|branch| branch.record);
    let mut step = CrystalStep::lost(0.0);
    if answer.crossed {
        let ray = rough_ray(number, answer.dir, crystal.indices.y, power, record);
        step.rays[0] = Some(NextRay::settled(ray));
    } else {
        step.leaves[0] = Some(rough_leaf(number, answer.dir, power, record));
    }
    step
}

/// A frosted surface met by `ray` from inside, after the sampler was asked with `index` (see
/// [`frosted_index`]): a transmitted answer is one leaf with all the ray carries, a reflected
/// one a single-mode ray of the same number.
///
/// The record is the mean of the ray's records weighted by the light of each.
pub(in crate::color::metrics::ledger) fn frosted_step(
    ray: &CrystalRay,
    answer: FrostedEvent,
    index: f32,
) -> CrystalStep {
    let record = match *ray {
        CrystalRay::Coherent { record, .. } => record,
        CrystalRay::Mode {
            host,
            guest,
            host_record,
            guest_record,
            ..
        } => weighted(
            host_record,
            host.intensity(),
            guest_record,
            guest.intensity(),
        ),
    };
    let (number, power) = (ray.number(), ray.power());
    let mut step = CrystalStep::lost(0.0);
    if answer.crossed {
        step.leaves[0] = Some(rough_leaf(number, answer.dir, power, record));
    } else {
        let next = rough_ray(number, answer.dir, index, power, record);
        step.rays[0] = Some(NextRay::settled(next));
    }
    step
}

const fn rough_leaf(number: u8, dir: Vec3, power: f32, record: Option<LeafPaths>) -> CrystalLeaf {
    CrystalLeaf {
        dir,
        stokes: StokesVector::unpolarized(power),
        plane_normal: Vec3::ZERO,
        ray: number,
        guest: false,
        record,
    }
}

/// The ray a frosted facet starts along `dir`. It has no answer of the solver yet: its ray
/// direction is its wave direction, it carries no field and its index is `n`.
const fn rough_ray(
    number: u8,
    dir: Vec3,
    n: f32,
    power: f32,
    record: Option<LeafPaths>,
) -> CrystalRay {
    let half = StokesVector::unpolarized(power * 0.5);
    CrystalRay::Mode {
        number,
        second: false,
        k: dir,
        s: dir,
        plane_normal: Vec3::ZERO,
        carried_e: None,
        n,
        host: half,
        guest: half,
        host_record: record,
        guest_record: record,
    }
}
