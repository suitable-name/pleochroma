//! Per-chunk GPU dispatch of the frame renderer.
//!
//! It holds `encode_and_dispatch_with_tables` (the blocking self-test path shared with
//! `estimator_check::dispatch_transport`), [`GpuFrameRenderer::dispatch_chunk`]'s pipelined
//! production dispatch through either kernel shape (the megakernel, or the wavefront for
//! [`super::GpuPipelineKind::Wavefront`]), and the pure chunk-sizing arithmetic
//! ([`chunk_pixels_for`], [`GpuFrameRenderer::next_chunk_pixels`], [`environment_params`]).

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[cfg(any(test, feature = "gpu-self-test", not(target_arch = "wasm32")))]
use crate::renderer::gpu::compute;
#[cfg(any(test, feature = "gpu-self-test"))]
use crate::renderer::gpu::self_check_error::{InCheck, SelfCheck};
#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::gpu::timing::{self, Slot};
use crate::{
    optics::raytracer::{EnvironmentSource, head_shadow_cosines, illuminant_temperature_k},
    renderer::buffers::{GpuTransportParams, transport_env_mode},
};

#[cfg(any(test, feature = "gpu-self-test"))]
use super::bind_groups::{TransportDispatchArgs, build_bind_group_with_tables};
#[cfg(not(target_arch = "wasm32"))]
use super::{
    CHUNK_TIMING_EMA_ALPHA, ChunkSlotResources, FrameDispatch, FramePath, GpuPipelineKind,
    PendingChunk,
    bind_groups::build_chunk_bind_group,
    readback::{PIXEL_OUTPUT_FLOATS, copy_to_existing_staging},
    scene_buffers::{FrameSceneBuffers, TransportOutputs},
};
use super::{
    ChunkFrameState, FIRST_DISPATCH_MAX_TUPLES, FLOATS_PER_TUPLE, MAX_WORKGROUPS_PER_DIMENSION,
    MIN_CHUNK_BYTES, TARGET_CHUNK_MS, WORKGROUP_SIZE, renderer::GpuFrameRenderer,
};

/// A chunk's pixel, tuple or workgroup-thread count as the `u32` the shaders and dispatch
/// arithmetic use. The GPU buffer limits cap every such count far below `u32::MAX`, so an
/// overflow here is a bug, not an input.
pub(super) fn count_u32(count: usize) -> u32 {
    u32::try_from(count).expect("a chunk's pixel and tuple counts fit u32")
}

/// The chunk-timing estimate after a chunk that took `measured` ns per ray tuple: the first
/// measurement as it is, then an exponential moving average ([`CHUNK_TIMING_EMA_ALPHA`]).
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn blend_ns_per_tuple(previous: Option<f64>, measured: f64) -> f64 {
    previous.map_or(measured, |prev| {
        CHUNK_TIMING_EMA_ALPHA.mul_add(measured - prev, prev)
    })
}

/// The ring slot chunk `chunk_index` uses in a ring of `ring` slots (`ring` is at least 2).
///
/// A slot is reused `ring` chunks later, so a chunk queued behind at most `ring - 1` others never
/// meets a pending chunk in its own slot.
pub(super) const fn ring_slot(chunk_index: usize, ring: usize) -> usize {
    chunk_index % ring
}

/// Workgroups of [`WORKGROUP_SIZE`] threads covering `count` `u32` items.
pub(super) fn workgroups_for_u32(count: u32) -> u32 {
    count.div_ceil(count_u32(WORKGROUP_SIZE))
}

/// The clock of the blocking chunk path, which times chunks and waits on the device.
///
/// A browser has no `std::time::Instant` (reading it panics) and cannot block on the device, so
/// there the blocking path declines instead of running: `GpuFrameRenderer::accumulate_async`
/// is the browser's entry point. This is the one place the frame code reads the clock.
///
/// # Errors
///
/// [`super::GpuFrameError::LivePassUnavailable`] on wasm32.
///
/// Native only: the web build runs no blocking chunk path.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sync_clock() -> Result<Instant, super::GpuFrameError> {
    if cfg!(target_arch = "wasm32") {
        return Err(super::GpuFrameError::LivePassUnavailable(
            "the blocking frame path cannot run in a browser; use accumulate_async".to_owned(),
        ));
    }
    Ok(Instant::now())
}

