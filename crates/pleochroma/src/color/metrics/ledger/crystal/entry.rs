//! The solve from outside: the entry of a cell and, with a branch, a re-entry.

use glam::Vec3;

use super::{
    super::interface::to_plane_of_incidence,
    CrystalRay, CrystalStep, NextRay, Rejoin,
    channels::{DARK, air_leaf, coherent_channel, mode_ray, one_ray},
};
use crate::optics::{
    polarization::StokesVector,
    raytracer::{
        HitRecord,
        refraction::boundary::{BoundaryCrystal, BoundaryIncident, solve_crystal_boundary_checked},
    },
};

/// Light with the direction `k` and the vector `stokes` meets the polished surface at `hit`
/// from outside.
///
/// `stokes` is measured from the plane of incidence of this hit: a caller that continues a
/// branch rotates its vector there first (`to_plane_of_incidence`); unpolarized light needs no
/// rotation. The air channel is a leaf, whose kind the caller names. Without a branch, two
/// single-mode channels start the rays 0 (first mode) and 1 (second mode), and a coherent
/// channel starts a coherent ray of number 0 that may split. With a branch the crystal
/// channels continue as one ray of its number, which cannot split, with its record. A solve
/// without an answer leaves all of the light unresolved.
pub(in crate::color::metrics::ledger) fn enter_crystal(
    k: Vec3,
    stokes: StokesVector,
    hit: &HitRecord,
    crystal: BoundaryCrystal,
    rejoin: Option<Rejoin>,
) -> CrystalStep {
    let (stokes, plane_normal) = to_plane_of_incidence(stokes, k, hit.normal, None);
    let incident = BoundaryIncident {
        direction: k,
        normal: hit.normal,
        s_axis: plane_normal,
        inside: false,
        second_mode: false,
        carried_e: None,
    };
    let Ok(answer) = solve_crystal_boundary_checked(incident, crystal) else {
        return CrystalStep::lost(stokes.intensity());
    };
    let number = rejoin.map_or(0, |branch| branch.number);
    let record = rejoin.and_then(|branch| branch.record);
    let mut step = CrystalStep::lost(0.0);
    step.leaves[0] = air_leaf(&answer, stokes, plane_normal, number, false, record);
    let [_, first, second] = answer.channels;
    if let Some(channel) = coherent_channel(&answer) {
        step.rays[0] = Some(NextRay {
            ray: CrystalRay::Coherent {
                number,
                k: channel.k,
                s: channel.s,
                plane_normal,
                stokes: channel.stokes(stokes),
                record,
            },
            split_available: rejoin.is_none(),
        });
    } else if rejoin.is_none() {
        step.rays = [(0, first), (1, second)].map(|(number, open)| -> Option<NextRay> {
            let channel = open?;
            let vectors = [channel.stokes(stokes), DARK];
            mode_ray(number, channel, plane_normal, vectors, [None, None]).map(NextRay::settled)
        });
    } else {
        step.rays[0] =
            one_ray(number, [first, second], stokes, plane_normal, record).map(NextRay::settled);
    }
    step
}
