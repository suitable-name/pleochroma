//! wasm32-only async counterparts to [`GpuFrameRenderer::new`]/[`GpuFrameRenderer::accumulate`].
//!
//! A separate `impl` block, not `#[cfg]` branches inside the existing methods: a
//! browser's main thread must never block, so there is no OS thread for
//! `pollster::block_on` to park and no `Device::poll(Maintain::Wait)` to synchronously
//! drive a `Buffer::map_async` callback the way native's `compute::begin_map_read`/
//! `finish_map_read` do. Both methods below are genuinely `async fn`s that `.await`
//! `wgpu`'s own futures -- a different control-flow shape that would make non-wasm32
//! callers pay `async`/`.await` for no reason if forced into the same signatures.
//!
//! This path runs on the native path's persistent buffers and helpers: the scene buffers
//! ([`super::scene_buffers::FrameSceneBuffers`], with the device's shared HDR upload), the
//! per-slot output, reduced-pixel, staging and params buffers, `build_chunk_bind_group` and
//! `dispatch_reduce`. Nothing is allocated per chunk; a call writes only the params uniform of
//! its chunk. It is always the megakernel and traces a convex stone only.
//!
//! There is no double-buffered chunk overlap here, unlike native. Awaiting `map_read_async`
//! yields to the browser at no CPU cost, so there is no idle window to hide by queuing the
//! next chunk early. [`GpuFrameRenderer::accumulate_async`] dispatches, copies and awaits
//! each chunk in turn.

use glam::Vec3;

use crate::{
    optics::{
        raytracer::{FrameSolveReport, environment::environment_white_balance},
        tables::OpticsTables,
    },
    renderer::{
        buffers::{GpuCameraParams, GpuGemMaterial},
        gpu::{GpuContext, MEGAKERNEL_STORAGE_BUFFERS, compute, lost_light},
    },
};

use super::{
    CHUNK_BUDGET_BYTES, ChunkFrameState, ChunkSlotResources, GpuFrameError, GpuFrameScene,
    GpuPipelineKind, REDUCE_SHADER_SRC, TurnRequest,
    accumulate::preflight_browser_frame,
    bind_groups::build_chunk_bind_group,
    classify_material_with_tables,
    dispatch::{build_chunk_params, count_u32, environment_params, ring_slot, workgroups_for},
    failure::{frame_error, merge_frame_sums, scope_decline},
    kernel_patch::KernelPatch,
    readback::{PIXEL_OUTPUT_FLOATS, copy_to_existing_staging_detached},
    renderer::{DEFAULT_RING, GpuFrameRenderer, empty_slots},
    scene_buffers::{FrameSceneBuffers, SceneBufferInputs},
};

impl GpuFrameRenderer {
    /// Async, wasm32-only counterpart to [`Self::new`]: acquires a GPU device and
    /// compiles `reduce_xyz_main` without blocking the browser's main thread; the
    /// `transport_main` kernels compile lazily per material class, as in [`Self::new`].
    ///
    /// Awaits [`GpuContext::acquire_async`] directly, not the `pollster::block_on` wrapper
    /// behind [`GpuContext::acquire`]. Pipeline compilation is synchronous on every target,
    /// so nothing else here needs `.await`.
    ///
    /// The renderer starts on the default [`GpuPipelineKind`], and [`Self::accumulate_async`] always
    /// runs the megakernel: it never reads the pipeline kind, so [`Self::set_pipeline_kind`] has
    /// no effect on it.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::new`]'s -- most commonly, the browser has no WebGPU
    /// support or no compatible adapter (Safari without the WebGPU flag, or a machine
    /// whose driver stack the browser declines to expose).
    pub async fn new_async() -> Result<Self, GpuFrameError> {
        let ctx = GpuContext::acquire_async()
            .await
            .map_err(GpuFrameError::Acquire)?;
        let available = ctx.device.limits().max_storage_buffers_per_shader_stage;
        if available < MEGAKERNEL_STORAGE_BUFFERS {
            return Err(GpuFrameError::DeviceLimits {
                needed: MEGAKERNEL_STORAGE_BUFFERS,
                available,
            });
        }
        let info = ctx.adapter.get_info();
        let adapter_label = format!("{} ({:?})", info.name, info.backend);
        let reduce_pipeline = compute::create_persisted_compute_pipeline(
            &ctx.device,
            &info,
            "reduce_xyz_main",
            REDUCE_SHADER_SRC,
            "reduce_xyz_main",
            &[],
        );
        Ok(Self {
            ctx,
            pipeline_generic: std::sync::OnceLock::new(),
            pipelines_specialised: std::collections::HashMap::new(),
            reduce_pipeline,
            adapter_label,
            ring: DEFAULT_RING,
            outputs: empty_slots(DEFAULT_RING),
            pixel_outputs: empty_slots(DEFAULT_RING),
            staging: empty_slots(DEFAULT_RING),
            params_buffers: empty_slots(DEFAULT_RING),
            reduce_params_buffers: empty_slots(DEFAULT_RING),
            scene_buffers: None,
            #[cfg(not(target_arch = "wasm32"))]
            stream_source: None,
            xyz_scratch: vec![Vec::new(); DEFAULT_RING],
            lost: FrameSolveReport::default(),
            kernel_patch: KernelPatch::default(),
            chunk_budget_bytes: CHUNK_BUDGET_BYTES,
            ns_per_tuple_ema: None,
            last_scene_key: None,
            measured_chunk_tuples: None,
            timing_mode: super::workload::TimingKeyMode::default(),
            timing_owner: None,
            timing_inherited: false,
            pipeline_kind: GpuPipelineKind::default(),
            poisoned: false,
            turn_in_progress: false,
            surface: crate::renderer::buffers::GpuSurfaceScene::default(),
            live: super::live::LiveState::default(),
            estimator: None,
            sorted: super::sorted::SortedState::default(),
            #[cfg(any(test, feature = "gpu-self-test"))]
            chunks_dispatched: std::sync::atomic::AtomicUsize::new(0),
            async_frame: super::open_frame::OpenFrame::default(),
            #[cfg(test)]
            test_oom_at_chunk: None,
            #[cfg(test)]
            test_invalid_call_in_preparation: None,
        })
    }

