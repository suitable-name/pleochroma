//! The dispersion of a leaf: its path followed again at the two wavelengths of Fire.
//!
//! A re-trace starts with the cell's ray and takes, surface by surface, the events the path of
//! the leaf names ([`path_events`]): it passes through or is reflected, whatever share of the
//! light the surface would give that way at the other wavelength. It meets the surfaces,
//! refracts, solves the crystal and draws the frosted surfaces with the chain's own steps, at
//! the chain's restart offset, so at the figure wavelength it gives the leaf's own direction
//! bit for bit.
//!
//! A frosted surface is drawn again with the cell's seed and the number of surfaces met before
//! it, so both wavelengths meet the same micro-normal.
//!
//! The leaf has no spread (it is unpaired) where a re-trace meets another surface than the
//! path names or none, where a passage does not exist (total reflection), where the crystal
//! solver has no answer or the leaf's ray cannot be told apart, and where light that shall
//! have left a concave stone meets it again.
//!
//! In a birefringent stone the re-trace follows the ray with the leaf's number, whatever mode
//! hosts it. A guest leaf takes the spread of the host leaf of its hit, which is the leaf of
//! the same ray with the same path: the re-trace reads the host's direction at the last
//! surface.

use glam::Vec3;

use super::{
    super::{
        frosted::{FrostedEvent, frosted_going, path_seed},
        model::RESTART_SHARE,
        prepared::{Optics, PreparedEval},
        stone_arena::StoneArena,
    },
    chain::{
        AirLight, crystal_from_inside, crystal_from_outside, enters_material, meet_from_inside,
        meet_stone,
    },
    crystal::{CrystalStep, NextRay, Rejoin, frosted_index},
    frame::separation_deg,
    interface::{InterfaceHit, mirrored},
    record::{Leaf, PathEvent, path_events},
};
use crate::{
    cast::f64_to_f32,
    optics::{
        polarization::StokesVector,
        raytracer::{HitRecord, Ray, refraction::boundary::BoundaryCrystal},
    },
};

/// The most places of one path where a re-entered branch may have started as a host or as a
/// guest leaf and both are tried.
const MAX_BRANCH_CHOICES: u32 = 8;

/// The chain's step of a ray at a surface it meets from inside a crystal.
type InsideStep = fn(&NextRay, &HitRecord, BoundaryCrystal, Option<FrostedEvent>) -> CrystalStep;

/// The path of one leaf, ready to be followed at any optics.
#[derive(Clone, Copy)]
struct Replay<'s, 'p> {
    stone: StoneArena<'s>,
    /// How far past a hit the next segment starts.
    restart: f32,
    /// The seed of the cell's frosted draws.
    seed: u32,
    cell_ray: Ray,
    path: &'p [u16],
    /// The number of the leaf's ray in its cell.
    ray: u8,
    inside_step: InsideStep,
}

/// The followed light between two surfaces.
///
/// The ray inside a crystal is much larger than the other two, so it is not held here: the
/// path is followed with one slot for it, which [`Light::Crystal`] stands for.
#[derive(Clone, Copy)]
enum Light {
    Air(AirLight),
    /// Inside a singly refracting stone, along this direction.
    Single(Vec3),
    /// Inside a crystal, as the ray in the slot.
    Crystal,
}

/// What a surface of the path leaves of the followed light.
enum Met {
    /// It goes on as this.
    Goes(Light),
    /// It is in air: the host's (or only) light and the guest's, where they exist.
    Out {
        host: Option<AirLight>,
        guest: Option<AirLight>,
    },
}

/// The light that leaves at the last surface of a path.
#[derive(Clone, Copy, Debug)]
struct Exits {
    /// The point it leaves from.
    at: Vec3,
    /// The direction of the host's (or only) leaf there.
    host: Option<Vec3>,
    /// The direction of the guest leaf there.
    guest: Option<Vec3>,
}

/// The angle in degrees between the directions in which `leaf` would leave at the two
/// wavelengths of Fire; `Some(0.0)` where both leave alike.
///
/// `cell_ray` is the ray of the leaf's cell and `path` the leaf's path in it, both of a trace
/// of the stone of `eval`, whose geometry `stone` is. `None` for a leaf that is unpaired (see
/// the module docs).
pub(in crate::color::metrics) fn leaf_dispersion(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    cell_ray: Ray,
    leaf: &Leaf,
    path: &[u16],
) -> Option<f32> {
    #[cfg(test)]
    eval.note_leaf_retrace();
    let replay = Replay::new(stone, eval, cell_ray, leaf.ray, path)?;
    let branches = replay.guest_branches(eval.figure_optics(), leaf)?;
    let [blue, red] = eval.fire_optics();
    let blue = replay.host_exit(blue, branches)?;
    let red = replay.host_exit(red, branches)?;
    Some(f64_to_f32(separation_deg(blue, red)))
}

