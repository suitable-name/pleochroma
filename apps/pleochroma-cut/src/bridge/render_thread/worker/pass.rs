//! The frame a pass traces, and the pass over a claimed sample range.

use super::{
    super::{
        RenderContext, engine,
        gpu_backend::{BackendFrame, FrameOutputs, GuideDemand},
        interactive::PassClaim,
        pass_end::PassEnd,
        reshade_view::{self, RayView, Relight, RelightJob},
        viewport_cache::CacheOutcome,
    },
    Flow, cannot_run,
    frame::{
        Frame, FrameParts, FrameScene, PhaseView, StillSync, backend_frame, frame_camera,
        frame_environment, frame_fluorescence, requested_words, traced_effects,
    },
    retreat::Failure,
    skip,
    state::{LiveLoop, Progressive, Tracer},
};
use crate::bridge::render_thread::context::FrameInputs;
#[cfg(feature = "ui-harness")]
use crate::{
    harness_support::optical_pose::OpticalPass,
    settings::model::{LiveComputeTarget, LocalComputeTarget},
};
use glam::Vec3;
#[cfg(feature = "ui-harness")]
use pleochroma::optics::raytracer::environment::EnvironmentSource;
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{
        materials::GemMaterial,
        raytracer::{FrameSolveReport, surface::ScratchBasis},
    },
};
use pleochroma_dispatch::SampleRange;
use pleochroma_net::scene::effects::SceneEffects;
use std::{borrow::Cow, sync::atomic::Ordering, time::Instant};

/// What the refusal line says of a view whose pose makes no camera.
pub(super) const CAMERA_REFUSAL: &str =
    "The camera position is not valid, so there is no picture. Use Reset Camera.";

/// The frame of a claimed pass and what its steps read besides it.
pub(super) struct Pass<'a> {
    /// The inputs of the iteration.
    pub(super) inp: &'a FrameInputs,
    /// The phase and sizes.
    pub(super) pv: &'a PhaseView,
    /// What the accelerators want.
    pub(super) st: &'a StillSync,
    /// The scene as both backends need it, with this pass's sample range.
    pub(super) backend: &'a BackendFrame<'a>,
    /// The frame a Ray-Traced view traces, for the instant-lighting code.
    pub(super) ray: &'a RayView<'a>,
}

