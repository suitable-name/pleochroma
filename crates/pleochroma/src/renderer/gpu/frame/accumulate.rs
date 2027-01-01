//! The per-frame accumulate loop: [`GpuFrameRenderer::accumulate`]/
//! [`GpuFrameRenderer::accumulate_cancellable`] and the turn-granular machinery
//! (`accumulate_turn`/`prepare_turn`/`run_turn_chunks`) `renderer::gpu_backend::GpuBackend`
//! drives for fairness across concurrent requests. Per-chunk GPU dispatch itself lives in
//! [`super::dispatch`]; this module is the loop that decides WHEN to dispatch a chunk and
//! sums its result.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(target_arch = "wasm32"))]
use glam::Vec3;

#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::gpu::timing::{self, TurnSlot};
use crate::{
    geometry::tool::ToolPrimitive,
    optics::raytracer::surface::SurfaceScene,
    renderer::{
        gpu_backend::{GpuSceneDecline, admission},
        scene_admission::FrameLayout,
    },
};

#[cfg(not(target_arch = "wasm32"))]
use super::{
    AccumulateOutcome, ChunkCursor, ChunkFrameState, ChunkTurnOutcome, FrameExecution,
    PendingChunk, TurnSetup, classify_material, failure::merge_frame_sums,
    scene_buffers::FrameSceneBuffers,
};
use super::{
    ChunkSlotResources, GpuFrameError, GpuFrameScene, MAX_WORKGROUPS_PER_DIMENSION, TurnRequest,
    WORKGROUP_SIZE, renderer::GpuFrameRenderer,
};

// The per-turn setup: `prepare_turn` and the pieces it is split into. Native only: the web build
// sets a turn up in `async_impl`.
#[cfg(not(target_arch = "wasm32"))]
mod turn_setup;

#[cfg(not(target_arch = "wasm32"))]
struct TurnProgress<'a> {
    cursor: &'a mut ChunkCursor,
    execution: Option<&'a mut FrameExecution>,
}

impl<'a> TurnRequest<'a> {
    /// A request that runs the whole frame in one call: an unlimited chunk budget, no surface
    /// finish and the default estimator.
    ///
    /// The web build keeps the scene, the tools and the sample count: the rest is native only.
    #[cfg(target_arch = "wasm32")]
    pub(super) const fn whole_run(
        scene: &'a GpuFrameScene<'a>,
        tools: &'a [ToolPrimitive],
        spp: u32,
    ) -> Self {
        Self {
            scene,
            tools,
            spp,
            interior_extent: None,
        }
    }

    /// A request that runs the whole frame in one call: an unlimited chunk budget, no surface
    /// finish and the default estimator.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) const fn whole_run(
        scene: &'a GpuFrameScene<'a>,
        tools: &'a [ToolPrimitive],
        pipeline_class: u32,
        sample_offset: u32,
        spp: u32,
        cancel: Option<&'a AtomicBool>,
    ) -> Self {
        Self {
            scene,
            tools,
            pipeline_class,
            sample_offset,
            spp,
            cancel,
            max_chunks: usize::MAX,
            surface: None,
            estimator: None,
            interior_extent: None,
        }
    }
}

/// Checks what a request must satisfy before any renderer state is touched.
///
/// One pixel's `spp` samples always stay in one dispatch, so `spp` is bounded by what one
/// dispatch of [`MAX_WORKGROUPS_PER_DIMENSION`] workgroups holds. The tool bound is the one the
/// packed record layout supports.
///
/// # Errors
///
/// [`GpuFrameError::InvalidRequest`] for an `accum_len` that is not `width * height`, more than
/// [`crate::geometry::tool::GPU_MAX_TOOL_PRIMITIVES`] tools, or too many samples per pixel for one dispatch.
pub(super) fn validate_turn_request(
    request: &TurnRequest<'_>,
    accum_len: usize,
) -> Result<(), GpuFrameError> {
    let scene = request.scene;
    let num_pixels = FrameLayout::new(scene.width, scene.height)
        .map_err(GpuSceneDecline::Invalid)?
        .pixels();
    if accum_len != num_pixels {
        return Err(GpuFrameError::InvalidRequest(format!(
            "the accumulation buffer holds {accum_len} entries for a {}x{} frame",
            scene.width, scene.height
        )));
    }
    check_dispatch_bounds(request)
}

