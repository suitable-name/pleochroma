//! The cell of a birefringent stone: ray 0 is followed to its end, then ray 1.
//!
//! The crystal module says what one surface does to the light of a ray; this file takes a ray
//! from surface to surface, adds every segment to the ray's side records and writes the facet
//! sequences and the leaves. A segment runs along the ray direction, which also meets the next
//! surface; the solver and the sampler take the wave direction.
//!
//! The leaves of ray 0 and ray 1 lie in two sequences. The second one starts with a copy of the
//! entries the rays share: the entry facet, or everything up to the surface where a coherent ray
//! split. A frosted hit draws with the seed of the cell and the number of surfaces the ray has
//! met, so the two rays draw alike at the same number.

use std::ops::Range;

use glam::Vec3;

use super::{
    super::{
        super::{
            frosted::{FrostedEvent, frosted_from_inside, frosted_from_outside},
            zone_path::{Segment, add_segment_paths},
        },
        crystal::{
            CrystalRay, CrystalStep, NextRay, Rejoin, enter_crystal, frosted_entry, frosted_index,
            frosted_step, step_crystal_ray, weights_of_mode,
        },
        interface::to_plane_of_incidence,
        record::{LeafKind, LeafPaths},
    },
    Chain, Exit, Outgoing, meet_from_inside,
    reentry::Pending,
};
use crate::optics::{
    polarization::StokesVector,
    raytracer::{HitRecord, Ray, refraction::boundary::BoundaryCrystal},
};

/// Light in air on its way to a surface of the stone.
#[derive(Clone, Copy, Debug)]
pub(in crate::color::metrics::ledger) struct AirLight {
    pub(in crate::color::metrics::ledger) dir: Vec3,
    pub(in crate::color::metrics::ledger) stokes: StokesVector,
    /// The normal of the plane the vector is measured from, zero for unpolarized light.
    pub(in crate::color::metrics::ledger) plane_normal: Vec3,
}

/// What the surface at `hit` of a birefringent stone does with `light` from air: the solve of
/// a polished surface, or the answer `frosted` of the sampler for a rough one.
///
/// `rejoin` is the branch of a re-entry, `None` at the entry of a cell.
pub(in crate::color::metrics::ledger) fn crystal_from_outside(
    crystal: BoundaryCrystal,
    light: AirLight,
    hit: &HitRecord,
    frosted: Option<FrostedEvent>,
    rejoin: Option<Rejoin>,
) -> CrystalStep {
    if let Some(event) = frosted {
        return frosted_entry(light.stokes.intensity(), event, crystal, rejoin);
    }
    let previous = Some(light.plane_normal);
    let (stokes, _) = to_plane_of_incidence(light.stokes, light.dir, hit.normal, previous);
    enter_crystal(light.dir, stokes, hit, crystal, rejoin)
}

/// What the surface at `hit` does with the ray `next` from inside: the solve of a polished
/// surface, or the answer `frosted` of the sampler for a rough one.
pub(in crate::color::metrics::ledger) fn crystal_from_inside(
    next: &NextRay,
    hit: &HitRecord,
    crystal: BoundaryCrystal,
    frosted: Option<FrostedEvent>,
) -> CrystalStep {
    frosted.map_or_else(
        || step_crystal_ray(&next.ray, next.split_available, hit, crystal),
        |event| frosted_step(&next.ray, event, frosted_index(&next.ray, crystal)),
    )
}

/// Where a ray has got to.
#[derive(Clone, Copy, Debug)]
pub(super) struct Trail {
    /// The surface point it left.
    pub(super) origin: Vec3,
    /// Internal segments so far.
    pub(super) segments: u32,
    /// Path inside the stone so far, in model units.
    pub(super) len: f32,
    /// How often it has entered the stone.
    pub(super) stretches: u32,
    /// Where its facet sequence starts in the buffers.
    pub(super) path_start: usize,
    /// Whether it re-entered as light that is of neither ray of its cell's split
    /// ([`Leaf::unsplit`](super::Leaf::unsplit)). Such a ray cannot split, so the state of
    /// [`NextRay::split_available`] no longer says it.
    pub(super) unsplit: bool,
}

/// One ray of a cell on its way inside the stone.
#[derive(Clone, Copy, Debug)]
pub(super) struct Walker {
    pub(super) next: NextRay,
    pub(super) trail: Trail,
}

/// Light that meets a birefringent stone from outside: the cell ray, or a branch.
struct Arrival {
    dir: Vec3,
    stokes: StokesVector,
    /// The normal of the plane the vector is measured from, zero for unpolarized light.
    plane_normal: Vec3,
    /// At the point where it meets the stone, before it enters.
    trail: Trail,
    /// The branch it continues; `None` at the entry of the cell.
    rejoin: Option<Rejoin>,
    /// The kind of what is reflected off the stone here.
    kind: LeafKind,
}

/// The second ray of a cell while the first is followed, and the facet entries they share.
struct Waiting {
    walker: Walker,
    shared: Range<usize>,
}