impl LiveLoop {
    /// Builds the frame of this iteration (camera, environment, posed stone, finishes) and
    /// hands it to the step that applies: the light-path build or the pass over
    /// the claimed range.
    ///
    /// `Break(Skip)` after the build (the picture stays on screen), and
    /// after a cancelled or declined pass; `Continue` when there was nothing to trace.
    pub(super) fn trace(
        &mut self,
        f: &Frame,
        pv: &PhaseView,
        st: &StillSync,
        scene: &FrameScene<'_>,
        claimed: Option<SampleRange>,
    ) -> Flow {
        let inp = &f.inp;
        let current_mat = scene.material;
        // The claim is held from here on: every return below that does not commit it (an
        // invalid camera, the light-path build, a skipped or cancelled pass) gives the range
        // back to the epoch it came from.
        let mut claim = claimed.map(|range| PassClaim::new(f.remote.epoch.as_deref(), range));
        // A pose that makes no camera has no frame: the picture on screen stays.
        let camera = match frame_camera(inp) {
            Ok(camera) => camera,
            // The claim goes back as it drops, before the wait.
            Err(error) => return self.tracer.camera_refused(inp.scene_generation, &error),
        };
        let environment = frame_environment(f, &camera);

        // The design's render physics: the silk and play-of-color on the traced material, the
        // facet surfaces and abraded edge as the surface input. The metrics score the plain
        // material (with the frosted facets and girdle, but not the silk, surfaces or
        // rounding), and Ray-Traced ignores the lot except the ground words, which it draws as
        // frosted facets (`requested_words`).
        let no_effects = SceneEffects::default();
        let effects = traced_effects(inp, &no_effects);
        let ray_words = requested_words(inp);
        let traced_mat = effects.apply_to_material(current_mat);
        // The stone as it stands on the tray (both tabs): everything traced from here on reads
        // the posed planes, tools and material, and the scratch directions of the surface
        // finish turn with it. The metrics keep the stone as designed.
        let posed = self.scene.traced_pose.get(
            inp.scene_generation,
            inp.stone_pose,
            (&inp.active_planes[..], &inp.active_tools[..]),
            &traced_mat,
        );
        let (frame_planes, frame_tools, frame_material): (
            &[GpuFacetPlane],
            &[ToolPrimitive],
            &GemMaterial,
        ) = posed.as_deref().map_or_else(
            || (&inp.active_planes[..], &inp.active_tools[..], &*traced_mat),
            |stone| (&stone.planes[..], &stone.tools[..], &stone.material),
        );
        let facet_surfaces = effects.surfaces();
        let mut frame_surface = effects.surface_scene(&facet_surfaces);
        if let Some(stone) = posed.as_deref()
            && effects.has_surface()
        {
            frame_surface.scratch = ScratchBasis::new(stone.up, stone.side);
        }
        let facet_finishes = scene.finishes;
        let fluorescence = frame_fluorescence(inp);

        // The frame a Ray-Traced view traces; only the instant-lighting code reads it.
        let ray_view = RayView {
            width: pv.width,
            height: pv.height,
            yaw: inp.yaw,
            pitch: inp.pitch,
            distance: inp.distance,
            camera: &camera,
            planes: frame_planes,
            tools: frame_tools,
            fluorescence,
            facet_finishes,
            surface_words: &ray_words,
            material: posed
                .as_deref()
                .map_or(current_mat, |stone| &stone.material),
            max_bounces: inp.max_bounces,
            environment,
            scene_generation: inp.scene_generation,
        };
        if st.relight_build_due {
            // Phase A of every tile of the finished still pose. The Ray-Traced picture stays on
            // screen meanwhile; a cancel (any edit) abandons the build.
            self.tracer.reshade_view.build(&ray_view, &inp.cancel);
            return skip();
        }

        // Skipped when this iteration exists only to refresh the display with remote's latest
        // contribution -- see `local_work`. `accum_samples` was left un-incremented for exactly
        // this case, so `accum_buffer`'s sample count stays accurate.
        let Some(claim) = claim.as_mut() else {
            return Flow::Continue(());
        };
        let claimed = claim.range();
        let backend_frame = backend_frame(
            inp,
            &FrameParts {
                size: (pv.width, pv.height),
                camera: &camera,
                planes: frame_planes,
                tools: frame_tools,
                fluorescence,
                facet_finishes,
                surface: frame_surface,
                ray_surface_words: &ray_words,
                material: frame_material,
                environment,
                spp: claimed.samples(),
                // The claimed range's first absolute index. While combining, the epoch's
                // cursor never hands this range to the remote lane too.
                sample_offset: claimed.first_sample(),
            },
        );
        self.tracer.run_claim(
            &mut self.accum,
            &Pass {
                inp,
                pv,
                st,
                backend: &backend_frame,
                ray: &ray_view,
            },
            claim,
        )
    }
}