/// `groups` as one dispatch dimension, or `None` past [`MAX_WORKGROUPS_PER_DIMENSION`].
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn workgroups_within_limit(groups: usize) -> Option<u32> {
    u32::try_from(groups)
        .ok()
        .filter(|_| groups <= MAX_WORKGROUPS_PER_DIMENSION)
}

/// Workgroups of [`WORKGROUP_SIZE`] threads covering `count` items.
pub(super) fn workgroups_for(count: usize) -> u32 {
    workgroups_for_u32(count_u32(count))
}

/// Uploads the scene inputs, binds every buffer, and dispatches `transport_main` over
/// `total_tuples` threads, then BLOCKS until it finishes, with the optics lookup table buffer
/// `tables` bound for a pipeline built from the table variant (`None` for every other).
///
/// The blocking megakernel dispatch used by `estimator_check::dispatch_transport` and the
/// other self-tests in `renderer::gpu`, so their equivalence checks run the exact binding code
/// the renderer ships. [`GpuFrameRenderer::dispatch_chunk`]'s pipelined path uses
/// [`build_chunk_bind_group`] instead. Present in the unit tests and with the `gpu-self-test`
/// feature.
///
/// # Errors
///
/// A [`crate::renderer::gpu::self_check_error::SelfCheckError`] naming `frame::encode_and_dispatch`
/// when the dispatch is refused, times out or the device fails.
///
/// # Panics
///
/// When `total_tuples` exceeds the output capacity (a misuse of the API).
#[cfg(any(test, feature = "gpu-self-test"))]
pub fn encode_and_dispatch_with_tables(
    args: &TransportDispatchArgs<'_>,
    tables: Option<&wgpu::Buffer>,
    total_tuples: usize,
) -> SelfCheck<()> {
    assert!(
        total_tuples <= args.outputs.capacity,
        "dispatch of {total_tuples} tuples exceeds output capacity {}",
        args.outputs.capacity
    );
    let bind_group = build_bind_group_with_tables(args, tables);
    let workgroups = workgroups_for(total_tuples);
    compute::dispatch_and_wait_for(
        &args.ctx.device,
        &args.ctx.queue,
        args.pipeline,
        &bind_group,
        (workgroups, 1, 1),
        compute::SELF_TEST_WAIT_TIMEOUT,
    )
    .in_check("frame::encode_and_dispatch")
}

/// Builds one chunk's `GpuTransportParams`, split out of [`GpuFrameRenderer::dispatch_chunk`]
/// to keep that method under clippy's function-length limit. The caller writes the result into
/// the chunk slot's persistent uniform buffer. The estimator is the frame's
/// (`state.estimator`), as far as `GpuTransportParams::with_estimator` allows.
pub(in crate::renderer::gpu) fn build_chunk_params(
    state: &ChunkFrameState<'_>,
    first_pixel: usize,
    pixels_this_chunk: usize,
) -> GpuTransportParams {
    frame_params(
        &FrameParamInputs {
            environment: state.scene.environment,
            env: (
                state.env_mode,
                state.temp_k,
                state.spot_mult,
                state.exposure,
                state.light_yaw,
                state.light_pitch,
                state.use_d65,
                state.studio_model,
                state.backdrop,
            ),
            white_balance: state.white_balance,
            max_bounces: crate::renderer::scene_admission::effective_bounces(
                state.scene.max_bounces,
            ),
            sample_offset: state.sample_offset,
            tool_count: state.tool_count,
            estimator: state.estimator,
            ideal_surface: state.ideal_surface,
        },
        first_pixel,
        pixels_this_chunk,
    )
}

