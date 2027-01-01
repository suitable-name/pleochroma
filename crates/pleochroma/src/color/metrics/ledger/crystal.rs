//! The light of one ray of a birefringent stone, from one surface to the next.
//!
//! Every polished surface is solved by the crystal boundary solver of the Path-Traced picture,
//! and a frosted one is answered by the sampler of the figures; nothing here computes a
//! Fresnel power or an eigenmode. A [`CrystalRay`] is either coherent (both crystal waves as
//! one, with one Stokes vector) or follows the path of one mode, its host, and carries light of
//! the other mode, the guest, along that path.
//!
//! One polished hit has two halves: [`solve_hit`] makes the solver calls and [`combine_hit`]
//! does all the rest, so that the bookkeeping holds for any answer of the solver. A solve from
//! outside is [`enter_crystal`], a frosted surface [`frosted_entry`] and [`frosted_step`].
//! Each of them returns a [`CrystalStep`], in which the leaves, the continuing rays and the
//! unresolved share add up to the light that arrived.
//!
//! Whether a ray may still split into the two rays of its cell is a state of its own,
//! [`NextRay::split_available`]; the ray number does not say it.

use glam::Vec3;

use super::record::LeafPaths;
use crate::optics::{
    polarization::StokesVector,
    raytracer::{
        HitRecord,
        refraction::boundary::{BoundaryChannels, BoundaryCrystal},
    },
};

mod channels;
mod combine;
mod entry;
mod material;
mod records;
mod scatter;
mod solve;

pub(super) use combine::combine_hit;
pub(super) use entry::enter_crystal;
pub(in crate::color::metrics) use material::crystal_at;
pub(super) use material::weights_of_mode;
pub(super) use scatter::{frosted_entry, frosted_index, frosted_step};
pub(super) use solve::solve_hit;

/// One ray inside a birefringent stone.
///
/// `k` is the wave direction, `s` the ray (energy) direction and `plane_normal` the normal of
/// the plane the Stokes vectors are measured from; it is zero where they have no such plane,
/// which is the case for unpolarized light a frosted surface started. A record is `None` where
/// no side record is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CrystalRay {
    /// Both crystal waves as one.
    Coherent {
        /// The ray's number in its cell, 0 or 1.
        number: u8,
        k: Vec3,
        s: Vec3,
        plane_normal: Vec3,
        stokes: StokesVector,
        record: Option<LeafPaths>,
    },
    /// The path of one mode.
    Mode {
        /// The ray's number in its cell, 0 or 1.
        number: u8,
        /// Whether the host is the second mode: the extraordinary one of a uniaxial crystal,
        /// the slow one of a biaxial crystal.
        second: bool,
        k: Vec3,
        s: Vec3,
        plane_normal: Vec3,
        /// The field the solver reported for the host's channel; `None` before the first
        /// polished hit of a ray that a frosted surface started.
        carried_e: Option<Vec3>,
        /// The index of the host's wave.
        n: f32,
        /// Light of the host mode.
        host: StokesVector,
        /// Light of the other mode on the same path.
        guest: StokesVector,
        host_record: Option<LeafPaths>,
        guest_record: Option<LeafPaths>,
    },
}

impl CrystalRay {
    /// The ray's number in its cell.
    pub(super) const fn number(&self) -> u8 {
        match *self {
            Self::Coherent { number, .. } | Self::Mode { number, .. } => number,
        }
    }

    /// The wave direction.
    pub(super) const fn k(&self) -> Vec3 {
        match *self {
            Self::Coherent { k, .. } | Self::Mode { k, .. } => k,
        }
    }

    /// The direction the energy travels in, along which the next surface is met.
    pub(super) const fn s(&self) -> Vec3 {
        match *self {
            Self::Coherent { s, .. } | Self::Mode { s, .. } => s,
        }
    }

    /// The share of the cell's light the ray carries.
    pub(super) const fn power(&self) -> f32 {
        match *self {
            Self::Coherent { stokes, .. } => stokes.intensity(),
            Self::Mode { host, guest, .. } => host.intensity() + guest.intensity(),
        }
    }

