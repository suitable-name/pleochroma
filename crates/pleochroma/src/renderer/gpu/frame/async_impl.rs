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
//! There is no double-buffered chunk overlap here, unlike native. Awaiting `map_read_async`
//! yields to the browser at no CPU cost, so there is no idle window to hide by queuing the
//! next chunk early. [`GpuFrameRenderer::accumulate_async`] dispatches, copies and awaits
//! each chunk in turn.

use glam::Vec3;
use wgpu::BufferUsages;

use crate::{
    optics::{
        raytracer::{EnvironmentSource, environment::environment_white_balance},
        tables::OpticsTables,
    },
    renderer::{
        buffers::{GpuCameraParams, GpuGemMaterial, GpuTransportParams},
        env_map_gpu::HdrEnvGpuData,
        gpu::{GpuContext, MEGAKERNEL_STORAGE_BUFFERS, compute},
    },
};

use super::{
    CHUNK_BUDGET_BYTES, ChunkFrameState, GpuFrameError, GpuFrameScene, GpuPipelineKind,
    REDUCE_SHADER_SRC,
    bind_groups::{TransportDispatchArgs, build_bind_group},
    classify_material_with_tables,
    dispatch::{
        build_chunk_params, chunk_pixels_for, count_u32, environment_params, ring_slot,
        workgroups_for,
    },
    readback::GpuReduceParams,
    renderer::{DEFAULT_RING, GpuFrameRenderer, empty_slots},
};