/// The per-frame values [`frame_params`] reads: what `ChunkFrameState` holds of them, without
/// the scene and the buffers, so a self-test that has no frame state builds the same parameters.
#[derive(Clone, Copy)]
pub struct FrameParamInputs<'a> {
    /// The frame's environment: its tent, HDR map, surface glare and head shadow ride in the
    /// parameters.
    pub(crate) environment: EnvironmentSource<'a>,
    /// [`environment_params`] of `environment`.
    pub(crate) env: EnvironmentParams,
    /// The white balance of the environment.
    pub(crate) white_balance: glam::Vec3,
    /// The bounce count the scene asks for; the builder limits it to the tracer maximum.
    pub(crate) max_bounces: u32,
    /// The absolute index of the first sample.
    pub(crate) sample_offset: u32,
    /// Tool records in the `planes` binding.
    pub(crate) tool_count: u32,
    /// The estimator the frame asks for.
    pub(crate) estimator: crate::optics::raytracer::Estimator,
    /// Whether the frame's surface scene is ideal.
    pub(crate) ideal_surface: bool,
}

#[cfg(any(test, feature = "gpu-self-test"))]
impl<'a> FrameParamInputs<'a> {
    /// The inputs of a self-test frame over `environment`: no tools, the branching estimator and
    /// the environment's own light, the rest as the caller gives it.
    pub(crate) const fn for_check(
        environment: EnvironmentSource<'a>,
        white_balance: glam::Vec3,
        max_bounces: u32,
        sample_offset: u32,
    ) -> Self {
        Self {
            environment,
            env: environment_params(environment),
            white_balance,
            max_bounces,
            sample_offset,
            tool_count: 0,
            estimator: crate::optics::raytracer::Estimator::Branching,
            ideal_surface: false,
        }
    }
}

/// The transport parameters of the chunk `first_pixel..first_pixel + pixels` of a frame, with
/// the debug buffers off. Production chunks and the Tier 3 comparisons both build them here, so
/// a field the production path sets is set for the checks too.
pub fn frame_params(
    inputs: &FrameParamInputs<'_>,
    first_pixel: usize,
    pixels: usize,
) -> GpuTransportParams {
    let (env_mode, temp_k, spot_mult, exposure, light_yaw, light_pitch, use_d65, model, backdrop) =
        inputs.env;
    GpuTransportParams::new(
        count_u32(pixels),
        inputs.max_bounces,
        inputs.sample_offset,
        env_mode,
        0.0,
        crate::renderer::buffers::StudioLight::new(
            temp_k,
            spot_mult,
            exposure,
            light_yaw,
            light_pitch,
        ),
        inputs.white_balance.to_array(),
    )
    .with_pixel_offset(count_u32(first_pixel))
    .with_tool_count(inputs.tool_count)
    .with_debug_buffers_disabled()
    .with_studio_use_d65(use_d65)
    .with_studio_model(model)
    .with_tent_of(inputs.environment)
    .with_sky_axis_of(inputs.environment)
    .with_hdr_of(inputs.environment)
    .with_backdrop(backdrop)
    .with_surface_glare(inputs.environment.surface_glare())
    .with_head_shadow(head_shadow_cosines(inputs.environment.head_shadow_deg()))
    .with_estimator(inputs.estimator, inputs.ideal_surface)
}

