//! What the channels of one solve become: a leaf in air, a coherent ray or a single-mode ray.

use glam::Vec3;

use super::{CrystalLeaf, CrystalRay, LeafPaths};
use crate::optics::{
    polarization::StokesVector,
    raytracer::refraction::boundary::{BoundaryChannel, BoundaryChannels},
};

/// No light.
pub(super) const DARK: StokesVector = StokesVector::unpolarized(0.0);

/// The sum of two vectors that are measured from one plane.
pub(super) const fn add(first: StokesVector, second: StokesVector) -> StokesVector {
    StokesVector::new(
        first.i + second.i,
        first.q + second.q,
        first.u + second.u,
        first.v + second.v,
    )
}

/// The coherent crystal channel of an answer, where it has one: the solver returns both waves
/// of the crystal side as one channel without a field, in the first crystal slot.
pub(super) fn coherent_channel(answer: &BoundaryChannels) -> Option<BoundaryChannel> {
    answer.channels[1].filter(|channel| channel.field.is_none())
}

/// The leaf of the air channel of `answer` for the light `incident`.
pub(super) fn air_leaf(
    answer: &BoundaryChannels,
    incident: StokesVector,
    plane_normal: Vec3,
    number: u8,
    guest: bool,
    record: Option<LeafPaths>,
) -> Option<CrystalLeaf> {
    answer.channels[0].map(|air| CrystalLeaf {
        dir: air.k,
        stokes: air.stokes(incident),
        plane_normal,
        ray: number,
        guest,
        record,
    })
}

/// The single-mode ray along `channel` with the vectors and records of its host and its guest;
/// `None` for a channel without a field, which is no single mode.
pub(super) fn mode_ray(
    number: u8,
    channel: BoundaryChannel,
    plane_normal: Vec3,
    [host, guest]: [StokesVector; 2],
    [host_record, guest_record]: [Option<LeafPaths>; 2],
) -> Option<CrystalRay> {
    let (field, second, n) = channel.field?;
    Some(CrystalRay::Mode {
        number,
        second,
        k: channel.k,
        s: channel.s,
        plane_normal,
        carried_e: Some(field),
        n,
        host,
        guest,
        host_record,
        guest_record,
    })
}

/// The one ray of a number that two crystal channels continue as (a later split, a re-entry):
/// the channel of the larger intensity is the host, the first mode on a tie, and the other's
/// vector its guest. `None` where neither channel is open, where the air channel has all of
/// the light.
pub(super) fn one_ray(
    number: u8,
    channels: [Option<BoundaryChannel>; 2],
    incident: StokesVector,
    plane_normal: Vec3,
    record: Option<LeafPaths>,
) -> Option<CrystalRay> {
    let open = channels.map(|open| open.map(|channel| (channel, channel.stokes(incident))));
    let (host, guest) = match open {
        [Some(a), Some(b)] if b.1.intensity() > a.1.intensity() => (b, a.1),
        [Some(a), Some(b)] => (a, b.1),
        [Some(a), None] | [None, Some(a)] => (a, DARK),
        [None, None] => return None,
    };
    mode_ray(
        number,
        host.0,
        plane_normal,
        [host.1, guest],
        [record, record],
    )
}