impl Tracer {
    /// Traces the claimed range one way or another and commits it: re-lit from the stored light
    /// paths, one adaptive pass, one pass shaded from the path cache, or the engine's own
    /// accumulation. An unfinished claim goes back to the epoch when this returns early.
    pub(super) fn run_claim(
        &mut self,
        accum: &mut Progressive,
        p: &Pass<'_>,
        claim: &mut PassClaim<'_>,
    ) -> Flow {
        let pass_start = Instant::now();
        let relit = self.relit(accum, p)?;
        #[cfg(test)]
        self.passes.push(super::state::PassRecord {
            frame_words: p.backend.ray_surface_words.to_vec(),
            view_words: p.ray.surface_words.to_vec(),
            surface_words: p.backend.surface.facet_surfaces.to_vec(),
            finishes: engine::ray_finishes(p.backend).into_owned(),
            sky_axis: p.backend.environment.sky_axis(),
            view_sky_axis: p.ray.environment.sky_axis(),
            relit,
        });
        // A still pose that has stood long enough gets its path cache here (phase A of every
        // tile, once); a cancel during the build abandons the frame.
        if p.st.cache_wanted
            && !self.viewport_cache.ensure_built(p.backend, &p.inp.cancel)
            && p.inp.cancel.load(Ordering::Acquire)
        {
            return skip();
        }
        // One ordinary-accumulation pass shaded from the cache, when there is one.
        // A re-lit picture is complete: a cached pass on top of it would double its light.
        let cached_pass = if relit {
            false
        } else {
            self.cached(accum, p)?
        };
        let (width, height) = (p.pv.width, p.pv.height);
        if relit {
            // The picture is in the accumulator already, with its count and its publication
            // flag (set by `relit` together with the radiance).
            claim.commit();
            tracing::debug!(
                taps = p.pv.trace_target,
                width,
                height,
                elapsed_ms = pass_start.elapsed().as_millis(),
                "instant lighting: re-lit from the stored light paths"
            );
        } else if p.st.adaptive_on {
            #[cfg(any(test, feature = "adaptive-sampling"))]
            {
                self.adaptive(accum, p)?;
                claim.commit();
                tracing::debug!(
                    samples = self.adaptive_view.samples_shown(),
                    width,
                    height,
                    elapsed_ms = pass_start.elapsed().as_millis(),
                    "adaptive live render pass completed"
                );
            }
        } else if cached_pass {
            // The pass is in the accumulator already, the stone shaded from the path cache. The
            // denoiser's guides stay those of the pass that built them. Its count and
            // publication flag were set by `cached` with the radiance.
            claim.commit();
            tracing::debug!(
                samples = p.backend.spp,
                width,
                height,
                elapsed_ms = pass_start.elapsed().as_millis(),
                "cached live render pass completed"
            );
        } else {
            self.engine_pass(accum, p, pass_start)?;
            claim.commit();
            tracing::debug!(
                samples = p.backend.spp,
                width,
                height,
                elapsed_ms = pass_start.elapsed().as_millis(),
                "live render pass completed"
            );
        }
        #[cfg(feature = "ui-harness")]
        self.record_optical_pass(accum, p, !relit && !cached_pass && !p.st.adaptive_on);
        Flow::Continue(())
    }

    /// Instant lighting changes: the light paths of this very pose are held and only the
    /// lighting moved, so the picture is drawn from them instead of traced. `Continue(true)`
    /// when it was. The radiance, the sample count and the publication flag are set together,
    /// at the point where the picture is complete.
    fn relit(&mut self, accum: &mut Progressive, p: &Pass<'_>) -> Flow<bool> {
        if !(p.pv.light_paths.held()
            && p.pv.accumulation_reset()
            && reshade_view::in_final(p.pv.phase))
        {
            return Flow::Continue(false);
        }
        let job = RelightJob {
            engine: p.inp.engine,
            generation: p.inp.scene_generation,
            shared_hdr: p.inp.env_map.as_ref(),
            taps: p.pv.trace_target,
        };
        // The picture is built in the stage and lands only whole, for the generation it began with.
        self.stage.clear();
        self.stage.resize(accum.accum_buffer.len(), Vec3::ZERO);
        land_if_done(
            accum,
            self.stage.as_mut_slice(),
            |stage| match self.reshade_view.relight(
                p.ray,
                &mut self.engine_cache,
                &job,
                stage,
                &p.inp.cancel,
            ) {
                Relight::Cancelled => Built::Cancelled,
                Relight::Done => Built::Done,
                Relight::Unavailable => Built::Unavailable,
            },
            Land::Replace(p.pv.trace_target),
            (p.inp.scene_generation, || {
                RenderContext::lock_for_loop(&self.ctx).scene_generation()
            }),
        )
    }

