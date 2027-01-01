//! What the answers of one polished hit leave: leaves, continuing rays, unresolved light.

use glam::Vec3;

use super::{
    CrystalRay, CrystalStep, HitAnswers, LeafPaths, NextRay,
    channels::{DARK, add, air_leaf, coherent_channel, mode_ray, one_ray},
    records::weighted,
};
use crate::optics::{
    polarization::StokesVector,
    raytracer::refraction::boundary::{BoundaryChannel, BoundaryChannels},
};

/// Light on its way into one of the two modes, with its side record.
#[derive(Clone, Copy)]
struct Share {
    stokes: StokesVector,
    record: Option<LeafPaths>,
}

/// The sum of two shares of one mode, its record the mean weighted by their powers; where both
/// have no power the record is the first one's.
fn merged(first: Share, second: Share) -> Share {
    Share {
        stokes: add(first.stokes, second.stokes),
        record: weighted(
            first.record,
            first.stokes.intensity(),
            second.record,
            second.stokes.intensity(),
        ),
    }
}

/// Does the bookkeeping of one polished hit of `ray` for the solver's `answers`.
///
/// It calls no solver and no sampler. A coherent ray splits into the rays 0 and 1 of the cell
/// only where `split_available` says so; a single-mode ray never splits, and the flag does not
/// change what it does.
pub(in crate::color::metrics::ledger) fn combine_hit(
    ray: &CrystalRay,
    split_available: bool,
    answers: &HitAnswers,
) -> CrystalStep {
    match *ray {
        CrystalRay::Coherent { number, record, .. } => {
            coherent_hit(number, record, split_available, answers)
        }
        CrystalRay::Mode {
            number,
            second,
            host_record,
            guest_record,
            ..
        } => mode_hit(number, second, [host_record, guest_record], answers),
    }
}

fn coherent_hit(
    number: u8,
    record: Option<LeafPaths>,
    split_available: bool,
    answers: &HitAnswers,
) -> CrystalStep {
    let incident = answers.host_in;
    let plane_normal = answers.plane_normal;
    let Some(answer) = answers.host.as_ref() else {
        return CrystalStep::lost(incident.intensity());
    };
    let mut step = CrystalStep::lost(0.0);
    step.leaves[0] = air_leaf(answer, incident, plane_normal, number, false, record);
    let [_, first, second] = answer.channels;
    if let Some(channel) = coherent_channel(answer) {
        step.rays[0] = Some(NextRay {
            ray: CrystalRay::Coherent {
                number,
                k: channel.k,
                s: channel.s,
                plane_normal,
                stokes: channel.stokes(incident),
                record,
            },
            split_available,
        });
    } else if split_available && first.is_some() && second.is_some() {
        step.rays = [(0, first), (1, second)].map(|(number, open)| -> Option<NextRay> {
            let channel = open?;
            let stokes = [channel.stokes(incident), DARK];
            mode_ray(number, channel, plane_normal, stokes, [record, record]).map(NextRay::settled)
        });
    } else {
        step.rays[0] =
            one_ray(number, [first, second], incident, plane_normal, record).map(NextRay::settled);
    }
    step
}

fn mode_hit(
    number: u8,
    second: bool,
    [host_record, guest_record]: [Option<LeafPaths>; 2],
    answers: &HitAnswers,
) -> CrystalStep {
    let (host_in, guest_in) = (answers.host_in, answers.guest_in);
    let plane_normal = answers.plane_normal;
    let Some(answer) = answers.host.as_ref() else {
        return CrystalStep::lost(host_in.intensity() + guest_in.intensity());
    };
    let guest = answers
        .guest
        .as_ref()
        .filter(|_| guest_in.intensity() > 0.0);
    // A guest without an answer is lost; a guest without light loses nothing.
    let mut step = CrystalStep::lost(if guest.is_none() {
        guest_in.intensity()
    } else {
        0.0
    });
    step.leaves = [
        air_leaf(answer, host_in, plane_normal, number, false, host_record),
        guest.and_then(|guest| air_leaf(guest, guest_in, plane_normal, number, true, guest_record)),
    ];
    if let Some(channel) = coherent_channel(answer) {
        let own = Share {
            stokes: channel.stokes(host_in),
            record: host_record,
        };
        let total = merged(own, reflected_guest(guest, guest_in, guest_record));
        step.rays[0] = Some(recohered(number, channel, plane_normal, total));
        return step;
    }
    // The host's own mode and the other one, as slots of an answer.
    let (own, other) = if second { (2, 1) } else { (1, 2) };
    let guest_coherent = guest.and_then(coherent_channel);
    let guest_channels = guest
        .filter(|_| guest_coherent.is_none())
        .map_or([None; 3], |guest| guest.channels);
    let share = |channel: Option<BoundaryChannel>, incident: StokesVector, record| Share {
        stokes: channel.map_or(DARK, |channel| channel.stokes(incident)),
        record,
    };
    // Light that changes its mode takes its record with it.
    let into_own = merged(
        share(answer.channels[own], host_in, host_record),
        share(guest_channels[own], guest_in, guest_record),
    );
    let into_other = merged(
        share(guest_channels[other], guest_in, guest_record),
        share(answer.channels[other], host_in, host_record),
    );
    // The ray keeps its mode where it can; where the host has no wave of its own mode, host
    // and guest change roles.
    let next = answer.channels[own]
        .map(|channel| (channel, false))
        .or_else(|| answer.channels[other].map(|channel| (channel, true)))
        .or_else(|| guest_channels[other].map(|channel| (channel, true)))
        .or_else(|| guest_channels[own].map(|channel| (channel, false)));
    let swapped = next.is_some_and(|(_, swapped)| swapped);
    let (host, mut rider) = if swapped {
        (into_other, into_own)
    } else {
        (into_own, into_other)
    };
    if let Some(channel) = guest_coherent {
        rider = merged(rider, share(Some(channel), guest_in, guest_record));
    }
    let ray = next.and_then(|(channel, _)| {
        mode_ray(
            number,
            channel,
            plane_normal,
            [host.stokes, rider.stokes],
            [host.record, rider.record],
        )
    });
    match ray {
        Some(ray) => step.rays[0] = Some(NextRay::settled(ray)),
        None => step.unresolved += host.stokes.intensity() + rider.stokes.intensity(),
    }
    step
}

/// The coherent ray a single-mode ray becomes along the host's coherent channel; it cannot
/// split again.
const fn recohered(
    number: u8,
    channel: BoundaryChannel,
    plane_normal: Vec3,
    total: Share,
) -> NextRay {
    NextRay::settled(CrystalRay::Coherent {
        number,
        k: channel.k,
        s: channel.s,
        plane_normal,
        stokes: total.stokes,
        record: total.record,
    })
}

/// The guest light a hit reflects back into the crystal, all of its channels together.
fn reflected_guest(
    guest: Option<&BoundaryChannels>,
    incident: StokesVector,
    record: Option<LeafPaths>,
) -> Share {
    let stokes = guest.map_or(DARK, |guest| {
        guest.channels[1..]
            .iter()
            .flatten()
            .fold(DARK, |sum, channel| add(sum, channel.stokes(incident)))
    });
    Share { stokes, record }
}