    /// Async, wasm32-only counterpart to [`Self::accumulate`] -- same inputs, same
    /// summed-XYZ-into-`accum` contract, same decline conditions
    /// ([`GpuFrameError::SceneDeclined`] for a material the GPU cannot encode,
    /// [`GpuFrameError::UnsupportedEnvironment`] for an HDR map above one storage binding),
    /// but chunk-at-a-time rather than two-deep pipelined (see the module docs).
    ///
    /// Every chunk runs inside error scopes and its errors are read before its sums are taken:
    /// a browser reports uncaptured errors later than the call that caused them, so a rejected
    /// dispatch would otherwise read back stale data and end `Ok`. A chunk is at most
    /// the first-dispatch size of the native path, as this path has no clock to size it by.
    /// After an `Err`, `accum` is as it was, and the renderer is settled as after a
    /// failed native turn.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate`]'s. A convex stone only: the scene's planes are
    /// uploaded and there is no tool list, so a concave stone is traced elsewhere.
    pub async fn accumulate_async(
        &mut self,
        scene: &GpuFrameScene<'_>,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), GpuFrameError> {
        let budget = preflight_browser_frame(
            &TurnRequest::whole_run(scene, &[], spp),
            self.surface.as_scene(),
            sample_offset,
            accum.len(),
            &self.ctx.device.limits(),
            self.chunk_budget_bytes,
        )?;
        let mut sums = Vec::new();
        crate::renderer::scene_admission::resize_sums(&mut sums, accum.len())
            .map_err(|reason| GpuFrameError::InvalidRequest(reason.into()))?;
        let outcome = self
            .sum_frame_async(scene, (sample_offset, spp), budget, &mut sums)
            .await;
        merge_frame_sums(accum, &sums, outcome)
    }

    /// The setup and chunk loop of [`Self::accumulate_async`], summing into `accum`.
    async fn sum_frame_async(
        &mut self,
        scene: &GpuFrameScene<'_>,
        samples: (u32, u32),
        budget: usize,
        accum: &mut [Vec3],
    ) -> Result<(), GpuFrameError> {
        // The browser's bind groups hold no optics-table buffer.
        let pipeline_class = classify_material_with_tables(scene.material, OpticsTables::Off);
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        // A frame whose future was dropped never ran its end: its staging slots may hold a
        // pending map, so they are rebuilt.
        if self.async_frame.begin() {
            self.staging.fill_with(|| None);
        }
        let outcome = self
            .frame_async(scene, pipeline_class, samples, budget, accum)
            .await;
        self.async_frame.close();
        outcome
    }