// The async fns here hold wgpu web-backend types (browser-side Rc handles, so !Send). wasm32 is
// single-threaded, so the lint does not apply; see GpuContext::acquire_async.
#[expect(
    clippy::future_not_send,
    reason = "wasm32-unknown-unknown has no second thread to send a future to; see the \
              module-level comment above this impl block"
)]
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
            xyz_scratch: vec![Vec::new(); DEFAULT_RING],
            chunk_budget_bytes: CHUNK_BUDGET_BYTES,
            ns_per_tuple_ema: None,
            last_scene_key: None,
            measured_chunk_tuples: None,
            timing_mode: super::workload::TimingKeyMode::default(),
            timing_owner: None,
            timing_inherited: false,
            timing_memory: Vec::new(),
            pipeline_kind: GpuPipelineKind::default(),
            wavefront_pipelines: std::collections::HashMap::new(),
            poisoned: false,
            turn_in_progress: false,
            surface: crate::renderer::buffers::GpuSurfaceScene::default(),
            live: super::live::LiveState::default(),
            optics_tables: super::tables_buffer::OpticsTablesGpu::default(),
            tables_in_use: false,
            tray_shadow: super::tray_shadow_buffer::TrayShadowGpu::default(),
            estimator: None,
            staged: super::staged::StagedState::default(),
            sorted: super::sorted::SortedState::default(),
            engine_memory: super::failure::EngineMemory::default(),
            #[cfg(any(test, feature = "gpu-self-test"))]
            chunks_dispatched: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// Async, wasm32-only counterpart to [`Self::accumulate`] -- same inputs, same
    /// summed-XYZ-into-`accum` contract, same decline conditions
    /// ([`GpuFrameError::UnsupportedMaterial`]/[`GpuFrameError::UnsupportedEnvironment`]),
    /// but chunk-at-a-time rather than two-deep pipelined (see the module docs).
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
        if scene.environment.tray_shadow().is_some() || scene.environment.tray_mirror().is_some() {
            return Err(GpuFrameError::TrayVariant);
        }
        // The browser's bind groups hold no optics-table buffer: this path never runs the table
        // variant, whatever the process default says.
        let pipeline_class = classify_material_with_tables(scene.material, OpticsTables::Off);
        let num_pixels = scene.width as usize * scene.height as usize;
        if accum.len() != num_pixels {
            return Err(GpuFrameError::InvalidRequest(format!(
                "the accumulation buffer holds {} entries for a {}x{} frame",
                accum.len(),
                scene.width,
                scene.height
            )));
        }
        if spp == 0 || num_pixels == 0 {
            return Ok(());
        }
        // The plane buffer is bound whole, and the shader takes its plane count from the
        // binding: an empty list has no valid binding.
        if scene.planes.is_empty() {
            return Err(GpuFrameError::InvalidRequest(
                "the scene has no facet planes".to_string(),
            ));
        }
        if spp as usize > super::MAX_WORKGROUPS_PER_DIMENSION * super::WORKGROUP_SIZE {
            return Err(GpuFrameError::InvalidRequest(format!(
                "{spp} samples per pixel exceed what one dispatch holds"
            )));
        }

        // See Self::accumulate_turn_body's identical check.
        if !scene.material.gpu_supported() {
            return Err(GpuFrameError::UnsupportedMaterial(
                scene.material.name.clone(),
            ));
        }

        self.check_uncaptured_error()?;
        let call = AsyncCallInputs::new(self, scene, pipeline_class, spp, sample_offset)?;

        self.ensure_specialized_pipeline(pipeline_class);

        let chunk_pixels = chunk_pixels_for(self.chunk_budget_bytes, spp, num_pixels);
        self.ensure_capacity(chunk_pixels * spp as usize);
        self.ensure_pixel_capacity(chunk_pixels);

        let mut first_pixel = 0usize;
        let mut chunk_index = 0usize;
        while first_pixel < num_pixels {
            self.check_uncaptured_error()?;
            let pixels_this_chunk = chunk_pixels.min(num_pixels - first_pixel);
            let staging =
                self.submit_chunk_async(&call, chunk_index, first_pixel, pixels_this_chunk);

            // Awaits the browser's own resolution of map_async -- see map_read_async's
            // doc comment for why this needs no Device::poll call, unlike native's
            // finish_map_read. Returns GpuFrameError::DeviceLost on a mapping failure,
            // propagated here with `?`.
            let xyz: Vec<f32> = map_read_async(&staging, pixels_this_chunk * 3)
                .await
                .map_err(|error| {
                    GpuFrameError::DeviceLost(self.ctx.failure_with_symptom(&error.to_string()))
                })?;
            self.check_uncaptured_error()?;

            // xyz already holds reduce_xyz_main's GPU-summed per-pixel triples.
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
    /// GPU-side per-pixel XYZ reduction (mirroring native's `dispatch_chunk` -- see that
    /// function's "Why a second dispatch" doc comment), and the copy of the reduced
    /// triples into a fresh staging buffer, which is returned for [`map_read_async`] to
    /// await. Nothing here blocks.
    ///
    /// Re-uploads every buffer, and the reduce params, on each chunk via `build_bind_group`.
    /// Unlike the native pipelined path (`build_chunk_bind_group`), nothing persists between
    /// chunks here.
    fn submit_chunk_async(
        &self,
        call: &AsyncCallInputs<'_>,
        chunk_index: usize,
        first_pixel: usize,
        pixels_this_chunk: usize,
    ) -> wgpu::Buffer {
        let spp = call.state.spp;
        let tuples = pixels_this_chunk * spp as usize;
        let (camera_params, params) = call.chunk_params(first_pixel, pixels_this_chunk);

        let outputs = self.outputs[ring_slot(chunk_index, self.ring)]
            .as_ref()
            .expect("ensure_capacity just populated every slot");

        let bind_args = TransportDispatchArgs {
            ctx: &self.ctx,
            pipeline: self.pipeline_for_class(call.state.pipeline_class),
            camera_params: &camera_params,
            params: &params,
            material: &call.gpu_material,
            planes: call.state.scene.planes,
            facet_finishes: &call.gpu_finishes,
            outputs,
            hdr_env: &call.hdr_env,
            tray_shadow: None,
        };

        let bind_group = build_bind_group(&bind_args);
        let workgroups = workgroups_for(tuples);
        let _ = compute::dispatch(
            &self.ctx.device,
            &self.ctx.queue,
            bind_args.pipeline,
            &bind_group,
            (workgroups, 1, 1),
        );

        let pixel_output = self.pixel_outputs[ring_slot(chunk_index, self.ring)]
            .as_ref()
            .expect("ensure_pixel_capacity just populated every slot");
        let reduce_params = GpuReduceParams {
            num_pixels: count_u32(pixels_this_chunk),
            num_samples: spp,
            _pad0: 0,
            _pad1: 0,
        };
        let reduce_params_buf = compute::upload(
            &self.ctx.device,
            "reduce xyz params (wasm32 async)",
            std::slice::from_ref(&reduce_params),
            BufferUsages::UNIFORM,
        );
        let reduce_bind_group = compute::bind_buffers(
            &self.ctx.device,
            "reduce xyz bind group (wasm32 async)",
            &self.reduce_pipeline,
            &[
                (0, &reduce_params_buf),
                (1, outputs.xyz()),
                (2, &pixel_output.buffer),
            ],
        );
        let reduce_workgroups = workgroups_for(pixels_this_chunk);
        let _ = compute::dispatch(
            &self.ctx.device,
            &self.ctx.queue,
            &self.reduce_pipeline,
            &reduce_bind_group,
            (reduce_workgroups, 1, 1),
        );

        let (staging, _copy_index) = compute::copy_to_staging::<f32>(
            &self.ctx.device,
            &self.ctx.queue,
            &pixel_output.buffer,
            pixels_this_chunk * 3,
            "transport out pixel xyz staging (wasm32 async)",
        );
        staging
    }
}

/// Per-call inputs of [`GpuFrameRenderer::accumulate_async`], encoded once and read by every
/// chunk.
///
/// These are the environment and white-balance parameters, the encoded material and facet
/// finishes, and the HDR environment upload. This path keeps no scene buffers across calls.
struct AsyncCallInputs<'a> {
    /// The per-frame constants, built as the native path builds them.
    state: ChunkFrameState<'a>,
    gpu_material: GpuGemMaterial,
    gpu_finishes: Vec<u32>,
    hdr_env: HdrEnvGpuData,
}