/// The part of [`validate_turn_request`] that bounds the tool count and the samples per pixel.
///
/// # Errors
///
/// [`GpuFrameError::InvalidRequest`] for more than [`crate::geometry::tool::GPU_MAX_TOOL_PRIMITIVES`] tools, a
/// play-of-color structure too dense for the GPU, or too many samples per pixel for one dispatch.
pub(super) fn check_dispatch_bounds(request: &TurnRequest<'_>) -> Result<(), GpuFrameError> {
    #[cfg(not(target_arch = "wasm32"))]
    admission::check_sample_range(request.sample_offset, request.spp)?;
    admission::admit(
        request.scene,
        request.tools,
        SurfaceScene::IDEAL,
        request.interior_extent.as_ref(),
    )?;
    check_sample_count(request.spp)
}

/// The browser megakernel's admission and chunk plan, before its scratch allocation.
#[cfg(any(test, target_arch = "wasm32"))]
pub fn preflight_browser_frame(
    request: &TurnRequest<'_>,
    surface: SurfaceScene<'_>,
    sample_offset: u32,
    accum_len: usize,
    limits: &wgpu::Limits,
    chunk_budget_bytes: usize,
) -> Result<usize, GpuFrameError> {
    validate_turn_request(request, accum_len)?;
    crate::renderer::scene_admission::validate_surface(surface)
        .map_err(GpuSceneDecline::Invalid)?;
    let scene = request.scene;
    if scene.environment.tray_shadow().is_some() || scene.environment.tray_mirror().is_some() {
        return Err(GpuFrameError::TrayVariant);
    }
    admission::check_sample_range(sample_offset, request.spp)?;
    admission::check_geometry_binding(scene, &[], limits)?;
    let budget = super::dispatch::chunk_pixels_for(chunk_budget_bytes, request.spp, accum_len);
    let budget = super::bind_groups::pixel_output_cap(limits, budget);
    // The XYZ triple and the lost word of every tuple.
    super::bind_groups::transport_pixel_cap(limits, 4 * size_of::<f32>(), request.spp, budget)
        .map_err(Into::into)
}

pub fn check_sample_count(spp: u32) -> Result<(), GpuFrameError> {
    let max_spp = MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE;
    if spp as usize > max_spp {
        return Err(GpuSceneDecline::SampleCount.into());
    }
    Ok(())
}

impl GpuFrameRenderer {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn storage_chunk_pixels(
        &self,
        budget_pixels: usize,
        spp: u32,
    ) -> Result<usize, GpuFrameError> {
        if budget_pixels == 0 || spp == 0 {
            return Ok(budget_pixels);
        }
        // The XYZ triple and the lost word of every tuple.
        let tuple_bytes = 4 * size_of::<f32>();
        let tuple_bytes = if self.pipeline_kind == super::GpuPipelineKind::Wavefront {
            super::bind_groups::WAVEFRONT_STOKES_BYTES_PER_TUPLE
        } else {
            tuple_bytes
        };
        let limits = self.ctx.device.limits();
        super::bind_groups::transport_pixel_cap(
            &limits,
            tuple_bytes,
            spp,
            super::bind_groups::pixel_output_cap(&limits, budget_pixels),
        )
        .map_err(Into::into)
    }