    /// The part of [`Self::sum_frame_async`] after the request checks: the scene upload and the
    /// chunk loop.
    async fn frame_async(
        &mut self,
        scene: &GpuFrameScene<'_>,
        pipeline_class: u32,
        (sample_offset, spp): (u32, u32),
        budget: usize,
        accum: &mut [Vec3],
    ) -> Result<(), GpuFrameError> {
        let num_pixels = accum.len();
        if spp == 0 || num_pixels == 0 {
            return Ok(());
        }

        self.check_uncaptured_error()?;
        self.ensure_specialized_pipeline(pipeline_class);
        let chunk_pixels = Self::next_chunk_pixels(None, budget, spp, num_pixels);
        self.ensure_capacity(chunk_pixels * spp as usize);
        self.ensure_pixel_capacity(chunk_pixels);
        self.ensure_staging_capacity(chunk_pixels);
        self.ensure_params_buffers();
        self.ensure_reduce_params_buffers();

        let ideal_surface = self.ensure_scene_buffers_async(scene, spp)?;
        let call = AsyncCallInputs::new(
            self,
            scene,
            pipeline_class,
            spp,
            sample_offset,
            ideal_surface,
        );
        let frame_buffers = self
            .scene_buffers
            .as_ref()
            .expect("ensure_scene_buffers_async just stored them");
        let mut lost = FrameSolveReport::default();
        let outcome = self
            .run_chunks_async(&call.state, frame_buffers, chunk_pixels, (accum, &mut lost))
            .await;
        match &outcome {
            Ok(()) => self.lost.merge(lost),
            Err(error) => self.settle_after_error(error),
        }
        outcome
    }

