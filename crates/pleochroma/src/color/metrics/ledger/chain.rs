//! The chain of one cell: the light of its ray followed from facet to facet, every share that
//! leaves the stone recorded as a leaf.
//!
//! A singly refracting stone has one ray with its index at the figure wavelength, followed
//! here; a birefringent stone has up to two, walked in `walk` with the crystal of that
//! wavelength.
//!
//! A stone with concave tools can be met again by light that has left it. There every leaf is
//! tested against the stone, and one that meets it is not a leaf but waits in the list of
//! `reentry` until the rays of the cell have ended.
//!
//! In a singly refracting stone one Stokes vector follows the light inside. At every polished
//! hit it is rotated into the plane of incidence, a leaf takes the transmitted share and the
//! chain goes on with the reflected one. The leaf weights and the unresolved share of a cell
//! add up to its incident light.
//!
//! A frosted facet does not split the light: the one branch the `frosted` sampler draws takes
//! all of it, unpolarized. Its draws take one seed per cell from the entry point and
//! direction, and one event number per surface the light meets.
//! Unpolarized light has no plane it is measured from, so the next polished hit starts afresh.

use glam::Vec3;

use super::{
    super::{
        frosted::{frosted_from_inside, frosted_from_outside, path_seed},
        model::{
            CHAIN_CUTOFF, CHAIN_MAX_SEGMENTS, CHAIN_MAX_SURFACE_EVENTS, DOWN_FACING_Y,
            RESTART_SHARE,
        },
        prepared::PreparedEval,
        stone_arena::StoneArena,
        zone_path::{Segment, add_segment_paths},
    },
    interface::{InterfaceHit, mirrored, reflected, to_plane_of_incidence, transmitted},
    record::{Leaf, LeafKind, LeafPaths, facet_entry, surfaces_fit},
};
use crate::optics::{
    polarization::StokesVector,
    raytracer::{
        HitRecord, Ray, intersect_stone::intersect_stone_soa_side_past,
        refraction::boundary::BoundaryCrystal,
    },
};

mod reentry;
mod walk;

use reentry::Worklist;
pub(super) use walk::{AirLight, crystal_from_inside, crystal_from_outside};

/// The surface `ray` meets next, and on a stone with tools whether it enters the material
/// there.
///
/// A surface within `restart`, the offset the ray was started at, is the one it left. The
/// offset grows with the stone, so a stone of any size is met alike.
pub(super) fn meet_stone(
    stone: &StoneArena<'_>,
    ray: Ray,
    restart: f32,
) -> Option<(HitRecord, Option<bool>)> {
    let planes = stone.plane_soa;
    intersect_stone_soa_side_past(ray, planes, planes.len(), stone.tools, restart)
}

/// The surface a ray inside the stone meets next; `None` where it meets none, or where the
/// intersection says that the stretch up to it lies outside the material (the restart offset
/// stepped over a surface where two lie that close).
pub(super) fn meet_from_inside(
    stone: &StoneArena<'_>,
    ray: Ray,
    restart: f32,
) -> Option<HitRecord> {
    let (hit, entering) = meet_stone(stone, ray, restart)?;
    (entering != Some(true) && hit.t.is_finite() && hit.normal.is_finite()).then_some(hit)
}

/// Whether the meeting `hit` of light that left a concave stone is an entry into it.
pub(super) fn enters_material(hit: &HitRecord, entering: Option<bool>) -> bool {
    entering == Some(true) && hit.t.is_finite() && hit.normal.is_finite()
}

/// Where a chain gives up.
#[derive(Clone, Copy, Debug)]
struct ChainLimits {
    /// Light below this share of the cell's incident light is not followed.
    cutoff: f32,
    /// The most internal segments of one chain.
    max_segments: u32,
    /// The most surfaces the light of one cell meets, from inside and from outside, all its
    /// rays and branches together.
    max_events: u32,
}

/// The limits of every figure.
const FIGURE_LIMITS: ChainLimits = ChainLimits {
    cutoff: CHAIN_CUTOFF,
    max_segments: CHAIN_MAX_SEGMENTS,
    max_events: CHAIN_MAX_SURFACE_EVENTS,
};