impl<'s, 'p> Replay<'s, 'p> {
    /// `None` for a cell ray that misses a stone with frosted surfaces.
    fn new(
        stone: StoneArena<'s>,
        eval: &PreparedEval<'_>,
        cell_ray: Ray,
        ray: u8,
        path: &'p [u16],
    ) -> Option<Self> {
        let seed = if stone.finishes.is_empty() {
            0
        } else {
            let hit = stone.intersect(cell_ray)?;
            path_seed(cell_ray.origin + hit.t * cell_ray.dir, cell_ray.dir)
        };
        Some(Self {
            stone,
            restart: RESTART_SHARE * eval.outline().half_width(),
            seed,
            cell_ray,
            path,
            ray,
            inside_step: crystal_from_inside,
        })
    }

    /// Which leaf, host or guest, each re-entered branch on the way to `leaf` started as, one
    /// bit per passage out of the stone before the end (set: the guest's). Read at the
    /// `figure` optics the leaf was traced with: the choice that gives the leaf's direction
    /// bit for bit. `None` where no choice does.
    fn guest_branches(&self, figure: Optics, leaf: &Leaf) -> Option<u32> {
        let choices = if figure.crystal.is_some() {
            self.passages_out_before_the_end()
        } else {
            0
        };
        if choices == 0 {
            return Some(0);
        }
        if choices > MAX_BRANCH_CHOICES {
            return None;
        }
        let bits = |dir: Vec3| dir.to_array().map(f32::to_bits);
        (0..1_u32 << choices).find(|&branches| {
            self.retrace(figure, branches)
                .and_then(|exits| if leaf.guest { exits.guest } else { exits.host })
                .is_some_and(|dir| bits(dir) == bits(leaf.dir))
        })
    }

    fn passages_out_before_the_end(&self) -> u32 {
        let before = self.path.len().saturating_sub(1);
        let mut inside = false;
        let mut out = 0;
        for (_, event) in path_events(self.path).take(before) {
            if event == PathEvent::Passes {
                out += u32::from(inside);
                inside = !inside;
            }
        }
        out
    }

    /// The direction in which the host's (or only) leaf of the last surface leaves at
    /// `optics`; `None` where the path cannot be followed, the leaf does not exist, or its
    /// light meets a concave stone again.
    fn host_exit(&self, optics: Optics, branches: u32) -> Option<Vec3> {
        let exits = self.retrace(optics, branches)?;
        let dir = exits.host?;
        let onward = Ray {
            origin: exits.at + dir * self.restart,
            dir,
        };
        let free =
            self.stone.tools.is_empty() || meet_stone(&self.stone, onward, self.restart).is_none();
        free.then_some(dir)
    }

    /// Follows the path at `optics` to its last surface, taking the guest leaf where a bit of
    /// `branches` says so.
    fn retrace(&self, optics: Optics, branches: u32) -> Option<Exits> {
        let mut point = self.cell_ray.origin;
        let mut light = Light::Air(AirLight {
            dir: self.cell_ray.dir,
            stokes: StokesVector::unpolarized(1.0),
            plane_normal: Vec3::ZERO,
        });
        let mut crystal_ray: Option<NextRay> = None;
        let mut left = 0_u32;
        let last = self.path.len().checked_sub(1)?;
        for (at, (surface, event)) in path_events(self.path).enumerate() {
            let number = u32::try_from(at).ok()?;
            let (met_at, hit) = self.next_hit(point, light, crystal_ray.as_ref(), number)?;
            if hit.facet_idx != usize::from(surface) {
                return None;
            }
            point = met_at;
            let passes = event == PathEvent::Passes;
            let from_stone = !matches!(light, Light::Air(_));
            let slot = &mut crystal_ray;
            let met = match light {
                Light::Air(air) => self.met_in_air(optics, air, &hit, passes, number, slot)?,
                Light::Single(dir) => self.met_in_single(optics, dir, &hit, passes, number)?,
                Light::Crystal => self.met_in_crystal(optics, &hit, passes, number, slot)?,
            };
            match met {
                Met::Goes(next) => light = next,
                Met::Out { host, guest } if at == last => {
                    return Some(Exits {
                        at: point,
                        host: host.map(|air| air.dir),
                        guest: guest.map(|air| air.dir),
                    });
                }
                Met::Out { host, guest } => {
                    let chosen = branches.checked_shr(left).unwrap_or(0);
                    let takes_guest = from_stone && chosen & 1 == 1;
                    left += u32::from(from_stone);
                    light = Light::Air(if takes_guest { guest? } else { host? });
                }
            }
        }
        None
    }

    /// The surface the light that left `from` meets next, and the point where it meets it.
    fn next_hit(
        &self,
        from: Vec3,
        light: Light,
        crystal_ray: Option<&NextRay>,
        number: u32,
    ) -> Option<(Vec3, HitRecord)> {
        let onward = |dir: Vec3| Ray {
            origin: from + dir * self.restart,
            dir,
        };
        let (ray, hit) = match light {
            Light::Air(_) if number == 0 => (self.cell_ray, self.stone.intersect(self.cell_ray)?),
            Light::Air(air) => {
                let ray = onward(air.dir);
                let (hit, entering) = meet_stone(&self.stone, ray, self.restart)?;
                if !enters_material(&hit, entering) {
                    return None;
                }
                (ray, hit)
            }
            Light::Single(dir) => {
                let ray = onward(dir);
                (ray, meet_from_inside(&self.stone, ray, self.restart)?)
            }
            Light::Crystal => {
                let ray = onward(crystal_ray?.ray.s());
                (ray, meet_from_inside(&self.stone, ray, self.restart)?)
            }
        };
        Some((ray.origin + hit.t * ray.dir, hit))
    }