    /// One ordinary-accumulation pass shaded from the path cache, when there is one and no
    /// adaptive run is engaged. `Continue(true)` when it ran.
    fn cached(&mut self, accum: &mut Progressive, p: &Pass<'_>) -> Flow<bool> {
        if p.st.adaptive_on || !self.viewport_cache.is_built() {
            return Flow::Continue(false);
        }
        // Accumulated into a zeroed stage; it joins the sum only whole.
        self.stage.clear();
        self.stage.resize(accum.accum_buffer.len(), Vec3::ZERO);
        let landed = land_if_done(
            accum,
            self.stage.as_mut_slice(),
            |stage| match self.viewport_cache.accumulate_on(
                &mut self.gpu_backend,
                p.inp.local_compute_target,
                p.backend,
                stage,
                &p.inp.cancel,
            ) {
                CacheOutcome::Cancelled => Built::Cancelled,
                CacheOutcome::Done => Built::Done,
                CacheOutcome::Unavailable => Built::Unavailable,
            },
            Land::Add(p.backend.spp),
            (p.inp.scene_generation, || {
                RenderContext::lock_for_loop(&self.ctx).scene_generation()
            }),
        );
        // Only a pass that joined the sum says what the sum lost.
        let lost = self.viewport_cache.take_solve_report();
        if matches!(landed, Flow::Continue(true)) {
            accum.solve_report.merge(lost);
        }
        landed
    }

    /// One adaptive pass over the live tiles, traced by one engine (the CPU+GPU split is not
    /// used here). The guides of the denoiser stay those of the ordinary first pass of this
    /// accumulation, and the ordinary sum and sample count are left alone: the display reads
    /// the run's own running sum instead. With a path cache the stone pixels shade from it.
    #[cfg(any(test, feature = "adaptive-sampling"))]
    fn adaptive(&mut self, accum: &mut Progressive, p: &Pass<'_>) -> Flow {
        let outcome = self.viewport_cache.with_pass_frame(p.backend, |cache| {
            self.adaptive_view.trace_pass_cached(
                &mut self.gpu_backend,
                p.inp.local_compute_target,
                p.backend,
                cache,
                &p.inp.cancel,
            )
        });
        if !outcome.landed() {
            return skip();
        }
        accum.pass_done();
        Flow::Continue(())
    }

    /// The view's pose makes no camera: reported once per scene generation (not once per spin),
    /// then the loop parks instead of spinning on the same invalid camera.
    fn camera_refused(&mut self, generation: u64, error: &dyn std::fmt::Display) -> Flow {
        if self.retreat.first_report(Failure::Camera, generation) {
            tracing::warn!(%error, "the view's camera is not valid; the frame is skipped");
        }
        self.retreat.refuse(generation, CAMERA_REFUSAL);
        cannot_run()
    }

    /// The engine declined the scene: reported once per scene generation, then the loop parks
    /// instead of re-trying and logging at loop speed. The decline
    /// stands until the scene changes.
    pub(super) fn engine_declined(&mut self, generation: u64, reason: Cow<'static, str>) -> Flow {
        if self.retreat.first_report(Failure::Engine, generation) {
            tracing::warn!(reason = %reason, "image engine declined the scene");
        }
        self.retreat.refuse(generation, reason);
        cannot_run()
    }