impl GpuFrameRenderer {
    /// Builds and submits one chunk: the transport dispatch, the reduction and the readback copy.
    ///
    /// The returned [`PendingChunk`] is waited on later by
    /// [`super::GpuFrameRenderer::drain_pending_chunk`].
    ///
    /// # Why a second dispatch
    ///
    /// `transport_main` writes one XYZ triple per (pixel, sample) THREAD into
    /// `outputs.xyz()` -- `pixels_this_chunk * spp` triples. Copying and mapping all of
    /// that back to sum it on the CPU would scale readback with sample
    /// count: at 1080p x 8 spp, ~200MB per progressive pass. `reduce_xyz_main` instead
    /// sums each pixel's `spp` consecutive triples ON the GPU, one thread per PIXEL, into
    /// `self.pixel_outputs[staging_slot]` -- `pixels_this_chunk` triples, independent of
    /// `spp`. Only THAT smaller buffer is copied to staging below; `outputs.xyz()` itself
    /// never leaves the GPU. See `reduce_xyz.wgsl`'s header comment for the determinism
    /// argument (fixed ascending summation order, matching the order the CPU sums them
    /// in).
    ///
    /// Called once per chunk by `run_turn_chunks`. `state` bundles the per-frame constants
    /// (see [`ChunkFrameState`]).
    ///
    /// Native only: the web build dispatches through `accumulate_async`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn dispatch_chunk(
        &self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        first_pixel: usize,
        pixels_this_chunk: usize,
        chunk_index: usize,
    ) -> Result<PendingChunk, super::GpuFrameError> {
        self.dispatch_chunk_with_observation::<false>(
            state,
            frame_buffers,
            first_pixel,
            pixels_this_chunk,
            chunk_index,
        )
        .map(|(pending, _)| pending)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn dispatch_chunk_with_observation<const OBSERVE: bool>(
        &self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        first_pixel: usize,
        pixels_this_chunk: usize,
        chunk_index: usize,
    ) -> Result<(PendingChunk, Option<FrameDispatch>), super::GpuFrameError> {
        self.check_device_error()?;
        #[cfg(any(test, feature = "gpu-self-test"))]
        self.chunks_dispatched
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        timing::reset_chunk();
        let mut total_mark = timing::Mark::now();
        let tuples = pixels_this_chunk * state.spp as usize;
        // The scene buffers in frame_buffers persist across calls, so only params is written
        // here, into this slot's persistent uniform buffer.
        let params = build_chunk_params(state, first_pixel, pixels_this_chunk);

        let staging_slot = ring_slot(chunk_index, self.ring);
        let ChunkSlotResources {
            outputs,
            pixel_output,
            staging_buffer,
            params_buf,
        } = self.resolve_chunk_slot_resources(staging_slot, tuples, pixels_this_chunk);

        // Reusing this slot R chunks later is safe because the queue runs submissions in
        // order (see GpuFrameRenderer::params_buffers).
        let mut mark = timing::Mark::now();
        self.ctx
            .queue
            .write_buffer(params_buf, 0, bytemuck::bytes_of(&params));
        mark.lap(Slot::ParamsWrite);

        let submitted_at = sync_clock()?;
        let path =
            self.dispatch_transport::<OBSERVE>(state, frame_buffers, params_buf, outputs, tuples)?;
        // GPU-side sample reduction (see "Why a second dispatch" in this function's doc). It
        // reads outputs.xyz(), written by the dispatch above, and writes pixel_output.buffer.
        // No barrier is needed: wgpu runs queue submissions in order. Split out to keep this
        // function under clippy's function-length limit.
        self.dispatch_reduce(
            state.spp,
            staging_slot,
            pixels_this_chunk,
            outputs,
            pixel_output,
        )?;

        self.check_device_error()?;
        let copy = copy_to_existing_staging::<f32>(
            &self.ctx.device,
            &self.ctx.queue,
            &pixel_output.buffer,
            staging_buffer,
            pixels_this_chunk * PIXEL_OUTPUT_FLOATS,
        );
        #[cfg(test)]
        let copy = self.faulted(super::failure::FaultedExit::Copy, copy);
        let copy_index = copy.map_err(|e| self.operation_failed(&e))?;
        self.check_device_error()?;
        let mut mark = timing::Mark::now();
        let rx = compute::begin_map_read(staging_buffer);
        mark.lap(Slot::MapBegin);
        total_mark.lap(Slot::DispatchTotal);

        let pending = PendingChunk {
            staging_slot,
            copy_index,
            rx,
            first_pixel,
            pixels_this_chunk,
            submitted_at,
            workload_key: self.last_scene_key,
            timing_owner: self.timing_owner,
            timing: timing::take_dispatch(
                self.pass_timing.as_ref(),
                chunk_index,
                pixels_this_chunk,
                tuples,
            ),
        };
        let observed = path.map(|path| FrameDispatch {
            path,
            estimator: params.estimator(),
            pipeline_class: state.pipeline_class,
            tuples,
        });
        Ok((pending, observed))
    }

    /// Submit transport only, stopping before reduction/copy on a rejected operation.
    #[cfg(not(target_arch = "wasm32"))]
    fn dispatch_transport<const OBSERVE: bool>(
        &self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        params_buf: &wgpu::Buffer,
        outputs: &TransportOutputs,
        tuples: usize,
    ) -> Result<Option<FramePath>, super::GpuFrameError> {
        self.check_device_error()?;
        // The sorted wavefront (`super::sorted`), when its switch is on and `ensure_sorted`
        // prepared this chunk; it comes before the staged megakernel.
        if let Some(plan) = self.sorted_plan_for(state, tuples) {
            self.dispatch_sorted(state, frame_buffers, params_buf, outputs, &plan)?;
            self.check_device_error()?;
            return Ok(OBSERVE.then_some(FramePath::Sorted));
        }
        // The staged megakernel (`super::staged`), when the switch, the class and the device
        // allow it and `ensure_staged` prepared this turn; every other chunk is unchanged.
        if let Some(plan) = self.staged_plan_for(state, tuples) {
            self.dispatch_staged(state, frame_buffers, params_buf, outputs, tuples, &plan)?;
            self.check_device_error()?;
            return Ok(OBSERVE.then(|| {
                let cap =
                    crate::renderer::scene_admission::effective_bounces(state.scene.max_bounces);
                FramePath::Staged(
                    plan.params
                        .iter()
                        .map(|stage| stage.end_bounce.min(cap))
                        .collect(),
                )
            }));
        }
        match self.pipeline_kind {
            GpuPipelineKind::Megakernel => {
                let pipeline = self.pipeline_for_class(state.pipeline_class);
                let mut mark = timing::Mark::now();
                let bind_group = build_chunk_bind_group(
                    &self.ctx,
                    pipeline,
                    frame_buffers,
                    params_buf,
                    state.packed_len,
                    outputs,
                    (
                        self.optics_tables_for(state.pipeline_class),
                        self.tray_shadow_for(state.pipeline_class),
                    ),
                );
                mark.lap(Slot::TransportBind);
                self.check_device_error()?;
                let mut mark = timing::Mark::now();
                // The reduction and the copy after it are what the chunk waits on.
                compute::dispatch_with(
                    &self.ctx.device,
                    &self.ctx.queue,
                    pipeline,
                    &bind_group,
                    (workgroups_for(tuples), 1, 1),
                    || mark.lap(Slot::TransportEncode),
                )
                .map_err(|e| self.operation_failed(&e))?;
                mark.lap(Slot::TransportSubmit);
            }
            #[cfg(not(target_arch = "wasm32"))]
            GpuPipelineKind::Wavefront => self.dispatch_chunk_wavefront(
                state,
                frame_buffers,
                params_buf,
                state.packed_len,
                outputs,
                tuples,
            )?,
            // The wavefront reads every round back with a blocking wait, which the browser
            // cannot run, so that code does not exist on wasm32.
            #[cfg(target_arch = "wasm32")]
            GpuPipelineKind::Wavefront => {
                return Err(super::GpuFrameError::LivePassUnavailable(
                    "the wavefront pipeline needs blocking waits, which a browser cannot run"
                        .to_owned(),
                ));
            }
        }
        self.check_device_error()?;
        Ok(OBSERVE.then_some(match self.pipeline_kind {
            GpuPipelineKind::Megakernel => FramePath::Megakernel,
            GpuPipelineKind::Wavefront => FramePath::LegacyWavefront,
        }))
    }

    /// Picks how many pixels the NEXT chunk covers.
    ///
    /// `byte_budget_pixels` (from [`chunk_pixels_for`] against `self.chunk_budget_bytes`)
    /// is always the hard upper bound -- time-budgeted sizing only ever shrinks a chunk
    /// below it to approach [`TARGET_CHUNK_MS`], never raises it, so `chunk_budget_bytes`
    /// keeps meaning a byte-budget ceiling on one dispatch's output buffers.
    ///
    /// `ema_ns_per_tuple` being `None` (no chunk has drained yet) uses
    /// [`FIRST_DISPATCH_MAX_TUPLES`] instead of the full byte budget, so a cold
    /// integrated GPU's first dispatch(es) cannot alone trip Windows' TDR watchdog. Once
    /// a measurement exists, the target pixel count is clamped between
    /// [`MIN_CHUNK_BYTES`] worth of tuples (floor) and `byte_budget_pixels` (ceiling).
    pub(super) fn next_chunk_pixels(
        ema_ns_per_tuple: Option<f64>,
        byte_budget_pixels: usize,
        spp: u32,
        num_pixels: usize,
    ) -> usize {
        let spp_usize = (spp as usize).max(1);
        let Some(ns_per_tuple) = ema_ns_per_tuple.filter(|v| *v > 0.0) else {
            let first_dispatch_pixels = (FIRST_DISPATCH_MAX_TUPLES / spp_usize).max(1);
            return byte_budget_pixels
                .min(first_dispatch_pixels)
                .min(num_pixels)
                .max(1);
        };
        let target_tuples = (TARGET_CHUNK_MS * 1.0e6 / ns_per_tuple).max(1.0);
        // `target_tuples` is clamped to >= 1.0 and finite for a positive `ns_per_tuple`; the
        // conversion saturates and the result is clamped to the byte budget below.
        let target_pixels =
            crate::cast::f64_to_usize((target_tuples / spp_usize as f64).floor()).max(1);
        let min_pixels = chunk_pixels_for(MIN_CHUNK_BYTES, spp, num_pixels).min(byte_budget_pixels);
        target_pixels.clamp(min_pixels, byte_budget_pixels)
    }
}