/// What the chain of one cell writes, reused from cell to cell.
#[derive(Debug)]
pub(super) struct CellBuffers {
    /// Whether the sink asks for side records (`LedgerSink::wants_paths`).
    wants_paths: bool,
    /// The leaves of the cell, in chain order.
    pub(super) leaves: Vec<Leaf>,
    /// Empty, or one side record per leaf.
    pub(super) paths: Vec<LeafPaths>,
    /// The facet entries the paths of the leaves lie in.
    pub(super) facets: Vec<u16>,
    /// Test probe: what the chain did.
    #[cfg(test)]
    probe: reentry::ChainProbe,
}

impl CellBuffers {
    /// Empty buffers for a sink that wants side records or does not.
    pub(super) const fn new(wants_paths: bool) -> Self {
        Self {
            wants_paths,
            leaves: Vec::new(),
            paths: Vec::new(),
            facets: Vec::new(),
            #[cfg(test)]
            probe: reentry::ChainProbe {
                stone_tests: 0,
                events: 0,
            },
        }
    }
}

/// How the chain of a cell ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CellOutcome {
    /// The ray misses the stone.
    Miss,
    /// The ray meets the stone; the buffers hold its leaves.
    Traced {
        /// The share of the incident light that no leaf carries.
        unresolved: f32,
    },
}

/// Light on its way: from a point, along a direction, with what it has been through.
#[derive(Clone, Copy)]
struct Branch {
    /// The surface point it left, or the start of the cell's ray.
    origin: Vec3,
    dir: Vec3,
    stokes: StokesVector,
    /// The normal of the plane the vector is measured from; `None` before the first polished
    /// hit and after a frosted one.
    plane_normal: Option<Vec3>,
    /// Internal segments so far.
    segments: u32,
    /// Path inside the stone so far, in model units.
    len: f32,
    /// How often it has entered the stone.
    stretches: u32,
    record: LeafPaths,
    /// Where its facet sequence starts in the buffers.
    path_start: usize,
}

/// What a surface sends out of the stone.
struct Exit {
    /// The point the light leaves from.
    at: Vec3,
    dir: Vec3,
    stokes: StokesVector,
    /// The normal of the plane the vector is measured from, zero for unpolarized light.
    plane_normal: Vec3,
    /// Whether the light came from inside and passes through the surface; else it is
    /// reflected off the outside.
    from_inside: bool,
}

/// Light that leaves the stone at a surface, as [`Chain::emit`] records it, with all a branch
/// needs where it meets the stone again.
struct Outgoing {
    kind: LeafKind,
    exit: Exit,
    /// Path inside the stone so far, in model units.
    len: f32,
    /// Internal segments so far.
    segments: u32,
    /// How often the light has entered the stone.
    stretches: u32,
    /// Where its facet sequence starts in the buffers.
    path_start: usize,
    record: LeafPaths,
    ray: u8,
    guest: bool,
    /// Whether the light is of neither ray of its cell's split ([`Leaf::unsplit`]).
    unsplit: bool,
}

impl Branch {
    /// The light of this branch that leaves as `exit` says.
    const fn leaving(&self, kind: LeafKind, exit: Exit) -> Outgoing {
        Outgoing {
            kind,
            exit,
            len: self.len,
            segments: self.segments,
            stretches: self.stretches,
            path_start: self.path_start,
            record: self.record,
            ray: 0,
            guest: false,
            unsplit: false,
        }
    }
}

/// The state of the chain of one cell.
struct Chain<'a, 'b> {
    stone: StoneArena<'a>,
    /// The crystal of a birefringent stone at the figure wavelength.
    crystal: Option<BoundaryCrystal>,
    /// The index of a singly refracting stone at the figure wavelength.
    index: f32,
    /// How far past a hit the next segment starts.
    restart: f32,
    limits: ChainLimits,
    /// Whether side records are filled.
    keeps_paths: bool,
    /// The seed of the cell's frosted draws; 0 and unused for a stone without frosting.
    seed: u32,
    out: &'b mut CellBuffers,
    unresolved: f32,
    /// Surfaces met so far, against [`ChainLimits::max_events`].
    events: u32,
    /// The leaves that met the stone again and wait to be followed.
    work: Worklist,
}