    /// The engine's own accumulation of the claimed samples into a scratch frame, committed
    /// into the running sum only when the whole pass finished.
    fn engine_pass(&mut self, accum: &mut Progressive, p: &Pass<'_>, pass_start: Instant) -> Flow {
        let inp = p.inp;
        // Told before the frame so the guide prepass skips the path-signature walk that
        // `sync_path_sig` below would discard.
        let path_sig_wanted = inp.switches.denoise_enabled && !p.pv.phase.is_preview();
        // The scratch guides of this epoch are committed once; the engine reads none back again.
        self.gpu_backend.ask_for_guides(GuideDemand {
            path_sig_wanted,
            guides_valid: accum.pass_budget.guides_valid(accum.accum_buffer.len()),
        });
        let completed = engine::accumulate_engine_samples(
            &mut self.engine_cache,
            engine::EnginePass {
                engine: inp.engine,
                generation: inp.scene_generation,
                shared_hdr: inp.env_map.as_ref(),
                compute: inp.local_compute_target,
                cancel: &inp.cancel,
            },
            &mut self.gpu_backend,
            p.backend,
            &mut accum.pass_budget.begin(accum.accum_buffer.len()),
            &mut self.hybrid_pacing,
        );
        let lost = self.gpu_backend.take_solve_report();
        match completed {
            PassEnd::Done(()) if !inp.cancel.load(Ordering::Acquire) => {}
            PassEnd::Done(()) | PassEnd::Cancelled => return skip(),
            PassEnd::Declined(reason) => {
                return self.engine_declined(
                    inp.scene_generation,
                    reason.sentence(&p.backend.material.name),
                );
            }
        }
        // The signature costs a prepass per pose and material, so it is skipped (zeroed) while
        // the denoiser is off or the camera is moving.
        if !self.gpu_backend.sync_path_sig(
            p.backend,
            &mut accum.first_hit_path_sig,
            path_sig_wanted,
            &inp.cancel,
        ) || inp.cancel.load(Ordering::Acquire)
        {
            return skip();
        }
        accum.pass_budget.commit(
            &mut FrameOutputs {
                accum: &mut accum.accum_buffer,
                depth: &mut accum.first_hit_depth,
                normal: &mut accum.first_hit_normal,
                facet_id: &mut accum.first_hit_facet_id,
            },
            p.backend.spp,
            pass_start.elapsed(),
        );
        accum.pass_done();
        accum.accum_samples += p.backend.spp;
        accum.solve_report.merge(lost);
        Flow::Continue(())
    }
}

#[cfg(feature = "ui-harness")]
impl Tracer {
    /// Keep one receipt per viewport, after a whole final pass committed. A relit or cached
    /// pass cannot reuse a receipt for a frame with the same scene and sample count.
    fn record_optical_pass(&self, accum: &Progressive, p: &Pass<'_>, traced: bool) {
        if p.pv.phase.is_preview() || p.pv.camera_moving {
            return;
        }
        let mut ctx = RenderContext::lock_for_loop(&self.ctx);
        if ctx.scene_generation() != p.inp.scene_generation {
            return;
        }
        if !traced || !p.inp.engine.is_ray() {
            ctx.optical_pass = None;
            return;
        }

        let environment = p.backend.environment;
        let (studio, light_angles) = match environment {
            EnvironmentSource::Studio { preset, backdrop, exposure, light_yaw, light_pitch, .. } => {
                (Some((preset, backdrop, exposure)), [light_yaw, light_pitch])
            }
            EnvironmentSource::HdrMap { .. } => (None, [p.inp.light_yaw, p.inp.light_pitch]),
        };
        let [pan_x, pan_y] = p.inp.camera_pan;
        ctx.optical_pass = Some(OpticalPass {
            scene: p.inp.scene_generation,
            samples: accum.accum_samples,
            local_cpu_ray: p.inp.local_compute_target == LocalComputeTarget::Cpu
                && p.inp.live_compute_target == LiveComputeTarget::LocalOnly
                && self.engine_cache.cpu_ray_completed(),
            size: (p.backend.width, p.backend.height),
            angles: [p.backend.yaw, p.backend.pitch],
            field_of_view: 2.0 * p.backend.camera.fov_tan.atan().to_degrees(),
            fire: p.inp.engine.ray.fire,
            framing: [p.backend.distance, p.inp.camera_roll, pan_x, pan_y],
            light_angles,
            studio,
            axes: [environment.sky_axis().to_array(), p.ray.environment.sky_axis().to_array()],
        });
    }
}