/// How many pixels one dispatch covers, given a byte budget for its output buffers.
///
/// A pixel's `spp` samples always stay in one dispatch, so the budget is divided by `spp`
/// first. Always at least 1 -- a single
/// pixel over budget is still dispatched rather than looping forever on a zero-width
/// chunk -- and never more than the frame has. Also never large enough to need more than
/// [`MAX_WORKGROUPS_PER_DIMENSION`] workgroups -- see that constant's doc comment.
pub fn chunk_pixels_for(budget_bytes: usize, spp: u32, num_pixels: usize) -> usize {
    let budget_tuples = budget_bytes / (FLOATS_PER_TUPLE * size_of::<f32>());
    let dispatch_limited_tuples = MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE;
    let tuples_per_chunk = budget_tuples.min(dispatch_limited_tuples);
    (tuples_per_chunk / spp as usize).max(1).min(num_pixels)
}

/// The pixels of the chunk that starts at `first_pixel` of a pass over `num_pixels`: a whole
/// chunk of `chunk_pixels`, or what is left of the pass. Every chunk loop takes its length from
/// here, so consecutive chunks cover each pixel exactly once.
pub(super) fn chunk_len(chunk_pixels: usize, first_pixel: usize, num_pixels: usize) -> usize {
    chunk_pixels.min(num_pixels.saturating_sub(first_pixel))
}

