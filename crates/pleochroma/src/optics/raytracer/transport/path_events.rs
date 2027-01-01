//! A recorder for what one traced path did, for spectral attribution.
//!
//! [`PathEvents`] is filled by the bounce loop through a few hook calls and is never read by
//! it: with no recorder (every plain entry point) nothing here runs and no arithmetic of the
//! trace changes. The events are exactly those the metrics' own classifier cares about, so a
//! sample can be labelled windowed / returned / extinct from them (see
//! `color::metrics::attribution`).

use super::PathTermination;
use crate::{
    optics::raytracer::camera::{HitRecord, Ray},
    renderer::path_cache::{
        bounce::EventKind,
        signature::{BRANCH_SIG_SEED, branch_step},
    },
};
use glam::Vec3;

/// A facet event that left the ray outside the stone.
#[derive(Clone, Copy, Debug)]
pub struct ExitEvent {
    /// Index of the exit facet in the plane slice (tool facets follow the planes).
    pub facet: usize,
    /// The facet's outward normal (the stone's, not the ray-facing one).
    pub normal: Vec3,
    /// The ray direction after the event, outside the stone: refracted out of it, or reflected
    /// off its outside.
    pub dir: Vec3,
    /// The loop iteration of the event.
    pub bounce: u32,
}

/// How far into the stone a path got, in ascending order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum StoneStay {
    /// The path was never inside the stone.
    #[default]
    Never,
    /// The path was inside the stone at least once.
    Entered,
    /// The ray entered the stone again after an exit (concave stones).
    Reentered,
}

/// What one traced path did, as the bounce loop saw it.
#[derive(Clone, Copy, Debug)]
pub struct PathEvents {
    /// The first facet event: `(facet, entered)`. `entered` is `false` for the specular
    /// reflection off the outside of the stone (surface glare).
    pub first_facet: Option<(usize, bool)>,
    /// The first inside-to-outside transition, if the path made one. A diagnostic of its own:
    /// the label of a path comes from [`Self::final_exit`].
    pub first_exit: Option<ExitEvent>,
    /// The last facet event, while it left the ray outside the stone: the surface the path
    /// escaped from, that surface's outward normal and the direction it went. `None` while the
    /// ray is inside, so an entry clears a pending escape, and for a path that stopped outside
    /// on its way back into a concave stone ([`Self::stopped`]).
    pub final_exit: Option<ExitEvent>,
    /// The ray the loop went on with after the last facet event.
    pub onward: Option<Ray>,
    /// Whether the path was inside the stone, and whether it came back after an exit.
    pub stay: StoneStay,
    /// Facet events that left the ray inside the stone (internal reflections) before the
    /// first exit.
    pub bounces_before_exit: u32,
    /// A Henyey-Greenstein scattering event happened.
    pub scattered: bool,
    /// The fluorescence vertex fired.
    pub fluoresced: bool,
    /// Why the bounce loop stopped.
    pub termination: Option<PathTermination>,
    /// The ray direction when the path missed the stone (after an exit, or the camera ray
    /// that never hit).
    pub escaped_dir: Option<Vec3>,
    /// The two-lane branch signature of the facet events so far (`signature::branch_step`): the
    /// path cache's cover test compares its fold with a record's.
    pub signature: [u32; 2],
    /// Channel boundary solves of the path that failed in the field solve: each dropped
    /// that channel's energy at its facet event. A path with any is never reported as measured
    /// black; the attribution labels it `Invalid`.
    pub field_solve_failures: u32,
    /// The light-MIS carry the path held after each of its first [`RECORDED_CARRIES`] loop
    /// iterations, and whether the ray was inside the stone then. The carry has the GPU's
    /// `pending_light_mis` encoding: `0.0` none, negative `-pdf` a scatter chain, positive `+pdf`
    /// a ground lobe. Only `carry_len` entries are filled (an iteration that ended the path
    /// records nothing). A probe reads it (the GPU parity check).
    pub carry_log: [(f32, bool); RECORDED_CARRIES],
    /// How many entries of `carry_log` are filled.
    pub carry_len: u32,
    /// The arm each of those iterations took, beside `carry_log` and independent of the
    /// densities: the ray direction after it and its eigenmode (extraordinary or not).
    pub arm_log: [(Vec3, bool); RECORDED_CARRIES],
}

/// The number of loop iterations whose light-MIS carry a [`PathEvents`] records.
pub const RECORDED_CARRIES: usize = 8;