    /// Writes the scene of `scene` into the renderer's scene buffers, built on the first call.
    /// They stay in the renderer across the chunk loop, so a future dropped inside it loses
    /// nothing. An oversized HDR map declines as on the native path (see `prepare_turn`).
    fn ensure_scene_buffers_async(
        &mut self,
        scene: &GpuFrameScene<'_>,
        spp: u32,
    ) -> Result<bool, GpuFrameError> {
        let camera_params = camera_params_of(scene, spp);
        let surface = crate::optics::raytracer::surface::PreparedSurface::new(
            scene.facet_finishes,
            self.surface.as_scene(),
            scene.planes.len(),
        );
        let gpu_material = crate::renderer::buffers::GpuSurfaceScene::apply_prepared_to_material(
            &surface,
            GpuGemMaterial::try_encode(scene.material)
                .map_err(crate::renderer::gpu_backend::GpuSceneDecline::Zone)?,
        );
        let gpu_finishes = crate::renderer::buffers::encode_facet_surfaces(
            surface.surface().facet_surfaces,
            surface.finishes(),
            scene.planes.len(),
        );
        let ideal_surface = surface.is_ideal();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.stream_source = None;
        }
        let frame_buffers = FrameSceneBuffers::ensure(
            self.scene_buffers.take(),
            &self.ctx,
            &SceneBufferInputs {
                camera_params: &camera_params,
                material: &gpu_material,
                planes: scene.planes,
                facet_finishes: &gpu_finishes,
                environment: scene.environment,
            },
        )?;
        self.scene_buffers = Some(frame_buffers);
        Ok(ideal_surface)
    }

    /// The chunk loop of [`Self::accumulate_async`]: one chunk at a time, each awaited and summed
    /// into `accum` before the next is recorded.
    async fn run_chunks_async(
        &self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        chunk_pixels: usize,
        (accum, lost): (&mut [Vec3], &mut FrameSolveReport),
    ) -> Result<(), GpuFrameError> {
        let num_pixels = accum.len();
        let mut first_pixel = 0usize;
        let mut chunk_index = 0usize;
        while first_pixel < num_pixels {
            self.check_device_error()?;
            let pixels_this_chunk =
                super::dispatch::chunk_len(chunk_pixels, first_pixel, num_pixels);
            let memory = self
                .ctx
                .device
                .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let validation = self
                .ctx
                .device
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let submitted = self.submit_chunk_async(
                state,
                frame_buffers,
                chunk_index,
                first_pixel,
                pixels_this_chunk,
            );
            // Both guards are consumed before the first await: a guard is never Send, the futures are.
            let invalid = validation.pop();
            let exhausted = memory.pop();
            let invalid = invalid.await;
            let exhausted = exhausted.await;
            scope_decline(
                exhausted.map(|error| error.to_string()),
                invalid.map(|error| error.to_string()),
            )?;
            let slot = submitted?;
            let staging = &self.staging[slot]
                .as_ref()
                .expect("ensure_staging_capacity just populated every slot")
                .buffer;

            // Awaits the browser's own resolution of map_async -- see map_read_async's
            // doc comment for why this needs no Device::poll call, unlike native's
            // finish_map_read. Returns GpuFrameError::DeviceLost on a mapping failure,
            // propagated here with `?`.
            let xyz: Vec<f32> = map_read_async(staging, pixels_this_chunk * PIXEL_OUTPUT_FLOATS)
                .await
                .map_err(|error| match error {
                    GpuFrameError::DeviceLost(symptom) => {
                        frame_error(self.ctx.classify_failed_operation(&symptom))
                    }
                    other => other,
                })?;
            self.check_device_error()?;

            // xyz already holds reduce_xyz_main's GPU-summed per-pixel triples and, behind
            // them, the lost-light values.
            lost_light::record_tail(lost, &xyz[pixels_this_chunk * 3..], |local| {
                count_u32(first_pixel + local)
            });
            for local_pixel in 0..pixels_this_chunk {
                let base = local_pixel * 3;
                accum[first_pixel + local_pixel] +=
                    Vec3::new(xyz[base], xyz[base + 1], xyz[base + 2]);
            }

            first_pixel += pixels_this_chunk;
            chunk_index += 1;
        }

        Ok(())
    }

    /// Records one chunk of [`Self::accumulate_async`]: the transport dispatch, the
    /// GPU-side per-pixel XYZ reduction (`dispatch_reduce`, as native's `dispatch_chunk` -- see
    /// that function's "Why a second dispatch" doc comment), and the copy of the reduced
    /// triples into the ring slot's persistent staging buffer. Returns the slot index, for
    /// [`map_read_async`] to await. Nothing here blocks.
    ///
    /// Only the chunk's params uniform is written: the scene buffers, the output buffers, the
    /// staging buffer and the params buffers all persist (see the module docs).
    ///
    /// The submissions are detached: a browser queue returns no submission index and nothing
    /// here waits on one (see `compute::submit_detached`).
    ///
    /// # Errors
    ///
    /// What [`Self::operation_failed`] makes of a submission that did not start; the browser
    /// backend never reports that.
    fn submit_chunk_async(
        &self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        chunk_index: usize,
        first_pixel: usize,
        pixels_this_chunk: usize,
    ) -> Result<usize, GpuFrameError> {
        let tuples = pixels_this_chunk * state.spp as usize;
        let params = build_chunk_params(state, first_pixel, pixels_this_chunk);
        let slot = ring_slot(chunk_index, self.ring);
        let ChunkSlotResources {
            outputs,
            pixel_output,
            staging_buffer,
            params_buf,
        } = self.resolve_chunk_slot_resources(slot, tuples, pixels_this_chunk);
        self.ctx
            .queue
            .write_buffer(params_buf, 0, bytemuck::bytes_of(&params));

        let pipeline = self.pipeline_for_class(state.pipeline_class);
        let bind_group = build_chunk_bind_group(
            &self.ctx,
            pipeline,
            frame_buffers,
            params_buf,
            state.packed_len,
            outputs,
            (None, None),
        );
        compute::dispatch_detached(
            &self.ctx.device,
            &self.ctx.queue,
            pipeline,
            &bind_group,
            (workgroups_for(tuples), 1, 1),
        )
        .map_err(|e| self.operation_failed(&e))?;

        self.dispatch_reduce(state.spp, slot, pixels_this_chunk, outputs, pixel_output)?;

        copy_to_existing_staging_detached::<f32>(
            &self.ctx.device,
            &self.ctx.queue,
            &pixel_output.buffer,
            staging_buffer,
            pixels_this_chunk * PIXEL_OUTPUT_FLOATS,
        )
        .map_err(|e| self.operation_failed(&e))?;
        Ok(slot)
    }
}

/// Per-call inputs of [`GpuFrameRenderer::accumulate_async`], encoded once and read by every
/// chunk: the per-frame constants the native path builds.
///
/// This path keeps no per-call buffers: the scene buffers live in the renderer and are written
/// by `FrameSceneBuffers::ensure`.
struct AsyncCallInputs<'a> {
    /// The per-frame constants, built as the native path builds them.
    state: ChunkFrameState<'a>,
}