/// [`environment_params`]'s return value: `(env_mode, temp_k, spot_mult, exposure,
/// light_yaw, light_pitch, use_d65, studio_model, backdrop)`. `use_d65` mirrors
/// `optics::raytracer::environment::sample_studio_environment_with_rig`'s own
/// `preset.uses_d65()` check -- see
/// `renderer::buffers::GpuTransportParams::studio_use_d65`'s doc comment.
pub type EnvironmentParams = (u32, f32, f32, f32, f32, f32, bool, u32, f32);

/// Maps an [`EnvironmentSource`] onto the megakernel's `env_mode` and its studio-rig
/// parameters. See [`EnvironmentParams`] for the tuple's fields.
///
/// An HDR map's studio-rig fields are unused by the shader's `HDR_MAP` branch, so they are
/// zeroed here rather than passed through. The map's exposure and yaw ride in
/// `GpuTransportParams` (`with_hdr_of`), not in this tuple.
///
/// Infallible, so it returns the tuple directly rather than a `Result`.
/// [`super::GpuFrameError::UnsupportedEnvironment`] is raised by `FrameSceneBuffers::ensure`
/// for an oversized HDR map.
pub const fn environment_params(environment: EnvironmentSource<'_>) -> EnvironmentParams {
    match environment {
        EnvironmentSource::Studio {
            preset,
            exposure,
            light_yaw,
            light_pitch,
            backdrop,
            ..
        } => (
            transport_env_mode::STUDIO_RIG,
            illuminant_temperature_k(preset),
            preset.params().spot_mult,
            exposure,
            light_yaw,
            light_pitch,
            preset.uses_d65(),
            preset.model().gpu_id(),
            backdrop,
        ),
        EnvironmentSource::HdrMap { .. } => (
            transport_env_mode::HDR_MAP,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            false,
            0,
            0.0,
        ),
    }
}