/// How a finished pass joins the running sum.
#[derive(Clone, Copy)]
pub(super) enum Land {
    /// The pass is the whole picture with this many samples.
    Replace(u32),
    /// The pass adds this many samples to the sum.
    Add(u32),
}

/// How the builder of a staged pass ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Built {
    /// A cancel or a decline ended it in the middle; the stage may hold a part of the picture.
    Cancelled,
    /// The stage holds the whole picture.
    Done,
    /// The accelerator does not apply; nothing was built.
    Unavailable,
}

/// The shared tail of [`Tracer::relit`] and [`Tracer::cached`]: runs
/// `build` on the stage and lands the stage in the sum only when it finished (`Done`) and the
/// scene generation `now` reads is still `started`. `Continue(true)` when it landed,
/// `Continue(false)` when the accelerator does not apply, `Break(Skip)` after a cancel or a
/// refused landing; a stage written by a cancelled build never reaches the sum, the count or
/// the publication flag.
fn land_if_done<B, N>(
    accum: &mut Progressive,
    stage: &mut [Vec3],
    build: B,
    land: Land,
    generations: (u64, N),
) -> Flow<bool>
where
    B: FnOnce(&mut [Vec3]) -> Built,
    N: FnOnce() -> u64,
{
    match build(&mut *stage) {
        Built::Cancelled => skip(),
        Built::Unavailable => Flow::Continue(false),
        Built::Done => {
            let (started, now) = generations;
            if accum.land_pass(stage, land, (started, now())) {
                Flow::Continue(true)
            } else {
                skip()
            }
        }
    }
}

impl Progressive {
    /// The one commit of a staged pass: radiance, sample count and the
    /// publication flag change together, and only when the scene generation is still the one the
    /// pass began with (`generations` is `(started, now)`) and the stage fits the sum. `false`
    /// leaves the sum and the count exactly as they were.
    pub(super) fn land_pass(
        &mut self,
        staged: &[Vec3],
        land: Land,
        generations: (u64, u64),
    ) -> bool {
        if generations.0 != generations.1 || staged.len() != self.accum_buffer.len() {
            return false;
        }
        match land {
            Land::Replace(samples) => {
                self.accum_buffer.copy_from_slice(staged);
                self.accum_samples = samples;
                self.solve_report = FrameSolveReport::default();
            }
            Land::Add(samples) => {
                for (total, part) in self.accum_buffer.iter_mut().zip(staged) {
                    *total += *part;
                }
                self.accum_samples += samples;
            }
        }
        self.pass_done();
        true
    }