/// The branch-signature kind of a facet event. No variable holds it, so it is derived: a
/// transmission toggled the inside flag, anything else is the merged reflect code. Shared by this
/// recorder and the reference tracer's signature accumulator.
pub(super) const fn event_kind(inside_before: bool, inside_after: bool) -> EventKind {
    if inside_before == inside_after {
        EventKind::Reflect
    } else {
        EventKind::Transmit
    }
}

impl Default for PathEvents {
    fn default() -> Self {
        Self {
            first_facet: None,
            first_exit: None,
            final_exit: None,
            onward: None,
            stay: StoneStay::Never,
            bounces_before_exit: 0,
            scattered: false,
            fluoresced: false,
            termination: None,
            escaped_dir: None,
            signature: BRANCH_SIG_SEED,
            field_solve_failures: 0,
            carry_log: [(0.0, false); RECORDED_CARRIES],
            carry_len: 0,
            arm_log: [(Vec3::ZERO, false); RECORDED_CARRIES],
        }
    }
}

impl PathEvents {
    /// One facet event. `inside_before` is the geometric truth just before the event,
    /// `inside_after` the state after the reflect/refract decision, `dir_after` the ray
    /// direction after it and `is_ext_after` the eigenmode after it.
    pub(crate) fn facet(
        &mut self,
        bounce: u32,
        hit: HitRecord,
        inside_before: bool,
        inside_after: bool,
        dir_after: Vec3,
        is_ext_after: bool,
    ) {
        let kind = event_kind(inside_before, inside_after);
        let facet = u32::try_from(hit.facet_idx).unwrap_or(u32::MAX);
        self.signature = branch_step(self.signature, facet, kind, is_ext_after);
        if self.first_facet.is_none() {
            self.first_facet = Some((hit.facet_idx, inside_after));
        }
        if inside_after {
            self.stay = self.stay.max(StoneStay::Entered);
        }
        self.final_exit = (!inside_after).then_some(ExitEvent {
            facet: hit.facet_idx,
            normal: hit.normal,
            dir: dir_after,
            bounce,
        });
        let exited = self.first_exit.is_some();
        match (inside_before, inside_after) {
            (true, false) if !exited => {
                self.first_exit = Some(ExitEvent {
                    facet: hit.facet_idx,
                    normal: hit.normal,
                    dir: dir_after,
                    bounce,
                });
            }
            (true, true) if !exited => self.bounces_before_exit += 1,
            (false, true) if exited => self.stay = StoneStay::Reentered,
            _ => {}
        }
    }

    /// The path's ray missed everything; `dir` is its direction.
    ///
    /// The debug assertion relies on the loop invariant that a miss after bounce 0 always
    /// follows a facet event, since the ray starts outside the stone. A continuation that
    /// escapes without a facet event would break it. A bounce off a Tray Reflection's floor
    /// breaks it too, so the path cache that drives this recorder declines a Tray Reflection.
    pub(crate) const fn miss(&mut self, bounce: u32, dir: Vec3) {
        debug_assert!(
            bounce == 0 || self.first_facet.is_some(),
            "a miss after bounce 0 follows a facet event"
        );
        self.escaped_dir = Some(dir);
    }

    /// A scattering event happened.
    pub(crate) const fn scatter(&mut self) {
        self.scattered = true;
    }

    /// The fluorescence vertex fired.
    pub(crate) const fn fluoresce(&mut self) {
        self.fluoresced = true;
    }

    /// The path has had `total` channel boundary solves fail in the field solve so far (the
    /// path's own running count, read from its exit context).
    pub(crate) const fn field_solve_failed(&mut self, total: u32) {
        self.field_solve_failures = total;
    }

    /// The path continued after loop iteration `bounce` holding `signed_carry` (see
    /// `carry_log`), with the ray inside the stone or not, having taken `arm` (see `arm_log`).
    pub(crate) fn carry(
        &mut self,
        bounce: u32,
        signed_carry: f32,
        inside: bool,
        arm: (Vec3, bool),
    ) {
        let at = bounce as usize;
        if let (Some(slot), Some(taken)) = (self.carry_log.get_mut(at), self.arm_log.get_mut(at)) {
            *slot = (signed_carry, inside);
            *taken = arm;
            self.carry_len = bounce + 1;
        }
    }

    /// The loop stopped for `termination`.
    pub(crate) const fn terminated(&mut self, termination: PathTermination) {
        self.termination = Some(termination);
    }

