//! The attribution recorder's hook points on the bounce loop's [`PathState`].
//!
//! A child module of `bounce_body` so the hooks read the loop's private state; each one is a
//! no-op while `events` is `None` (every plain entry point) and none of them writes anything
//! the trace reads, so the traced arithmetic is untouched.

use super::PathState;
use crate::optics::raytracer::{
    camera::HitRecord, scattering::ScatterStepOutcome, transport::bounce::LightMis,
};

impl PathState<'_> {
    /// After a facet event: `inside_before` is the geometric truth read just before the
    /// reflect/refract dispatch, so the recorder sees the side flag the intersection settled.
    pub(super) fn record_facet(&mut self, bounce: u32, hit: HitRecord, inside_before: bool) {
        let (inside_after, ray_after) = (self.inside_gem, self.current_ray);
        let is_ext = self.is_extraordinary;
        // Compared only when a recorder is attached: a plain trace pays nothing per facet.
        let failed = self.exit_split_ctx.field_solve_failures.total();
        if let Some(events) = self.events.as_deref_mut() {
            events.facet(
                bounce,
                hit,
                inside_before,
                inside_after,
                ray_after.dir,
                is_ext,
            );
            events.onward = Some(ray_after);
            // The path's boundary solves that failed so far (their channels' energy was
            // dropped, not measured as black).
            events.field_solve_failed(failed);
            if self.lambdas != self.camera_lambdas {
                events.fluoresce();
            }
        }
    }

    /// After a loop iteration that left the path alive: the light-MIS carry it holds and its
    /// side of the surface, in the GPU's `pending_light_mis` encoding (scatter negative, ground
    /// positive, none zero).
    pub(super) fn record_carry(&mut self, bounce: u32) {
        let signed = match self.pending_light_mis {
            None => 0.0,
            Some(LightMis::Scatter { pdf, .. }) => -pdf,
            Some(LightMis::Ground { pdf, .. }) => pdf,
        };
        let inside = self.inside_gem;
        let arm = (self.current_ray.dir, self.is_extraordinary);
        if let Some(events) = self.events.as_deref_mut() {
            events.carry(bounce, signed, inside, arm);
        }
    }

    /// After the ray missed the stone (the escape block ran).
    pub(super) fn record_miss(&mut self, bounce: u32) {
        let dir = self.current_ray.dir;
        if let Some(events) = self.events.as_deref_mut() {
            events.miss(bounce, dir);
            if self.lambdas != self.camera_lambdas {
                events.fluoresce();
            }
        }
    }

    /// After the fluorescence vertex moved the path to the excitation wavelength. Called at the
    /// vertex itself, so a path the same segment's scatter step then absorbs, or a vertex whose
    /// excitation wavelength equals the camera's, still counts.
    pub(super) fn record_fluoresce(&mut self) {
        if let Some(events) = self.events.as_deref_mut() {
            events.fluoresce();
        }
    }

    /// After the scattering step drew its outcome.
    pub(super) fn record_scatter(&mut self, outcome: &ScatterStepOutcome) {
        if let Some(events) = self.events.as_deref_mut()
            && matches!(
                outcome,
                ScatterStepOutcome::ScatteredAndSurvived(_)
                    | ScatterStepOutcome::ScatteredAndTerminated
            )
        {
            events.scatter();
        }
    }
}