    /// Records that a pass finished, so the picture has to be shown.
    pub(super) const fn pass_done(&mut self) {
        self.publication_pending = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progressive(pixels: usize, samples: u32) -> Progressive {
        Progressive {
            accum_buffer: vec![Vec3::ONE; pixels],
            first_hit_depth: Vec::new(),
            first_hit_normal: Vec::new(),
            first_hit_facet_id: Vec::new(),
            first_hit_path_sig: Vec::new(),
            accum_samples: samples,
            last_width: 0,
            last_height: 0,
            last_displayed_remote_samples: 0,
            publication_pending: false,
            last_cycle_at: None,
            pass_budget: crate::bridge::render_thread::interactive::PassBudget::default(),
            solve_report: FrameSolveReport::default(),
        }
    }

    /// Fails if the failed solves of a sum outlive it (a replaced sum), or
    /// if a pass that adds to the sum drops them.
    #[test]
    fn the_solve_report_lives_as_long_as_the_sum_it_describes() {
        let mut failures = pleochroma::optics::raytracer::FieldSolveFailures::NONE;
        failures.record(3);
        let mut lost = FrameSolveReport::default();
        lost.record(0, failures);
        let staged = [Vec3::ONE; 2];
        let mut accum = progressive(2, 4);
        accum.solve_report.merge(lost.clone());
        assert!(accum.land_pass(&staged, Land::Add(3), (5, 5)));
        assert_eq!(
            accum.solve_report, lost,
            "an added pass keeps the sum's report"
        );
        assert!(accum.land_pass(&staged, Land::Replace(9), (5, 5)));
        assert!(accum.solve_report.is_clean(), "a replaced sum starts clean");
    }

    /// A staged pass lands as radiance, count and publication flag together.
    #[test]
    fn a_landed_pass_publishes_radiance_count_and_flag_together() {
        let mut accum = progressive(2, 4);
        let staged = [Vec3::splat(2.0); 2];
        assert!(accum.land_pass(&staged, Land::Add(3), (5, 5)));
        assert_eq!(accum.accum_buffer, [Vec3::splat(3.0); 2]);
        assert_eq!((accum.accum_samples, accum.publication_pending), (7, true));
        assert!(accum.land_pass(&staged, Land::Replace(9), (5, 5)));
        assert_eq!(accum.accum_buffer, staged);
        assert_eq!(accum.accum_samples, 9);
    }

    /// The tail `relit` and `cached` share. A build that writes the
    /// stage and then ends `Cancelled` leaves the sum, the count and the flag untouched; a
    /// `Done` build under a changed scene generation is refused; a `Done` build under the same
    /// generation lands whole; an unavailable accelerator touches nothing.
    #[test]
    fn a_cancelled_or_stale_staged_pass_never_reaches_the_sum() {
        let mut accum = progressive(2, 4);
        let mut stage = vec![Vec3::ZERO; 2];
        let write = |stage: &mut [Vec3], outcome| {
            stage.fill(Vec3::splat(9.0));
            outcome
        };
        let flow = land_if_done(
            &mut accum,
            &mut stage,
            |s| write(s, Built::Cancelled),
            Land::Add(3),
            (5, || 5),
        );
        assert!(matches!(flow, Flow::Break(_)), "a cancelled build skips");
        assert_eq!(
            stage,
            [Vec3::splat(9.0); 2],
            "the build did write the stage"
        );
        assert_eq!(accum.accum_buffer, [Vec3::ONE; 2]);
        assert_eq!((accum.accum_samples, accum.publication_pending), (4, false));

        let flow = land_if_done(
            &mut accum,
            &mut stage,
            |s| write(s, Built::Done),
            Land::Add(3),
            (5, || 6),
        );
        assert!(matches!(flow, Flow::Break(_)), "a stale generation skips");
        assert_eq!(accum.accum_buffer, [Vec3::ONE; 2]);
        assert_eq!((accum.accum_samples, accum.publication_pending), (4, false));

        let flow = land_if_done(
            &mut accum,
            &mut stage,
            |s| write(s, Built::Unavailable),
            Land::Add(3),
            (5, || 5),
        );
        assert!(matches!(flow, Flow::Continue(false)));
        assert_eq!(accum.accum_buffer, [Vec3::ONE; 2]);
        assert_eq!((accum.accum_samples, accum.publication_pending), (4, false));

        let flow = land_if_done(
            &mut accum,
            &mut stage,
            |s| write(s, Built::Done),
            Land::Add(3),
            (5, || 5),
        );
        assert!(matches!(flow, Flow::Continue(true)));
        assert_eq!(accum.accum_buffer, [Vec3::splat(10.0); 2]);
        assert_eq!((accum.accum_samples, accum.publication_pending), (7, true));
    }

    /// A pass of an older scene generation, or a stage of the wrong size, is refused by the
    /// commit itself.
    #[test]
    fn a_stale_or_misfit_stage_is_refused_by_the_commit() {
        let mut accum = progressive(2, 4);
        let staged = [Vec3::splat(9.0); 2];
        assert!(!accum.land_pass(&staged, Land::Add(3), (5, 6)));
        assert!(!accum.land_pass(&staged[..1], Land::Add(3), (5, 5)));
        assert_eq!(accum.accum_buffer, [Vec3::ONE; 2]);
        assert_eq!((accum.accum_samples, accum.publication_pending), (4, false));
    }
}