impl Chain<'_, '_> {
    /// Follows the light of the cell ray `ray`, which meets the birefringent stone at `hit`.
    pub(super) fn trace_crystal(&mut self, crystal: BoundaryCrystal, ray: Ray, hit: &HitRecord) {
        let [current, second] = self.enter_from_air(crystal, ray, hit);
        let waiting = second.map(|walker| Waiting {
            walker,
            shared: 0..self.out.facets.len(),
        });
        self.walk_rays(crystal, current.as_ref(), waiting);
    }

    /// The re-entry of a branch, whose facet sequence starts at `path_start`: its crystal
    /// channels continue as one ray with the branch's number.
    pub(super) fn reenter_crystal(
        &mut self,
        crystal: BoundaryCrystal,
        pending: &Pending,
        path_start: usize,
    ) {
        let arrival = Arrival {
            dir: pending.ray.dir,
            stokes: pending.stokes,
            plane_normal: pending.plane_normal,
            trail: Trail {
                origin: pending.ray.origin + pending.hit.t * pending.ray.dir,
                segments: pending.segments,
                len: pending.len,
                stretches: pending.stretches,
                path_start,
                unsplit: pending.unsplit,
            },
            rejoin: Some(Rejoin {
                number: pending.number,
                record: self.keeps_paths.then_some(pending.record),
            }),
            kind: pending.kind,
        };
        // A re-entry starts one ray.
        let [current, _] = self.meet_crystal(crystal, &arrival, &pending.hit);
        self.walk_rays(crystal, current.as_ref(), None);
    }

    /// Follows `current` to its end, then the ray that waits.
    fn walk_rays(
        &mut self,
        crystal: BoundaryCrystal,
        first: Option<&Walker>,
        mut waiting: Option<Waiting>,
    ) {
        let mut current = first.copied();
        loop {
            while let Some(walker) = current {
                let [next, split] = self.next_surface(crystal, &walker);
                if let Some(split) = split {
                    waiting = Some(Waiting {
                        walker: split,
                        shared: walker.trail.path_start..self.out.facets.len(),
                    });
                }
                current = next;
            }
            let Some(other) = waiting.take() else {
                break;
            };
            current = Some(self.resume(other));
        }
    }

    /// Splits the cell ray at the entry facet: the reflected light is the glare leaf, and the
    /// rays that start inside are returned.
    pub(super) fn enter_from_air(
        &mut self,
        crystal: BoundaryCrystal,
        ray: Ray,
        hit: &HitRecord,
    ) -> [Option<Walker>; 2] {
        let arrival = Arrival {
            dir: ray.dir,
            stokes: StokesVector::unpolarized(1.0),
            plane_normal: Vec3::ZERO,
            trail: Trail {
                origin: ray.origin + hit.t * ray.dir,
                segments: 0,
                len: 0.0,
                stretches: 0,
                path_start: 0,
                unsplit: false,
            },
            rejoin: None,
            kind: LeafKind::Glare,
        };
        self.meet_crystal(crystal, &arrival, hit)
    }

    /// Splits `arrival` at the surface at `hit`: the reflected light leaves, and the rays that
    /// start inside are returned.
    fn meet_crystal(
        &mut self,
        crystal: BoundaryCrystal,
        arrival: &Arrival,
        hit: &HitRecord,
    ) -> [Option<Walker>; 2] {
        let Arrival {
            dir, trail, rejoin, ..
        } = *arrival;
        let frosted = self.stone.is_frosted(hit.facet_idx).then(|| {
            let cos_i = (-dir).dot(hit.normal).clamp(0.0, 1.0);
            let number = self.event_number(trail.path_start);
            frosted_from_outside(crystal.indices.y, hit.normal, dir, cos_i, self.seed, number)
        });
        self.push_facet(hit.facet_idx, frosted.is_none_or(|event| event.crossed));
        let light = AirLight {
            dir,
            stokes: arrival.stokes,
            plane_normal: arrival.plane_normal,
        };
        let mut step = crystal_from_outside(crystal, light, hit, frosted, rejoin);
        if rejoin.is_none() && self.keeps_paths {
            for next in step.rays.iter_mut().flatten() {
                next.ray.start_record(Some(LeafPaths::NONE));
            }
        }
        // What the first entry reflects is of neither ray the transmitted light splits into.
        let leaving = Trail {
            unsplit: trail.unsplit || rejoin.is_none(),
            ..trail
        };
        self.emit_step(arrival.kind, false, &step, hit, leaving);
        let inside = Trail {
            stretches: trail.stretches + 1,
            ..trail
        };
        walkers(&step, inside)
    }