#[cfg(test)]
mod ring_tests {
    use std::collections::VecDeque;

    use super::ring_slot;

    /// Plays chunks `0..chunks` through a ring of `ring` slots: every chunk takes its slot, joins
    /// the pending queue, and the oldest is drained once the queue holds `limit` chunks (plus,
    /// with a `seed`, early drains at pseudo-random moments). Returns whether a chunk ever met a
    /// still pending chunk in its own slot, and the deepest the queue got.
    fn play(ring: usize, limit: usize, chunks: usize, seed: Option<u64>) -> (bool, usize) {
        let mut state = seed.unwrap_or(0);
        let mut pending: VecDeque<usize> = VecDeque::new();
        let mut conflict = false;
        let mut deepest = 0;
        for chunk in 0..chunks {
            let slot = ring_slot(chunk, ring);
            conflict |= pending.contains(&slot);
            pending.push_back(slot);
            deepest = deepest.max(pending.len());
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            if pending.len() >= limit || (seed.is_some() && (state >> 33) % 3 == 0) {
                pending.pop_front();
            }
        }
        (conflict, deepest)
    }

    #[test]
    fn a_ring_slot_is_never_reused_while_its_chunk_is_queued() {
        for ring in 2..=4_usize {
            for seed in 0..64_u64 {
                for chunks in [1, 2, 3, 7, 50, 333] {
                    // The batch rule: after a dispatch, drain the oldest once the queue holds R.
                    let (conflict, deepest) = play(ring, ring, chunks, Some(seed));
                    assert!(
                        !conflict,
                        "ring {ring}, seed {seed}, {chunks} chunks: a pending slot was reused"
                    );
                    assert!(deepest <= ring, "the queue never outgrows the ring");
                }
            }
        }
    }

    #[test]
    fn one_chunk_too_many_in_flight_does_collide() {
        // The test above can fail: letting the queue grow to R + 1 reuses a pending slot.
        for ring in 2..=4_usize {
            let (conflict, _) = play(ring, ring + 1, 50, None);
            assert!(conflict, "ring {ring} must collide at depth {}", ring + 1);
        }
    }

    #[test]
    fn slots_cycle_through_the_whole_ring() {
        for ring in 2..=4_usize {
            let slots: Vec<usize> = (0..ring * 2).map(|chunk| ring_slot(chunk, ring)).collect();
            let expected: Vec<usize> = (0..ring).chain(0..ring).collect();
            assert_eq!(slots, expected);
        }
    }
}
