//! The phase a frame is drawn in, the accumulation reset it implies, and the sync of the opt-in
//! accelerators of a still view.

#[cfg(any(test, feature = "adaptive-sampling"))]
use super::super::adaptive_view::{self, Wanted};
use super::{
    super::{
        frame_helpers::{AccumulationBuffers, update_accumulation_state},
        local_preview::{self, AfterFinal},
        remote_lane,
        reshade_view::{self, ReshadeWanted},
        viewport_cache::{self, CacheWanted},
    },
    frame::{Frame, LightPaths, PhaseView, StillSync},
    state::{LiveLoop, Tracer},
};
use pleochroma::optics::raytracer::FrameSolveReport;

impl Tracer {
    /// The samples per pixel the accelerators count: an adaptive run's samples, else the
    /// ordinary accumulation's.
    pub(super) fn sampled(&self, adaptive_on: bool, accum_samples: u32) -> u32 {
        if adaptive_on {
            self.adaptive_view.samples_shown()
        } else {
            accum_samples
        }
    }
}

impl LiveLoop {
    /// Picks the phase (bootstrap, moving, final), the traced size and the accumulation reset.
    ///
    /// Instant lighting changes: a still Ray-Traced view that holds the light paths of exactly
    /// this pose re-lights straight to the final picture. Only the lighting moved (the pose is
    /// the cached one), so a light drag is not camera motion either, and the quarter-resolution
    /// bootstrap is skipped.
    pub(super) fn select_phase(&mut self, f: &Frame, moving: bool) -> PhaseView {
        let inp = &f.inp;
        let relight_possible = reshade_view::possible(
            inp.options.instant_lighting && !f.shadow.eligible && f.tray.mirror.is_none(),
            inp.engine.is_ray(),
            remote_lane::remote_involved(
                f.remote.active,
                f.remote.epoch.is_some(),
                inp.live_compute_target,
            ),
        );
        let relight_held = relight_possible && self.tracer.reshade_view.holds(inp.pose_generation);
        let light_paths = if relight_held {
            LightPaths::Held
        } else if relight_possible {
            LightPaths::Possible
        } else {
            LightPaths::Unavailable
        };
        let camera_moving = moving && !relight_held;
        let (phase, phase_changed) = self.preview.select_keeping(
            inp.scene_generation,
            camera_moving,
            f.remote.active,
            inp.live_compute_target,
            !self.display.busy(),
            AfterFinal::from_keep(relight_held),
        );
        let (width, height) =
            local_preview::phase_dimensions(inp.width, inp.height, inp.local_preview_scale, phase);
        let trace_target = if phase.is_preview() {
            1
        } else {
            inp.target_samples
        };
        // The phase boundary invalidates radiance even for identical dimensions.
        // Preview sample zero never consumes the final epoch's sample zero.
        let dirty = inp.loop_flags.dirty || phase_changed || f.shadow.reset;
        // Taken before `update_accumulation_state` overwrites `last_width`/`last_height`:
        // it invalidates the denoise cadence cache immediately on any reset rather than leaving
        // a stale frame on screen for up to `DENOISE_MIN_INTERVAL` longer. `dimensions_changed`
        // is the narrower of the two: `update_accumulation_state` only reallocates the
        // first-hit guide buffers on a dimension change, never on a plain `dirty`, which only
        // clears `accum`.
        let dimensions_changed = width != self.accum.last_width || height != self.accum.last_height;
        PhaseView {
            light_paths,
            camera_moving,
            phase,
            width,
            height,
            trace_target,
            dirty,
            dimensions_changed,
        }
    }