/// Follows the light of the cell ray `ray` through the stone of `eval`.
///
/// The buffers are cleared first. Panics on a stone with more surfaces than a facet entry can
/// name.
pub(super) fn trace_cell(
    eval: &PreparedEval<'_>,
    ray: Ray,
    buffers: &mut CellBuffers,
) -> CellOutcome {
    trace_within(FIGURE_LIMITS, eval, ray, buffers)
}

/// [`trace_cell`] with chains of at most `max_segments` internal segments, for tests that need
/// a real trace whose light is still under way.
#[cfg(test)]
pub(super) fn trace_cell_within_segments(
    max_segments: u32,
    eval: &PreparedEval<'_>,
    ray: Ray,
    buffers: &mut CellBuffers,
) -> CellOutcome {
    let limits = ChainLimits {
        max_segments,
        ..FIGURE_LIMITS
    };
    trace_within(limits, eval, ray, buffers)
}

/// [`trace_cell`] with the limits the chain stops at.
fn trace_within(
    limits: ChainLimits,
    eval: &PreparedEval<'_>,
    ray: Ray,
    buffers: &mut CellBuffers,
) -> CellOutcome {
    buffers.leaves.clear();
    buffers.paths.clear();
    buffers.facets.clear();
    let mut chain = Chain::new(limits, eval, buffers);
    let Some(hit) = chain.stone.intersect(ray) else {
        return CellOutcome::Miss;
    };
    if !chain.stone.finishes.is_empty() {
        chain.seed = path_seed(ray.origin + hit.t * ray.dir, ray.dir);
    }
    if !chain.spend() {
        // Not even the entry is met.
        chain.unresolved = 1.0;
    } else if let Some(crystal) = chain.crystal {
        chain.trace_crystal(crystal, ray, &hit);
    } else {
        let arriving = Branch {
            origin: ray.origin,
            dir: ray.dir,
            stokes: StokesVector::unpolarized(1.0),
            plane_normal: None,
            segments: 0,
            len: 0.0,
            stretches: 0,
            record: LeafPaths::NONE,
            path_start: 0,
        };
        if let Some(inside) = chain.meet_from_outside(arriving, &hit, LeafKind::Glare) {
            chain.follow(inside);
        }
    }
    chain.drain();
    #[cfg(test)]
    {
        chain.out.probe.events = chain.events;
    }
    CellOutcome::Traced {
        unresolved: chain.unresolved,
    }
}

impl<'a, 'b> Chain<'a, 'b> {
    fn new(limits: ChainLimits, eval: &'a PreparedEval<'_>, out: &'b mut CellBuffers) -> Self {
        let stone = eval.stone_with_principal();
        assert!(
            surfaces_fit(stone.plane_soa.len(), stone.tools.len()),
            "a facet entry names every surface of the stone"
        );
        Self {
            stone,
            crystal: eval.crystal(),
            index: eval.nd(),
            restart: RESTART_SHARE * eval.outline().half_width(),
            limits,
            keeps_paths: out.wants_paths && (stone.principal.is_some() || stone.zones.is_some()),
            seed: 0,
            out,
            unresolved: 0.0,
            events: 0,
            work: Worklist::new(),
        }
    }

    /// Takes one surface meeting from the cell's budget; `false` when it is spent.
    const fn spend(&mut self) -> bool {
        if self.events >= self.limits.max_events {
            return false;
        }
        self.events += 1;
        true
    }