impl<'a> AsyncCallInputs<'a> {
    /// Encodes the per-call constants.
    fn new(
        renderer: &GpuFrameRenderer,
        scene: &'a GpuFrameScene<'a>,
        pipeline_class: u32,
        spp: u32,
        sample_offset: u32,
        ideal_surface: bool,
    ) -> Self {
        let (
            env_mode,
            temp_k,
            spot_mult,
            exposure,
            light_yaw,
            light_pitch,
            use_d65,
            studio_model,
            backdrop,
        ) = environment_params(scene.environment);
        // The same per-frame state the native path builds, so `build_chunk_params` is the one
        // place the transport uniforms are assembled. This path traces no concave tools.
        let state = ChunkFrameState {
            scene: *scene,
            packed_len: scene.planes.len(),
            tool_count: 0,
            pipeline_class,
            sample_offset,
            spp,
            env_mode,
            temp_k,
            spot_mult,
            exposure,
            light_yaw,
            light_pitch,
            // See `GpuFrameRenderer::prepare_turn`.
            white_balance: environment_white_balance(scene.environment),
            use_d65,
            studio_model,
            backdrop,
            // The renderer's own choice, else the process default (`set_estimator`). No
            // Tray Reflection guard is needed here: `accumulate_async` refuses a tray scene
            // (`TrayVariant`) before it gets this far.
            estimator: renderer.frame_estimator(),
            ideal_surface,
        };
        Self { state }
    }
}

/// The camera uniform of a call: the full frame's size and `spp`, as the native turn writes it.
const fn camera_params_of(scene: &GpuFrameScene<'_>, spp: u32) -> GpuCameraParams {
    GpuCameraParams {
        origin: scene.camera.origin.to_array(),
        fov_tan: scene.camera.fov_tan,
        forward: scene.camera.forward.to_array(),
        width: scene.width as f32,
        right: scene.camera.right.to_array(),
        height: scene.height as f32,
        up: scene.camera.up.to_array(),
        num_samples: spp,
    }
}

/// Awaits `staging`'s `Buffer::map_async` callback and reads back `count` `T`s, wasm32
/// only.
///
/// The browser resolves `GPUBuffer.mapAsync` on its own event loop, so awaiting the channel
/// is enough. Native's `compute::finish_map_read` instead blocks on `Device::poll`, which a
/// browser main thread cannot do.
///
/// `staging` is a persistent ring-slot buffer that may be larger than the read: only the first
/// `count * size_of::<T>()` bytes are mapped and read, and the buffer is unmapped on every path
/// that started a mapping, including cancellation.
///
/// # Errors
///
/// Returns [`GpuFrameError::DeviceLost`] if `staging` is smaller than the read (checked before
/// mapping), or on a dropped callback, a failed mapping, or an unreadable mapped range, for
/// [`GpuFrameRenderer::accumulate_async`] to propagate with `?`. No timeout bounds the wait,
/// unlike `compute::GPU_WAIT_TIMEOUT` on native: a `mapAsync` that never resolves leaves this
/// future pending.
async fn map_read_async<T: bytemuck::Pod>(
    staging: &wgpu::Buffer,
    count: usize,
) -> Result<Vec<T>, GpuFrameError> {
    let bytes = (count * size_of::<T>()) as wgpu::BufferAddress;
    if staging.size() < bytes {
        return Err(GpuFrameError::DeviceLost(format!(
            "staging buffer holds {} bytes, expected at least {bytes}",
            staging.size()
        )));
    }
    crate::renderer::gpu::async_readback::with_registered_map(
        || staging.unmap(),
        || {
            let (tx, rx) = futures_channel::oneshot::channel();
            staging
                .slice(..bytes)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send(result);
                });
            async move {
                rx.await
                    .map_err(|_| {
                        GpuFrameError::DeviceLost(
                            "wgpu buffer-mapping callback was dropped before it fired".to_owned(),
                        )
                    })?
                    .map_err(|e| {
                        GpuFrameError::DeviceLost(format!("wgpu buffer mapping failed: {e}"))
                    })
            }
        },
        || {
            staging
                .slice(..bytes)
                .get_mapped_range()
                .map(|data| bytemuck::cast_slice::<u8, T>(&data).to_vec())
                .map_err(|e| {
                    GpuFrameError::DeviceLost(format!("mapped buffer range could not be read: {e}"))
                })
        },
    )
    .await
}

/// The async entry points return `Send` futures on wasm32 (wgpu's
/// `fragile-send-sync-non-atomic-wasm` feature), checked at compile time.
const _: () = {
    fn accumulate_async_is_send(r: &mut GpuFrameRenderer, s: &GpuFrameScene<'_>, a: &mut [Vec3]) {
        fn is_send<T: Send>(_: T) {}
        is_send(r.accumulate_async(s, 0, 1, a));
        is_send(GpuFrameRenderer::new_async());
    }
    let _ = accumulate_async_is_send;
};
