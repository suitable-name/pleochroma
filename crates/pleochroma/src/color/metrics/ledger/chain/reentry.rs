//! Light that leaves a concave stone and meets it again.
//!
//! On a stone with tools every leaf is tested against the stone before it is recorded. One that
//! meets it is held here as a pending branch and is followed when the rays of the cell have
//! ended, the one held last first. At its surface the light is split as at the entry of the
//! cell, with the branch's own vector; a branch that is followed can hold further branches.
//!
//! The list takes `WORKLIST_CAPACITY` branches. A leaf that meets the stone while it is full,
//! and one below the cutoff, are unresolved. The Ray-Traced engine lets such a leaf escape
//! into its lighting without the search instead, because a picture has to paint every pixel; a
//! figure that counted that light as returned in that direction would state what was not
//! traced.

use std::ops::Range;

use glam::Vec3;

use super::{
    super::{
        super::model::WORKLIST_CAPACITY,
        record::{FACET_PASSES, LeafKind, LeafPaths, path_facet},
    },
    Branch, Chain, Outgoing, enters_material, meet_stone,
};
use crate::optics::{
    polarization::StokesVector,
    raytracer::{HitRecord, Ray},
};

/// What the chain did, for the tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(super) struct ChainProbe {
    /// Leaves tested against the stone, in all cells traced with the same buffers.
    pub(super) stone_tests: u64,
    /// Surfaces met by the light of the last cell.
    pub(super) events: u32,
}

/// A leaf that met the stone: what it had, and where it meets the stone.
#[derive(Clone, Debug)]
pub(super) struct Pending {
    /// The ray it was tested with, from just past the surface it left.
    pub(super) ray: Ray,
    /// The surface it meets on that ray.
    pub(super) hit: HitRecord,
    pub(super) stokes: StokesVector,
    /// The normal of the plane the vector is measured from, zero for unpolarized light.
    pub(super) plane_normal: Vec3,
    /// The kind of the leaf: glare only while the light was never inside.
    pub(super) kind: LeafKind,
    /// The ray of the cell it belongs to.
    pub(super) number: u8,
    pub(super) len: f32,
    pub(super) segments: u32,
    pub(super) stretches: u32,
    pub(super) record: LeafPaths,
    /// The facet entries of the leaf's path.
    pub(super) path: Range<usize>,
    /// Whether the leaf passed through the last surface of its path.
    pub(super) from_inside: bool,
    /// Whether the leaf is from before the split of its cell; its re-entry stays so.
    pub(super) unsplit: bool,
}

/// The pending branches of one cell, last in, first out.
pub(super) struct Worklist {
    slots: [Option<Pending>; WORKLIST_CAPACITY],
    len: usize,
}

impl Worklist {
    pub(super) const fn new() -> Self {
        Self {
            slots: [const { None }; WORKLIST_CAPACITY],
            len: 0,
        }
    }

    /// Holds `branch`; `false` when the list is full.
    pub(super) fn push(&mut self, branch: Pending) -> bool {
        let Some(slot) = self.slots.get_mut(self.len) else {
            return false;
        };
        *slot = Some(branch);
        self.len += 1;
        true
    }

    /// The branch held last.
    pub(super) fn pop(&mut self) -> Option<Pending> {
        self.len = self.len.checked_sub(1)?;
        self.slots[self.len].take()
    }
}

impl Chain<'_, '_> {
    /// Tests `light` against the stone. `false` when it escapes and is a leaf. Light that
    /// meets the stone is held as a branch; it is unresolved where it is below the cutoff, the
    /// list is full, or the restart offset has stepped into the material.
    pub(super) fn hold_if_met(&mut self, light: &Outgoing) -> bool {
        #[cfg(test)]
        {
            self.out.probe.stone_tests += 1;
        }
        let exit = &light.exit;
        let ray = Ray {
            origin: exit.at + exit.dir * self.restart,
            dir: exit.dir,
        };
        let Some((hit, entering)) = meet_stone(&self.stone, ray, self.restart) else {
            return false;
        };
        let weight = exit.stokes.intensity();
        let follows = weight >= self.limits.cutoff && enters_material(&hit, entering);
        let held = follows
            && self.work.push(Pending {
                ray,
                hit,
                stokes: exit.stokes,
                plane_normal: exit.plane_normal,
                kind: light.kind,
                number: light.ray,
                len: light.len,
                segments: light.segments,
                stretches: light.stretches,
                record: light.record,
                path: light.path_start..self.out.facets.len(),
                from_inside: exit.from_inside,
                unsplit: light.unsplit,
            });
        if !held {
            self.unresolved += weight;
        }
        true
    }

    /// Follows the pending branches, the one held last first, until none is left. Once the
    /// cell's surface budget is spent, each one left is unresolved.
    pub(super) fn drain(&mut self) {
        while let Some(pending) = self.work.pop() {
            if !self.spend() {
                self.unresolved += pending.stokes.intensity();
                continue;
            }
            let path_start = self.branch_sequence(&pending);
            if let Some(crystal) = self.crystal {
                self.reenter_crystal(crystal, &pending, path_start);
            } else {
                self.reenter(&pending, path_start);
            }
        }
    }

    /// Stores the facet sequence of a branch after all others and returns where it starts: the
    /// leaf's path, its last entry flagged with the event the leaf took there.
    fn branch_sequence(&mut self, pending: &Pending) -> usize {
        let path_start = self.out.facets.len();
        self.out.facets.extend_from_within(pending.path.clone());
        if let Some(last) = self.out.facets.last_mut() {
            *last = if pending.from_inside {
                *last | FACET_PASSES
            } else {
                path_facet(*last)
            };
        }
        path_start
    }

    /// The re-entry of a branch of a singly refracting stone.
    fn reenter(&mut self, pending: &Pending, path_start: usize) {
        let arriving = Branch {
            origin: pending.ray.origin,
            dir: pending.ray.dir,
            stokes: pending.stokes,
            plane_normal: Some(pending.plane_normal),
            segments: pending.segments,
            len: pending.len,
            stretches: pending.stretches,
            record: pending.record,
            path_start,
        };
        if let Some(inside) = self.meet_from_outside(arriving, &pending.hit, pending.kind) {
            self.follow(inside);
        }
    }
}