    /// Traces `spp` samples per pixel, starting at sample index `sample_offset`, and
    /// ADDS each pixel's summed XYZ into `accum`.
    ///
    /// Accumulating rather than overwriting mirrors the CPU path's
    /// `acc_chunk[i] += sample_sum`, so a caller's progressive-accumulation buffer and its
    /// sample counter mean the same thing regardless of backend. `sample_offset` must be
    /// the number of samples already in `accum` for these pixels: the shader derives each
    /// thread's seed and stratified jitter from the absolute sample index, so reusing an
    /// offset would re-draw identical samples and bias the average.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::InvalidRequest`] if `accum.len()` is not `width * height`, the plane
    /// list is empty, or the request holds more tools or samples per pixel than one dispatch
    /// takes; nothing is written and the renderer is untouched.
    /// [`GpuFrameError::SceneDeclined`] if admission declines the scene, a material the GPU
    /// cannot encode among them; nothing is written.
    /// [`GpuFrameError::UnsupportedEnvironment`] if the scene's HDR map does not fit one
    /// storage binding of the device (see that variant's own doc comment).
    /// [`GpuFrameError::TrayVariant`] if the scene carries a Stone Shadow or a Tray Reflection
    /// this renderer cannot bind (the legacy wavefront, or a device short of buffer bindings);
    /// nothing is written.
    /// [`GpuFrameError::Declined`] if the device rejected the work with a validation or
    /// out-of-memory error; the renderer stays usable.
    /// [`GpuFrameError::DeviceLost`] if the device stops making forward progress
    /// mid-frame -- see that variant's own doc comment; `renderer::gpu_backend::GpuBackend`
    /// is the caller expected to react to it by suspending GPU rendering, then replacing
    /// this renderer once its recovery cool-down has passed.
    ///
    /// After an `Err`, `accum` is as it was: the frame sums into a scratch.
    ///
    /// Native only: the chunks are read back with blocking waits; the browser awaits its maps
    /// (`accumulate_async`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn accumulate(
        &mut self,
        scene: &GpuFrameScene<'_>,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), GpuFrameError> {
        // classify_material makes the class decision; accumulate_via_pipeline takes the class
        // as a parameter. No cancel flag: this entry point never stops early.
        let pipeline_class = classify_material(scene.material);
        self.accumulate_via_pipeline(scene, pipeline_class, sample_offset, spp, accum, None)?;
        Ok(())
    }

    /// Like [`Self::accumulate`], but stops between chunks once `cancel` is set.
    ///
    /// `cancel` is polled between chunks, never mid-chunk. Chunks already summed stay in `accum`;
    /// the chunk in flight is waited on but not summed (see [`AccumulateOutcome::Cancelled`]).
    /// Used by `renderer::gpu_backend::GpuBackend::try_accumulate_cancellable` so that an
    /// abandoned request, such as a disconnected client, frees the GPU.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate`]'s.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn accumulate_cancellable(
        &mut self,
        scene: &GpuFrameScene<'_>,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> Result<AccumulateOutcome, GpuFrameError> {
        let pipeline_class = classify_material(scene.material);
        self.accumulate_via_pipeline(
            scene,
            pipeline_class,
            sample_offset,
            spp,
            accum,
            Some(cancel),
        )
    }

    /// [`Self::accumulate`] for a concave stone: the stone is `scene.planes` minus `tools`.
    ///
    /// The tool records ride in the `planes` storage binding after the planes (no extra
    /// binding, so the storage-buffer budget is unchanged); `tools` empty is exactly
    /// [`Self::accumulate`]. `scene.facet_finishes` is indexed by facet id, tool `k` being
    /// `scene.planes.len() + k`. At most `GPU_MAX_TOOL_PRIMITIVES` tools: route with
    /// `renderer::gpu_backend::scene_routes_to_gpu_with_tools` first.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate`]'s; more than `GPU_MAX_TOOL_PRIMITIVES` tools
    /// is a [`GpuFrameError::InvalidRequest`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn accumulate_with_tools(
        &mut self,
        scene: &GpuFrameScene<'_>,
        tools: &[ToolPrimitive],
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), GpuFrameError> {
        let pipeline_class = classify_material(scene.material);
        let request =
            TurnRequest::whole_run(scene, tools, pipeline_class, sample_offset, spp, None);
        self.accumulate_via_pipeline_geom(&request, accum)?;
        Ok(())
    }

    /// Like [`Self::accumulate_with_tools`], with an audit of every synchronized dispatch.
    ///
    /// The execution record is replaced on success and empty on error. Keep it across calls
    /// to reuse the scratch capacity for dispatch observations.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate_with_tools`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn accumulate_observed(
        &mut self,
        scene: &GpuFrameScene<'_>,
        tools: &[ToolPrimitive],
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        execution: &mut FrameExecution,
    ) -> Result<(), GpuFrameError> {
        let request = TurnRequest::whole_run(
            scene,
            tools,
            classify_material(scene.material),
            sample_offset,
            spp,
            None,
        );
        self.accumulate_request_observed(&request, accum, execution)
    }

    /// [`Self::accumulate_observed`] with the pipeline class given, for the equivalence checks
    /// that force a class and audit what was submitted. `scene` is convex, from sample 0.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate`]'s.
    #[cfg(all(not(target_arch = "wasm32"), any(test, feature = "gpu-self-test")))]
    pub(super) fn accumulate_class_observed(
        &mut self,
        scene: &GpuFrameScene<'_>,
        pipeline_class: u32,
        spp: u32,
        accum: &mut [Vec3],
        execution: &mut FrameExecution,
    ) -> Result<(), GpuFrameError> {
        let request = TurnRequest::whole_run(scene, &[], pipeline_class, 0, spp, None);
        self.accumulate_request_observed(&request, accum, execution)
    }

    /// Runs `request` to its end with the audit of every synchronized dispatch.
    #[cfg(not(target_arch = "wasm32"))]
    fn accumulate_request_observed(
        &mut self,
        request: &TurnRequest<'_>,
        accum: &mut [Vec3],
        execution: &mut FrameExecution,
    ) -> Result<(), GpuFrameError> {
        execution.chunks.clear();
        match self.accumulate_via_pipeline_geom_impl::<true>(request, accum, Some(execution)) {
            Ok(AccumulateOutcome::Done) => Ok(()),
            Ok(AccumulateOutcome::Cancelled) => {
                execution.chunks.clear();
                Err(GpuFrameError::Declined(
                    "the observed frame was cancelled".into(),
                ))
            }
            Err(error) => {
                execution.chunks.clear();
                Err(error)
            }
        }
    }

    /// The body behind [`Self::accumulate`] and [`Self::accumulate_cancellable`].
    ///
    /// The pipeline class (one of `super::material_class`'s values) is passed in rather than
    /// derived from `scene.material`, so a caller can force the GENERIC pipeline for a material
    /// that [`classify_material`] would route elsewhere, and the reverse
    /// (`run_specialisation_equivalence` does so through the observed twin of this entry).
    ///
    /// Drives [`Self::accumulate_turn`] with an unlimited chunk budget, so the request runs
    /// to `Done` or `Cancelled` without yielding the renderer. `cancel` is `None` for every
    /// self-test and for [`Self::accumulate`].
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate`]'s.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn accumulate_via_pipeline(
        &mut self,
        scene: &GpuFrameScene<'_>,
        pipeline_class: u32,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: Option<&AtomicBool>,
    ) -> Result<AccumulateOutcome, GpuFrameError> {
        let request =
            TurnRequest::whole_run(scene, &[], pipeline_class, sample_offset, spp, cancel);
        self.accumulate_via_pipeline_geom(&request, accum)
    }

    /// [`Self::accumulate_via_pipeline`] for a concave stone: `tools` are the stone's
    /// carving tools (`&[]` for a convex one, which is exactly the planar path).
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate`]'s.
    ///
    /// `request` is built with [`TurnRequest::whole_run`] (an unlimited chunk budget).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn accumulate_via_pipeline_geom(
        &mut self,
        request: &TurnRequest<'_>,
        accum: &mut [Vec3],
    ) -> Result<AccumulateOutcome, GpuFrameError> {
        self.accumulate_via_pipeline_geom_impl::<false>(request, accum, None)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn accumulate_via_pipeline_geom_impl<const OBSERVE: bool>(
        &mut self,
        request: &TurnRequest<'_>,
        accum: &mut [Vec3],
        mut execution: Option<&mut FrameExecution>,
    ) -> Result<AccumulateOutcome, GpuFrameError> {
        let mut request = (*request).clone();
        let admitted = admission::admit(
            request.scene,
            request.tools,
            SurfaceScene::IDEAL,
            request.interior_extent.as_ref(),
        )?;
        request.interior_extent = admitted.extent;
        validate_turn_request(&request, accum.len())?;
        admission::check_geometry_binding(request.scene, request.tools, &self.ctx.device.limits())?;
        self.storage_chunk_pixels(accum.len(), request.spp)?;
        let mut cursor = ChunkCursor::default();
        let mut sums = Vec::new();
        crate::renderer::scene_admission::resize_sums(&mut sums, accum.len())
            .map_err(|reason| GpuFrameError::InvalidRequest(reason.into()))?;
        // The losses of earlier frames that were not taken yet: this frame's join them only
        // when its sums join `accum`.
        let before = self.take_solve_report();
        let outcome = loop {
            let progress = TurnProgress {
                cursor: &mut cursor,
                execution: execution.as_deref_mut(),
            };
            match self.accumulate_turn_impl::<OBSERVE>(&request, &mut sums, progress) {
                Ok(ChunkTurnOutcome::Done) => break Ok(AccumulateOutcome::Done),
                Ok(ChunkTurnOutcome::Cancelled) => break Ok(AccumulateOutcome::Cancelled),
                // Not reached with an unlimited turn budget; matched so a change stays correct.
                Ok(ChunkTurnOutcome::MoreWork) => {}
                Err(error) => break Err(error),
            }
        };
        let frame = std::mem::replace(&mut self.lost, before);
        if outcome.is_ok() {
            self.lost.merge(frame);
        }
        merge_frame_sums(accum, &sums, outcome)
    }

    /// One fairness turn: dispatches up to `request.max_chunks` chunks, advancing `cursor`.
    ///
    /// Returns with no GPU work in flight (see [`ChunkTurnOutcome::MoreWork`]).
    ///
    /// Every turn, resumed or not, re-verifies and re-uploads `self.scene_buffers` via
    /// [`FrameSceneBuffers::ensure`] (see [`Self::prepare_turn`]). Another request's turn may
    /// have overwritten those persistent buffers in between, and this is the only way to know.
    ///
    /// Split into [`Self::prepare_turn`] and [`Self::run_turn_chunks`] to stay under clippy's
    /// function-length limit. [`TurnRequest`] bundles the arguments shared with
    /// [`Self::accumulate_via_pipeline`] to stay under the argument-count limit.
    ///
    /// A thin poisoning wrapper around [`Self::accumulate_turn_body`], so no early return in
    /// the body needs to clear `self.turn_in_progress`. A poisoned renderer declines at once.
    /// `turn_in_progress` still set on entry means a previous call unwound mid-turn, which can
    /// leave a staging buffer mapped; see that field's doc comment.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate`]'s, plus [`GpuFrameError::DeviceLost`] if
    /// this renderer is (or just became) poisoned.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn accumulate_turn(
        &mut self,
        request: &TurnRequest<'_>,
        accum: &mut [Vec3],
        cursor: &mut ChunkCursor,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        let progress = TurnProgress {
            cursor,
            execution: None,
        };
        self.accumulate_turn_impl::<false>(request, accum, progress)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn accumulate_turn_impl<const OBSERVE: bool>(
        &mut self,
        request: &TurnRequest<'_>,
        accum: &mut [Vec3],
        progress: TurnProgress<'_>,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        if self.turn_in_progress {
            self.abandon_in_flight();
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned: a previous turn unwound without completing".to_string(),
            ));
        }
        // Before `turn_in_progress` is set, so a request that is wrong on its face cannot poison a
        // healthy renderer.
        validate_turn_request(request, accum.len())?;
        self.check_uncaptured_error()?;
        self.turn_in_progress = true;
        timing::begin_turn(self.pass_timing.as_ref());
        let result = self.accumulate_turn_body::<OBSERVE>(request, accum, progress);
        timing::end_turn(self.pass_timing.as_ref());
        self.turn_in_progress = false;
        if let Err(error) = &result {
            self.settle_after_error(error);
        }
        result
    }

    /// The body [`Self::accumulate_turn`] wraps with poisoning checks -- see that
    /// function's own doc comment for why the split exists.
    #[cfg(not(target_arch = "wasm32"))]
    fn accumulate_turn_body<const OBSERVE: bool>(
        &mut self,
        request: &TurnRequest<'_>,
        accum: &mut [Vec3],
        mut progress: TurnProgress<'_>,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        let scene = request.scene;
        let num_pixels = scene.width as usize * scene.height as usize;
        if request.spp == 0 || num_pixels == 0 {
            return Ok(ChunkTurnOutcome::Done);
        }

        let mut prepare_mark = timing::Mark::now();
        let TurnSetup {
            state,
            frame_buffers,
            byte_budget_pixels,
        } = self.prepare_turn(request)?;
        prepare_mark.lap_turn(self.pass_timing.as_ref(), TurnSlot::Prepare);

        // frame_buffers is passed by value so run_turn_chunks can borrow self mutably. On an
        // Err it is not put back: a DeviceLost discards this renderer, and an early error has
        // already taken the buffers out, so the next call just rebuilds them.
        let (frame_buffers, cancelled) = self.run_turn_chunks::<OBSERVE>(
            request,
            &state,
            frame_buffers,
            byte_budget_pixels,
            accum,
            &mut progress,
        )?;

        // Put the scene buffers back for the next turn, from this request or another.
        self.scene_buffers = Some(frame_buffers);

        self.check_uncaptured_error()?;

        if cancelled {
            return Ok(ChunkTurnOutcome::Cancelled);
        }
        if progress.cursor.first_pixel >= num_pixels {
            return Ok(ChunkTurnOutcome::Done);
        }
        Ok(ChunkTurnOutcome::MoreWork)
    }

    /// The dispatch/drain loop body of [`Self::accumulate_turn`]: dispatches at most
    /// `request.max_chunks` chunks starting from `cursor`'s progress, then drains
    /// whatever chunk the overlapped pipeline may still have in flight before returning
    /// -- see [`ChunkTurnOutcome::MoreWork`]'s doc comment for why that final drain is
    /// required regardless of how this loop ends. Updates `cursor` in place and returns
    /// `frame_buffers` back to the caller (to put back into `self.scene_buffers`)
    /// alongside whether `request.cancel` fired during this turn. Split out of
    /// `accumulate_turn` purely to keep that function under clippy's function-length
    /// limit.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate`]'s.
    #[cfg(not(target_arch = "wasm32"))]
    fn run_turn_chunks<const OBSERVE: bool>(
        &mut self,
        request: &TurnRequest<'_>,
        state: &ChunkFrameState<'_>,
        frame_buffers: FrameSceneBuffers,
        byte_budget_pixels: usize,
        accum: &mut [Vec3],
        progress: &mut TurnProgress<'_>,
    ) -> Result<(FrameSceneBuffers, bool), GpuFrameError> {
        let num_pixels = state.scene.width as usize * state.scene.height as usize;

        // Each chunk is dispatched before the previous one is drained, so the GPU has the next
        // chunk queued while the CPU waits on the previous readback. Starts from `cursor`'s
        // progress, so a resumed turn continues where the last one stopped.
        let mut pending: Option<PendingChunk> = None;
        let mut first_pixel = progress.cursor.first_pixel;
        let mut chunk_index = progress.cursor.chunk_index;
        let mut cancelled = false;
        let mut chunks_this_turn = 0usize;
        while first_pixel < num_pixels {
            self.check_uncaptured_error()?;
            if request
                .cancel
                .is_some_and(|flag| flag.load(Ordering::Relaxed))
            {
                cancelled = true;
                break;
            }
            if chunks_this_turn >= request.max_chunks {
                // This turn's budget is spent -- stop dispatching new chunks, but a
                // chunk already dispatched this turn (if any) is still drained below
                // exactly like every other exit from this loop, so nothing is ever left
                // pending across a yielded turn.
                break;
            }

            let chunk_pixels = Self::next_chunk_pixels(
                self.ns_per_tuple_ema,
                self.growth_limited_pixels(state.spp, byte_budget_pixels),
                state.spp,
                num_pixels,
            );
            let pixels_this_chunk =
                super::dispatch::chunk_len(chunk_pixels, first_pixel, num_pixels);
            // The sorted wavefront's or the staged megakernel's pipelines and buffers for this
            // chunk (a no-op while both switches are off).
            self.ensure_chunk_engine(state, pixels_this_chunk);
            #[cfg(test)]
            self.record_test_oom(chunk_index);

            // Dispatch, then drain: chunk i+1 is queued before this call blocks on chunk i's
            // readback inside `drain_pending_chunk`.
            let (new_pending, observation) = self.dispatch_chunk_with_observation::<OBSERVE>(
                state,
                &frame_buffers,
                first_pixel,
                pixels_this_chunk,
                chunk_index,
            )?;
            if let Some(observation) = observation {
                progress
                    .execution
                    .as_deref_mut()
                    .expect("opt-in observation")
                    .chunks
                    .push(observation);
            }
            if let Some(prev) = pending.take() {
                // Chunk i+1 is already queued. If this drain fails, abandon both slots now:
                // draining chunk i+1 could fail or hang too, and a later chunk reusing chunk
                // i's slot would submit into a still-mapped buffer.
                if let Err(err) = self.drain_pending_chunk(&prev, state.spp, Some(&mut *accum)) {
                    self.settle_after_error(&err);
                    return Err(err);
                }
            }
            pending = Some(new_pending);

            first_pixel += pixels_this_chunk;
            chunk_index += 1;
            chunks_this_turn += 1;
        }

        // The chunk still in flight is drained here whatever ends the turn (done, cancelled or
        // out of chunk budget), so no GPU work outlives the turn (see
        // `ChunkTurnOutcome::MoreWork`). A cancelled chunk is waited on but not summed (see
        // `AccumulateOutcome::Cancelled`). Every other exit keeps its samples.
        if let Some(chunk) = pending.take() {
            let mut tail_mark = timing::Mark::now();
            let drain_result = if cancelled {
                self.drain_pending_chunk(&chunk, state.spp, None)
            } else {
                self.drain_pending_chunk(&chunk, state.spp, Some(&mut *accum))
            };
            tail_mark.lap_turn(self.pass_timing.as_ref(), TurnSlot::TailDrain);
            // As above: a failed drain leaves a staging slot mapped, so the renderer must not
            // dispatch again.
            if let Err(err) = drain_result {
                self.settle_after_error(&err);
                return Err(err);
            }
        }

        progress.cursor.first_pixel = first_pixel;
        progress.cursor.chunk_index = chunk_index;

        Ok((frame_buffers, cancelled))
    }

    /// Test seam: when `chunk_index` is the one in `test_oom_at_chunk`, takes the seam and records
    /// an out-of-memory error on the context with the text and flag the device's
    /// uncaptured-error handler writes. It only records; the check after the chunk turns it
    /// into a decline.
    #[cfg(test)]
    fn record_test_oom(&mut self, chunk_index: usize) {
        if self.test_oom_at_chunk != Some(chunk_index) {
            return;
        }
        self.test_oom_at_chunk = None;
        self.ctx.record_out_of_memory("test seam: out of memory");
    }

    /// Resolves the four per-slot GPU resources [`super::GpuFrameRenderer::dispatch_chunk`]
    /// needs for one chunk (bundled as [`ChunkSlotResources`]), asserting each is large
    /// enough for this dispatch. Split out of `dispatch_chunk` purely to keep that method
    /// under clippy's function-length limit.
    pub(super) fn resolve_chunk_slot_resources(
        &self,
        staging_slot: usize,
        tuples: usize,
        pixels_this_chunk: usize,
    ) -> ChunkSlotResources<'_> {
        let outputs = self.outputs[staging_slot]
            .as_ref()
            .expect("ensure_capacity just populated both slots");
        assert!(
            tuples <= outputs.capacity,
            "dispatch of {tuples} tuples exceeds output capacity {}",
            outputs.capacity
        );

        let pixel_output = self.pixel_outputs[staging_slot]
            .as_ref()
            .expect("ensure_pixel_capacity just populated both slots");
        assert!(
            pixels_this_chunk <= pixel_output.capacity,
            "reduced-pixel dispatch of {pixels_this_chunk} pixels exceeds pixel output \
             capacity {}",
            pixel_output.capacity
        );

        let staging_buffer = &self.staging[staging_slot]
            .as_ref()
            .expect("ensure_staging_capacity just populated both slots")
            .buffer;

        let params_buf = self.params_buffers[staging_slot]
            .as_ref()
            .expect("ensure_params_buffers just populated both slots");

        ChunkSlotResources {
            outputs,
            pixel_output,
            staging_buffer,
            params_buf,
        }
    }
}

#[cfg(test)]
mod tests;