impl<'a> AsyncCallInputs<'a> {
    /// Encodes the per-call inputs. Declines [`GpuFrameError::UnsupportedEnvironment`] for an
    /// oversized HDR map, the same check as `build_hdr_env`, repeated because this path has
    /// no `FrameSceneBuffers`.
    fn new(
        renderer: &GpuFrameRenderer,
        scene: &'a GpuFrameScene<'a>,
        pipeline_class: u32,
        spp: u32,
        sample_offset: u32,
    ) -> Result<Self, GpuFrameError> {
        let hdr_env = match scene.environment {
            EnvironmentSource::HdrMap { map, .. } => {
                if !HdrEnvGpuData::fits_storage_binding(&renderer.ctx.device, map) {
                    return Err(GpuFrameError::UnsupportedEnvironment);
                }
                HdrEnvGpuData::upload(&renderer.ctx.device, map)
            }
            EnvironmentSource::Studio { .. } => HdrEnvGpuData::dummy(&renderer.ctx.device),
        };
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
            scene,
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
            ideal_surface: renderer.surface.is_ideal_for_cpu(),
        };
        Ok(Self {
            state,
            gpu_material: renderer
                .surface
                .apply_to_material(GpuGemMaterial::encode(scene.material)),
            gpu_finishes: renderer
                .surface
                .encode_finishes(scene.facet_finishes, scene.planes.len()),
            hdr_env,
        })
    }

    /// The camera and transport uniforms for the chunk starting at `first_pixel`.
    fn chunk_params(
        &self,
        first_pixel: usize,
        pixels_this_chunk: usize,
    ) -> (GpuCameraParams, GpuTransportParams) {
        let scene = self.state.scene;
        let camera_params = GpuCameraParams {
            origin: scene.camera.origin.to_array(),
            fov_tan: scene.camera.fov_tan,
            forward: scene.camera.forward.to_array(),
            width: scene.width as f32,
            right: scene.camera.right.to_array(),
            height: scene.height as f32,
            up: scene.camera.up.to_array(),
            num_samples: self.state.spp,
        };
        let params = build_chunk_params(&self.state, first_pixel, pixels_this_chunk);
        (camera_params, params)
    }
}

/// Awaits `staging`'s `Buffer::map_async` callback and reads back `count` `T`s, wasm32
/// only.
///
/// The browser resolves `GPUBuffer.mapAsync` on its own event loop, so awaiting the channel
/// is enough. Native's `compute::finish_map_read` instead blocks on `Device::poll`, which a
/// browser main thread cannot do.
///
/// # Errors
///
/// Returns [`GpuFrameError::DeviceLost`] on a dropped callback, a failed mapping, or an
/// unreadable mapped range, for [`GpuFrameRenderer::accumulate_async`] to propagate with
/// `?`. No timeout bounds the wait, unlike `compute::GPU_WAIT_TIMEOUT` on native: a
/// `mapAsync` that never resolves leaves this future pending.
#[expect(
    clippy::future_not_send,
    reason = "wgpu's web backend's buffer-mapping state is inherently !Send (browser-side \
              Rc handles); wasm32-unknown-unknown has no second thread to send this future \
              to regardless -- see GpuContext::acquire_async's identical allow"
)]
async fn map_read_async<T: bytemuck::Pod>(
    staging: &wgpu::Buffer,
    count: usize,
) -> Result<Vec<T>, GpuFrameError> {
    let (tx, rx) = futures_channel::oneshot::channel();
    staging
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            // The receiver is only dropped with this future, so the send cannot fail while the
            // future is awaiting it.
            let _ = tx.send(result);
        });
    rx.await
        .map_err(|_| {
            GpuFrameError::DeviceLost(
                "wgpu buffer-mapping callback was dropped before it fired".to_string(),
            )
        })?
        .map_err(|e| GpuFrameError::DeviceLost(format!("wgpu buffer mapping failed: {e}")))?;
    // Mirrors compute::finish_map_read: staging was sized by copy_to_staging::<T> for
    // precisely `count` T's, so the mapped range's length already equals `count`; `count`
    // is taken as a parameter so a size mismatch is reported instead of read past.
    let out = {
        let data = staging.slice(..).get_mapped_range().map_err(|e| {
            GpuFrameError::DeviceLost(format!("mapped buffer range could not be read: {e}"))
        })?;
        bytemuck::cast_slice::<u8, T>(&data).to_vec()
    };
    staging.unmap();
    if out.len() != count {
        return Err(GpuFrameError::DeviceLost(format!(
            "staging buffer holds {} values, expected {count}",
            out.len()
        )));
    }
    Ok(out)
}