    /// Takes a ray to its next surface: what leaves there is recorded, and the rays that go on
    /// are returned, the second only where a coherent ray splits.
    ///
    /// A ray below the cutoff, at its segment cap, without the cell's surface budget or
    /// without a surface ahead ends here, and what it carries is unresolved.
    pub(super) fn next_surface(
        &mut self,
        crystal: BoundaryCrystal,
        walker: &Walker,
    ) -> [Option<Walker>; 2] {
        let Walker {
            mut next,
            mut trail,
        } = *walker;
        let power = next.ray.power();
        if trail.segments >= self.limits.max_segments || power < self.limits.cutoff || !self.spend()
        {
            self.unresolved += power;
            return [None; 2];
        }
        let along = next.ray.s();
        let start = trail.origin + along * self.restart;
        let inside = Ray {
            origin: start,
            dir: along,
        };
        let Some(hit) = meet_from_inside(&self.stone, inside, self.restart) else {
            self.unresolved += power;
            return [None; 2];
        };
        trail.segments += 1;
        // From surface to surface: the restart offset is part of the path.
        let length = self.restart + hit.t;
        trail.len += length;
        let segment = Segment {
            origin: trail.origin,
            dir: along,
            length,
        };
        self.record_crystal_segment(crystal, &mut next.ray, &segment);
        let number = self.event_number(trail.path_start);
        self.push_facet(hit.facet_idx, false);
        trail.origin = start + hit.t * along;
        let frosted = self.stone.is_frosted(hit.facet_idx).then(|| {
            let index = frosted_index(&next.ray, crystal);
            self.draw_inside(&next.ray, index, &hit, number)
        });
        let step = crystal_from_inside(&next, &hit, crystal, frosted);
        // What leaves here has the state of the ray that arrives: also at the surface
        // where it splits.
        let leaving = Trail {
            unsplit: trail.unsplit || next.split_available,
            ..trail
        };
        self.emit_step(LeafKind::Refracted, true, &step, &hit, leaving);
        walkers(&step, trail)
    }

    /// What the frosted surface at `hit` does, as event `number`, with `ray` of index `index`.
    fn draw_inside(
        &self,
        ray: &CrystalRay,
        index: f32,
        hit: &HitRecord,
        number: u32,
    ) -> FrostedEvent {
        let k = ray.k();
        let cos_i = k.dot(hit.normal).clamp(0.0, 1.0);
        frosted_from_inside(index, hit.normal, k, cos_i, self.seed, number)
    }

    /// The second ray's turn: its facet sequence starts with a copy of the shared entries.
    fn resume(&mut self, waiting: Waiting) -> Walker {
        let path_start = self.out.facets.len();
        self.out.facets.extend_from_within(waiting.shared);
        let mut walker = waiting.walker;
        walker.trail.path_start = path_start;
        walker
    }

    /// The leaves of `step`, which all have the kind `kind` and left the surface from inside
    /// or not as `from_inside` says, and its unresolved share. `trail` is at the surface and
    /// says whether the light that leaves there is unsplit.
    fn emit_step(
        &mut self,
        kind: LeafKind,
        from_inside: bool,
        step: &CrystalStep,
        hit: &HitRecord,
        trail: Trail,
    ) {
        for leaf in step.leaves.iter().flatten() {
            let light = Outgoing {
                kind,
                exit: Exit {
                    at: trail.origin,
                    dir: leaf.dir,
                    stokes: leaf.stokes,
                    plane_normal: leaf.plane_normal,
                    from_inside,
                },
                len: trail.len,
                segments: trail.segments,
                stretches: trail.stretches,
                path_start: trail.path_start,
                record: leaf.record.unwrap_or(LeafPaths::NONE),
                ray: leaf.ray,
                guest: leaf.guest,
                unsplit: trail.unsplit,
            };
            self.emit(&light, hit);
        }
        self.unresolved += step.unresolved;
    }

    /// Adds `segment` to the records `ray` keeps: a coherent ray by the mean of the two modes,
    /// a single-mode ray by its own mode for the host and the other mode for the guest.
    fn record_crystal_segment(
        &self,
        crystal: BoundaryCrystal,
        ray: &mut CrystalRay,
        segment: &Segment,
    ) {
        let frame = self.stone.principal;
        let zones = self.stone.zones;
        let n = crystal.indices.y;
        match ray {
            CrystalRay::Coherent { k, record, .. } => {
                if let Some(record) = record {
                    let weights = frame.as_ref().map(|frame| frame.weights(*k, n));
                    add_segment_paths(weights, zones, segment, record);
                }
            }
            CrystalRay::Mode {
                k,
                second,
                host_record,
                guest_record,
                ..
            } => {
                for (record, mode) in [(host_record, *second), (guest_record, !*second)] {
                    if let Some(record) = record {
                        let weights = frame
                            .as_ref()
                            .map(|frame| weights_of_mode(frame, crystal, *k, n, mode));
                        add_segment_paths(weights, zones, segment, record);
                    }
                }
            }
        }
    }
}

/// The rays of `step`, each at `trail`.
fn walkers(step: &CrystalStep, trail: Trail) -> [Option<Walker>; 2] {
    step.rays
        .map(|open| open.map(|next| Walker { next, trail }))
}