    /// Splits light that meets the stone from outside at `hit`: the reflected share is a leaf
    /// of `kind`, the transmitted share is returned to be followed inside. A frosted surface
    /// sends all of it one of the two ways.
    fn meet_from_outside(
        &mut self,
        arriving: Branch,
        hit: &HitRecord,
        kind: LeafKind,
    ) -> Option<Branch> {
        let point = arriving.origin + hit.t * arriving.dir;
        if self.stone.is_frosted(hit.facet_idx) {
            return self.scatter_from_outside(arriving, hit, point, kind);
        }
        self.push_facet(hit.facet_idx, true);
        let (stokes, plane_normal) = to_plane_of_incidence(
            arriving.stokes,
            arriving.dir,
            hit.normal,
            arriving.plane_normal,
        );
        let (split, refracted) = InterfaceHit::entering(arriving.dir, hit.normal, self.index);
        let glare = arriving.leaving(
            kind,
            Exit {
                at: point,
                dir: mirrored(arriving.dir, hit.normal),
                stokes: reflected(stokes, split),
                plane_normal,
                from_inside: false,
            },
        );
        self.emit(&glare, hit);
        // Without a refracted direction the reflected leaf has all of the light.
        refracted.map(|dir| Branch {
            origin: point,
            dir,
            stokes: transmitted(stokes, split),
            plane_normal: Some(plane_normal),
            stretches: arriving.stretches + 1,
            ..arriving
        })
    }

    /// [`Self::meet_from_outside`] at a frosted surface, met at `point`.
    fn scatter_from_outside(
        &mut self,
        arriving: Branch,
        hit: &HitRecord,
        point: Vec3,
        kind: LeafKind,
    ) -> Option<Branch> {
        let cos_i = (-arriving.dir).dot(hit.normal).clamp(0.0, 1.0);
        let number = self.event_number(arriving.path_start);
        let event = frosted_from_outside(
            self.index,
            hit.normal,
            arriving.dir,
            cos_i,
            self.seed,
            number,
        );
        self.push_facet(hit.facet_idx, event.crossed);
        let power = arriving.stokes.intensity();
        if !event.crossed {
            let rough = Exit {
                at: point,
                dir: event.dir,
                stokes: StokesVector::unpolarized(power),
                plane_normal: Vec3::ZERO,
                from_inside: false,
            };
            self.emit(&arriving.leaving(kind, rough), hit);
            return None;
        }
        Some(Branch {
            origin: point,
            dir: event.dir,
            stokes: StokesVector::unpolarized(power),
            plane_normal: None,
            stretches: arriving.stretches + 1,
            ..arriving
        })
    }

    /// A frosted surface met from inside, as event `number` of the path. `true` when the light
    /// stays in the stone and `branch` now carries it; else all of it left as a leaf.
    fn scatter_inside(&mut self, branch: &mut Branch, hit: &HitRecord, number: u32) -> bool {
        let cos_i = branch.dir.dot(hit.normal).clamp(0.0, 1.0);
        let event =
            frosted_from_inside(self.index, hit.normal, branch.dir, cos_i, self.seed, number);
        let power = branch.stokes.intensity();
        if event.crossed {
            let rough = Exit {
                at: branch.origin,
                dir: event.dir,
                stokes: StokesVector::unpolarized(power),
                plane_normal: Vec3::ZERO,
                from_inside: true,
            };
            self.emit(&branch.leaving(LeafKind::Refracted, rough), hit);
            return false;
        }
        branch.dir = event.dir;
        branch.stokes = StokesVector::unpolarized(power);
        branch.plane_normal = None;
        true
    }

    /// The number of surfaces met by the light whose facet sequence starts at `path_start`: the
    /// event number of the next one for the frosted draws, 0 at the entry and `k + 1` at
    /// interior hit `k`.
    fn event_number(&self, path_start: usize) -> u32 {
        u32::try_from(self.out.facets.len() - path_start).unwrap_or(u32::MAX)
    }