    /// Brings the buffers in line with the phase and, on a reset, restarts everything that
    /// counted on the old accumulation.
    pub(super) fn reset_accumulation(&mut self, pv: &PhaseView) {
        let accum = &mut self.accum;
        update_accumulation_state(
            pv.width,
            pv.height,
            pv.dirty,
            &mut AccumulationBuffers {
                accum: &mut accum.accum_buffer,
                first_hit_depth: &mut accum.first_hit_depth,
                first_hit_normal: &mut accum.first_hit_normal,
                first_hit_facet_id: &mut accum.first_hit_facet_id,
            },
            &mut accum.accum_samples,
            &mut accum.last_width,
            &mut accum.last_height,
        );
        if pv.dimensions_changed {
            // The guide buffers were just reallocated to fresh, unrelated-to-any-key contents
            // -- the GPU's cached `applied_guide_key` must not be trusted to still describe
            // what they hold.
            self.tracer.gpu_backend.invalidate_guide_cache();
        }
        if pv.accumulation_reset() {
            accum.solve_report = FrameSolveReport::default();
            accum.publication_pending = true;
            accum.pass_budget.reset();
            accum.last_cycle_at = None;
            // A reset starts a new epoch (or none): its remote count starts from 0 again, so
            // "remote advanced past what was shown" must too.
            accum.last_displayed_remote_samples = 0;
            // Invalidates any display cycle already in flight/queued from before this reset
            // -- see `DisplayHandle::bump_generation`.
            self.display.bump_generation();
        }
    }

    /// Syncs the accelerators with this frame and tells what each wants.
    ///
    /// Synced before the suspension skip, so a reset that lands on a suspended frame still drops
    /// the run -- `dirty` was consumed by the snapshot.
    pub(super) fn sync_still(&mut self, f: &Frame, pv: &PhaseView) -> StillSync {
        let remote_involved = remote_lane::remote_involved(
            f.remote.active,
            f.remote.epoch.is_some(),
            f.inp.live_compute_target,
        );
        let (adaptive_on, cache_wanted) = self.sync_sampling(f, pv, remote_involved);
        let relight_build_due = self.tracer.reshade_view.sync(ReshadeWanted {
            applies: pv.light_paths.possible() && reshade_view::in_final(pv.phase),
            pose: f.inp.pose_generation,
            converged: !pv.accumulation_reset() && self.accum.accum_samples >= pv.trace_target,
            size: (pv.width, pv.height),
        });
        if f.inp.loop_flags.redisplay_requested {
            self.accum.publication_pending = true;
        }
        StillSync {
            adaptive_on,
            cache_wanted,
            relight_build_due,
        }
    }

    /// Adaptive sampling of a still view (the preference; off keeps `adaptive_on` false on
    /// every frame and the accumulation untouched) and the path cache: wanted once the pose has
    /// refined for `VIEWPORT_CACHE_AFTER_SPP` samples (an adaptive run's samples count, its
    /// accumulation stays at the first pass), dropped by the same reset that restarts the
    /// accumulation. Returns `(adaptive_on, cache_wanted)`.
    fn sync_sampling(&mut self, f: &Frame, pv: &PhaseView, remote_involved: bool) -> (bool, bool) {
        let inp = &f.inp;
        #[cfg(any(test, feature = "adaptive-sampling"))]
        let adaptive_on = self.tracer.adaptive_view.sync(Wanted {
            applies: adaptive_view::applies(
                inp.options.adaptive_viewport,
                inp.engine.is_ray(),
                remote_involved,
                pv.phase,
            ),
            reset: pv.accumulation_reset(),
            first_pass_done: self.accum.accum_samples > 0,
            size: (pv.width, pv.height),
            cap: pv.trace_target,
        });
        // A build without the `adaptive-sampling` feature keeps the saved switch but never
        // samples adaptively, whatever it says.
        #[cfg(not(any(test, feature = "adaptive-sampling")))]
        let adaptive_on = {
            let _ = (inp.options.adaptive_viewport, remote_involved);
            false
        };
        let cache_wanted = self.tracer.viewport_cache.sync(CacheWanted {
            applies: viewport_cache::applies(
                inp.options.path_cache_viewport && !f.shadow.eligible && f.tray.mirror.is_none(),
                inp.engine.is_ray(),
                pv.phase,
            ),
            reset: pv.accumulation_reset(),
            samples: self.tracer.sampled(adaptive_on, self.accum.accum_samples),
            size: (pv.width, pv.height),
        });
        (adaptive_on, cache_wanted)
    }
}