    /// [`Self::terminated`] for a traced path, whose stone `meets_stone` asks for a ray.
    ///
    /// A path that stopped outside the stone without missing it has escaped only when its ray
    /// does not meet the stone again: else it was on its way back in, and the reason it stopped
    /// is all that is known of it.
    pub(super) fn stopped(
        &mut self,
        termination: PathTermination,
        meets_stone: impl FnOnce(Ray) -> bool,
    ) {
        self.terminated(termination);
        if termination != PathTermination::Escaped
            && self.final_exit.is_some()
            && self.onward.is_some_and(meets_stone)
        {
            self.final_exit = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(facet_idx: usize, normal: Vec3) -> HitRecord {
        HitRecord {
            t: 1.0,
            normal,
            facet_idx,
        }
    }

    #[test]
    fn an_outside_reflection_is_a_first_facet_that_did_not_enter() {
        let mut events = PathEvents::default();
        events.facet(0, hit(3, Vec3::Y), false, false, Vec3::Y, false);
        assert_eq!(events.first_facet, Some((3, false)));
        assert!(events.first_exit.is_none());
    }

    #[test]
    fn entry_reflections_exit_and_reentry_are_told_apart() {
        let mut events = PathEvents::default();
        events.facet(0, hit(1, Vec3::Y), false, true, -Vec3::Y, false);
        events.facet(1, hit(2, -Vec3::Y), true, true, Vec3::Y, false);
        events.facet(2, hit(4, Vec3::X), true, false, Vec3::X, false);
        // Later interior events do not move the first exit or the count.
        events.facet(3, hit(5, Vec3::Z), false, true, Vec3::Z, false);
        events.facet(4, hit(6, Vec3::X), true, true, Vec3::Z, false);
        events.facet(5, hit(7, Vec3::X), true, false, Vec3::X, false);
        assert_eq!(events.first_facet, Some((1, true)));
        let exit = events.first_exit.expect("the path exited");
        assert_eq!((exit.facet, exit.bounce), (4, 2));
        assert_eq!(events.bounces_before_exit, 1);
        assert_eq!(events.stay, StoneStay::Reentered);
    }

    /// Fails when the final escape is the first one, survives an entry, or a path that
    /// only met the outside counts as having been inside.
    #[test]
    fn the_final_escape_is_the_last_event_that_left_the_stone() {
        let mut events = PathEvents::default();
        events.facet(0, hit(3, Vec3::Y), false, false, Vec3::X, false);
        assert_eq!(events.stay, StoneStay::Never);
        assert_eq!(events.final_exit.map(|exit| exit.facet), Some(3));

        events.facet(1, hit(1, Vec3::Y), false, true, -Vec3::Y, false);
        assert_eq!(events.stay, StoneStay::Entered);
        assert!(events.final_exit.is_none(), "an entry clears the escape");

        events.facet(2, hit(4, Vec3::X), true, false, Vec3::Z, false);
        events.facet(3, hit(5, -Vec3::Y), false, true, -Vec3::Y, false);
        assert!(events.final_exit.is_none(), "so does a re-entry");
        events.terminated(PathTermination::HitCap);
        assert_eq!(events.termination, Some(PathTermination::HitCap));

        events.facet(4, hit(6, -Vec3::Y), true, false, -Vec3::Y, false);
        let last = events.final_exit.expect("the path left again");
        assert_eq!((last.facet, last.bounce), (6, 4));
        assert_eq!((last.normal, last.dir), (-Vec3::Y, -Vec3::Y));
        let first = events.first_exit.expect("the path had left before");
        assert_eq!((first.facet, first.normal), (4, Vec3::X));
    }

    #[test]
    fn facet_events_fold_into_the_branch_signature() {
        let mut events = PathEvents::default();
        assert_eq!(events.signature, BRANCH_SIG_SEED);
        events.facet(0, hit(1, Vec3::Y), false, true, -Vec3::Y, true);
        events.facet(1, hit(2, -Vec3::Y), true, true, Vec3::Y, false);
        let expected = branch_step(
            branch_step(BRANCH_SIG_SEED, 1, EventKind::Transmit, true),
            2,
            EventKind::Reflect,
            false,
        );
        assert_eq!(events.signature, expected);
    }

    #[test]
    fn flags_and_termination_are_recorded() {
        let mut events = PathEvents::default();
        events.scatter();
        events.fluoresce();
        events.terminated(PathTermination::RussianRoulette);
        events.miss(0, Vec3::X);
        assert!(events.scattered && events.fluoresced);
        assert_eq!(events.termination, Some(PathTermination::RussianRoulette));
        assert_eq!(events.escaped_dir, Some(Vec3::X));
    }
}