    /// Follows light inside the stone until it leaves through a frosted surface, is below the
    /// cutoff, has run its segments or the cell's surface budget, or meets no facet; in the
    /// last four cases what it then carries is unresolved.
    fn follow(&mut self, mut branch: Branch) {
        loop {
            if branch.segments >= self.limits.max_segments || !self.spend() {
                break;
            }
            let start = branch.origin + branch.dir * self.restart;
            let inside = Ray {
                origin: start,
                dir: branch.dir,
            };
            let Some(hit) = meet_from_inside(&self.stone, inside, self.restart) else {
                break;
            };
            branch.segments += 1;
            // From surface to surface: the restart offset is part of the path.
            let length = self.restart + hit.t;
            branch.len += length;
            self.record_segment(&mut branch, length);
            let number = self.event_number(branch.path_start);
            self.push_facet(hit.facet_idx, false);
            branch.origin = start + hit.t * branch.dir;
            if self.stone.is_frosted(hit.facet_idx) {
                if self.scatter_inside(&mut branch, &hit, number) {
                    continue;
                }
                return;
            }
            let (stokes, plane_normal) =
                to_plane_of_incidence(branch.stokes, branch.dir, hit.normal, branch.plane_normal);
            let (split, refracted) = InterfaceHit::leaving(branch.dir, hit.normal, self.index);
            if let Some(dir) = refracted {
                let out = Exit {
                    at: branch.origin,
                    dir,
                    stokes: transmitted(stokes, split),
                    plane_normal,
                    from_inside: true,
                };
                self.emit(&branch.leaving(LeafKind::Refracted, out), &hit);
            }
            branch.dir = mirrored(branch.dir, hit.normal);
            branch.stokes = reflected(stokes, split);
            branch.plane_normal = Some(plane_normal);
            if refracted.is_some() && branch.stokes.intensity() < self.limits.cutoff {
                break;
            }
        }
        self.unresolved += branch.stokes.intensity();
    }

    /// Adds the segment of `length` that starts at the branch's surface point to its side
    /// record.
    fn record_segment(&self, branch: &mut Branch, length: f32) {
        if !self.keeps_paths {
            return;
        }
        let weights = self
            .stone
            .principal
            .as_ref()
            .map(|frame| frame.weights(branch.dir, self.index));
        let segment = Segment {
            origin: branch.origin,
            dir: branch.dir,
            length,
        };
        add_segment_paths(weights, self.stone.zones, &segment, &mut branch.record);
    }

    fn push_facet(&mut self, surface: usize, passes: bool) {
        let entry = facet_entry(surface, passes).expect("the chain asserted that surfaces fit");
        self.out.facets.push(entry);
    }

    /// Records `light` that leaves the stone at `hit`, with the path up to the last facet
    /// entry. A leaf that cannot be recorded (a direction that is not one, a path too long to
    /// address) is unresolved. On a stone with tools, light that meets the stone again is no
    /// leaf: it is held as a branch, or unresolved where it cannot be.
    fn emit(&mut self, light: &Outgoing, hit: &HitRecord) {
        let weight = light.exit.stokes.intensity();
        let cosine = Leaf::outgoing_cosine(light.exit.dir, hit.normal);
        let exit_facet = u16::try_from(hit.facet_idx).ok();
        let start = u16::try_from(light.path_start).ok();
        let length = u16::try_from(self.out.facets.len() - light.path_start).ok();
        let (Some(exit_cos), Some(exit_facet), Some(path_start), Some(path_len)) =
            (cosine, exit_facet, start, length)
        else {
            self.unresolved += weight;
            return;
        };
        if !self.stone.tools.is_empty() && self.hold_if_met(light) {
            return;
        }
        self.out.leaves.push(Leaf {
            dir: light.exit.dir,
            weight,
            exit_cos,
            len: light.len,
            exit_facet,
            // Every entry is followed by one segment that ends in no reflection.
            reflections: u8::try_from(light.segments.saturating_sub(light.stretches))
                .unwrap_or(u8::MAX),
            kind: light.kind,
            down_facing: hit.normal.y < DOWN_FACING_Y,
            ray: light.ray,
            guest: light.guest,
            unsplit: light.unsplit,
            path_start,
            path_len,
        });
        if self.keeps_paths {
            self.out.paths.push(light.record);
        }
    }
}

#[cfg(test)]
mod tests;