    /// Sets the side record of a ray that was started without one (the entry of a cell).
    pub(super) const fn start_record(&mut self, start: Option<LeafPaths>) {
        match self {
            Self::Coherent { record, .. } => *record = start,
            Self::Mode {
                host_record,
                guest_record,
                ..
            } => {
                *host_record = start;
                *guest_record = start;
            }
        }
    }
}

/// A ray a step continues with, and whether it may still split.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NextRay {
    pub(super) ray: CrystalRay,
    /// `true` only for the coherent ray that entered the cell and has not split: on both
    /// outputs of a split, on every re-entry and on every single-mode ray it is `false`, and
    /// it is never set again.
    pub(super) split_available: bool,
}

impl NextRay {
    /// A ray that cannot split.
    const fn settled(ray: CrystalRay) -> Self {
        Self {
            ray,
            split_available: false,
        }
    }
}

/// Light that leaves the crystal (or is reflected off it) at one surface.
///
/// The caller names the kind of the leaf, glare or refracted, and adds what it knows of the
/// hit and of the path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CrystalLeaf {
    /// The direction the light leaves in.
    pub(super) dir: Vec3,
    /// Its Stokes vector, which a re-entry continues with.
    pub(super) stokes: StokesVector,
    /// The normal of the plane the vector is measured from, zero for unpolarized light of a
    /// frosted surface.
    pub(super) plane_normal: Vec3,
    /// The number of the ray that emitted it.
    pub(super) ray: u8,
    /// Guest light of that ray.
    pub(super) guest: bool,
    /// The side record of the light; `None` where none is kept (the glare of an entry).
    pub(super) record: Option<LeafPaths>,
}

impl CrystalLeaf {
    /// The share of the cell's light the leaf carries.
    #[cfg(test)]
    pub(super) const fn weight(&self) -> f32 {
        self.stokes.intensity()
    }
}

/// What one surface does to the light that arrives at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CrystalStep {
    /// The light that leaves: the host's (or coherent) leaf first, then the guest's.
    pub(super) leaves: [Option<CrystalLeaf>; 2],
    /// The rays that go on; the second only where a coherent ray splits or two modes start.
    pub(super) rays: [Option<NextRay>; 2],
    /// The share that neither a leaf nor a ray carries.
    pub(super) unresolved: f32,
}

impl CrystalStep {
    /// A step with no leaf and no ray, in which `unresolved` is lost.
    const fn lost(unresolved: f32) -> Self {
        Self {
            leaves: [None; 2],
            rays: [None; 2],
            unresolved,
        }
    }
}

/// The branch a re-entry continues (a concave stone).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rejoin {
    /// The number of the ray the branch's leaf belonged to (0 for the glare leaf).
    pub(super) number: u8,
    /// The side record of the branch.
    pub(super) record: Option<LeafPaths>,
}

/// What the solver answered at one polished hit of a ray, and what it was handed.
#[derive(Clone, Copy)]
pub(super) struct HitAnswers {
    /// The normal of the plane of incidence of the hit.
    pub(super) plane_normal: Vec3,
    /// The host's vector, or the coherent ray's, in the frame of the hit.
    pub(super) host_in: StokesVector,
    /// The guest's vector in the frame of the hit; no light for a coherent ray.
    pub(super) guest_in: StokesVector,
    /// The answer for the host or the coherent ray; `None` where the solver has none.
    pub(super) host: Option<BoundaryChannels>,
    /// The answer for the guest; `None` where it was not asked or the solver has none.
    pub(super) guest: Option<BoundaryChannels>,
}

/// One polished hit of a ray from inside: [`solve_hit`] and then [`combine_hit`].
pub(super) fn step_crystal_ray(
    ray: &CrystalRay,
    split_available: bool,
    hit: &HitRecord,
    crystal: BoundaryCrystal,
) -> CrystalStep {
    combine_hit(ray, split_available, &solve_hit(ray, hit, crystal))
}

#[cfg(test)]
mod tests;