    /// The frosted event of the surface at `hit`, the `number`-th of the path, for a wave
    /// along `incident`; `None` for a polished surface.
    fn rough(
        &self,
        inside: bool,
        hit: &HitRecord,
        (index, incident): (f32, Vec3),
        passes: bool,
        number: u32,
    ) -> Option<FrostedEvent> {
        self.stone.is_frosted(hit.facet_idx).then(|| {
            let draws = (self.seed, number);
            frosted_going(inside, index, (hit.normal, incident), draws, passes)
        })
    }

    /// What the surface does with light that meets it from air; a ray that goes on inside a
    /// crystal is put into `slot`.
    fn met_in_air(
        &self,
        optics: Optics,
        air: AirLight,
        hit: &HitRecord,
        passes: bool,
        number: u32,
        slot: &mut Option<NextRay>,
    ) -> Option<Met> {
        // The chain samples a rough surface of a crystal from air with its middle index.
        let index = optics
            .crystal
            .map_or(optics.index, |crystal| crystal.indices.y);
        let frosted = self.rough(false, hit, (index, air.dir), passes, number);
        if frosted.is_some_and(|event| event.crossed != passes) {
            return None;
        }
        let Some(crystal) = optics.crystal else {
            let dir = match frosted {
                Some(event) => event.dir,
                None if passes => InterfaceHit::entering(air.dir, hit.normal, optics.index).1?,
                None => mirrored(air.dir, hit.normal),
            };
            return Some(if passes {
                Met::Goes(Light::Single(dir))
            } else {
                Met::Out {
                    host: Some(unpolarized(dir)),
                    guest: None,
                }
            });
        };
        let rejoin = (number > 0).then_some(Rejoin {
            number: self.ray,
            record: None,
        });
        let step = crystal_from_outside(crystal, air, hit, frosted, rejoin);
        if passes {
            *slot = Some(self.follow(&step.rays)?);
            Some(Met::Goes(Light::Crystal))
        } else {
            Some(out_of(&step))
        }
    }

    /// What the surface does with light along `dir` inside a singly refracting stone.
    fn met_in_single(
        &self,
        optics: Optics,
        dir: Vec3,
        hit: &HitRecord,
        passes: bool,
        number: u32,
    ) -> Option<Met> {
        let frosted = self.rough(true, hit, (optics.index, dir), passes, number);
        if frosted.is_some_and(|event| event.crossed != passes) {
            return None;
        }
        let next = match frosted {
            Some(event) => event.dir,
            None if passes => InterfaceHit::leaving(dir, hit.normal, optics.index).1?,
            None => mirrored(dir, hit.normal),
        };
        Some(if passes {
            Met::Out {
                host: Some(unpolarized(next)),
                guest: None,
            }
        } else {
            Met::Goes(Light::Single(next))
        })
    }

    /// What the surface does with the crystal ray in `slot`; the ray that goes on inside
    /// takes its place there.
    fn met_in_crystal(
        &self,
        optics: Optics,
        hit: &HitRecord,
        passes: bool,
        number: u32,
        slot: &mut Option<NextRay>,
    ) -> Option<Met> {
        let next = slot.as_ref()?;
        let crystal = optics.crystal?;
        let wave = (frosted_index(&next.ray, crystal), next.ray.k());
        let frosted = self.rough(true, hit, wave, passes, number);
        if frosted.is_some_and(|event| event.crossed != passes) {
            return None;
        }
        let step = (self.inside_step)(next, hit, crystal, frosted);
        if passes {
            Some(out_of(&step))
        } else {
            *slot = Some(self.follow(&step.rays)?);
            Some(Met::Goes(Light::Crystal))
        }
    }

    /// The ray of a step that goes on towards the leaf: the coherent ray that has not split
    /// yet, else the ray with the leaf's number.
    fn follow(&self, rays: &[Option<NextRay>; 2]) -> Option<NextRay> {
        rays.iter()
            .flatten()
            .find(|next| next.split_available || next.ray.number() == self.ray)
            .copied()
    }
}

/// Light in air along `dir` in a singly refracting stone, where nothing reads its vector.
const fn unpolarized(dir: Vec3) -> AirLight {
    AirLight {
        dir,
        stokes: StokesVector::unpolarized(1.0),
        plane_normal: Vec3::ZERO,
    }
}

/// The leaves of `step` as light in air.
fn out_of(step: &CrystalStep) -> Met {
    let [host, guest] = step.leaves.map(|leaf| {
        leaf.map(|leaf| AirLight {
            dir: leaf.dir,
            stokes: leaf.stokes,
            plane_normal: leaf.plane_normal,
        })
    });
    Met::Out { host, guest }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_crystal;
