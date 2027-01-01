//! The per-turn setup of the accumulate loop: [`GpuFrameRenderer::prepare_turn`] and the pieces
//! it is split into, which bind the scene to the renderer and size its buffers before a chunk
//! is dispatched.

use crate::renderer::{
    buffers::GpuCameraParams,
    gpu::timing::{self, TurnSlot},
};

use super::super::{
    ChunkFrameState, GpuFrameError, GpuPipelineKind, TurnRequest, TurnSetup,
    dispatch::chunk_pixels_for,
    material_class,
    prepared::PreparedData,
    renderer::{GpuFrameRenderer, collect_applies, resolve_estimator},
    scene_buffers::{FrameSceneBuffers, SceneBufferInputs},
};

impl GpuFrameRenderer {
    /// The setup [`Self::accumulate_turn`] redoes on every turn before dispatching a chunk.
    /// Split out to keep `accumulate_turn` under clippy's function-length limit.
    ///
    /// Fallible: [`FrameSceneBuffers::ensure`] can fail to (re)build the HDR environment
    /// buffers for an oversized map. Every `EnvironmentSource` maps to an `env_mode` (see
    /// [`environment_params`](super::super::dispatch::environment_params)).
    /// A material the GPU cannot encode is declined with [`GpuFrameError::SceneDeclined`]: by
    /// the admission of the frame entries, and here by the encoding of
    /// [`PreparedData::compute`].
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::InvalidRequest`] -- the plane list is empty.
    /// [`GpuFrameError::UnsupportedEnvironment`] -- see [`FrameSceneBuffers::ensure`]'s
    /// `# Errors`. [`GpuFrameError::TrayVariant`] -- the scene carries a Stone Shadow or a Tray
    /// Reflection this renderer cannot bind (the legacy wavefront, or a device short of buffer
    /// bindings). [`GpuFrameError::LegacyWavefrontCollect`] -- see [`Self::turn_estimator`].
    pub(in super::super) fn prepare_turn<'a>(
        &mut self,
        request: &TurnRequest<'a>,
    ) -> Result<TurnSetup<'a>, GpuFrameError> {
        // The CPU half (`PreparedData::compute`) touches no renderer state beyond the fallback
        // surface; the GPU half (`bind_data`) is what `bind_prepared` runs for a picture
        // prepared on another thread.
        crate::renderer::gpu_backend::admission::check_geometry_binding(
            request.scene,
            request.tools,
            &self.ctx.device.limits(),
        )?;
        let surface = request.surface.unwrap_or(&self.surface);
        crate::renderer::scene_admission::validate_surface(surface.as_scene())
            .map_err(crate::renderer::gpu_backend::GpuSceneDecline::Invalid)?;
        let data = PreparedData::compute(request.scene, request.tools, surface.as_scene())?;
        self.bind_data(request, &data)
    }

    /// The GPU half of [`Self::prepare_turn`]: binds already derived scene data to this renderer
    /// and sizes its buffers.
    ///
    /// `data` was computed from `request.scene` and `request.tools` (and the surface finish the
    /// request is traced with): [`PreparedData::compute`] for [`Self::prepare_turn`], the
    /// picture's own data for [`Self::bind_prepared`]. Everything that reads renderer state stays
    /// here: the estimator, the workload key, the pipeline class, the buffer capacities and the
    /// scene upload, in the order they always had.
    ///
    /// # Errors
    ///
    /// As [`Self::prepare_turn`], except that the empty plane list is reported by
    /// [`PreparedData::compute`].
    pub(in super::super) fn bind_data<'a>(
        &mut self,
        request: &TurnRequest<'a>,
        data: &PreparedData,
    ) -> Result<TurnSetup<'a>, GpuFrameError> {
        let scene = request.scene;
        crate::renderer::gpu_backend::admission::check_geometry_binding(
            scene,
            request.tools,
            &self.ctx.device.limits(),
        )?;
        let num_pixels = scene.width as usize * scene.height as usize;
        let packed = data.packed();
        let gpu_material = data.gpu_material();
        let gpu_finishes = data.gpu_finishes();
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
        ) = data.environment();
        let white_balance = data.white_balance();

        // Exit collection needs the surface the CPU tracer calls ideal; the estimator is the
        // request's, else the renderer's. Both are part of what the frame costs (`note_workload`).
        let ideal_surface = data.ideal_surface();
        let estimator = self.turn_estimator(request, env_mode, studio_model, ideal_surface)?;
        let byte_budget_pixels = chunk_pixels_for(self.chunk_budget_bytes, request.spp, num_pixels);
        let byte_budget_pixels = self.storage_chunk_pixels(byte_budget_pixels, request.spp)?;
        // Uploads and pipeline preparation can change resources an earlier stream bind used.
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.stream_source = None;
        }
        self.note_workload(request, packed, &gpu_material, gpu_finishes, estimator);
        let pipeline_class = self.prepare_turn_pipeline(request)?;
        self.ensure_capacity(byte_budget_pixels * request.spp as usize);
        self.ensure_pixel_capacity(byte_budget_pixels);
        self.ensure_staging_capacity(byte_budget_pixels);
        self.ensure_params_buffers();
        self.ensure_reduce_params_buffers();

        // The camera, material, geometry and facet-finish buffers persist across chunks and
        // calls (see FrameSceneBuffers::ensure). camera_params carries the full frame's size,
        // not a chunk's.
        let camera_params = GpuCameraParams {
            num_samples: request.spp,
            ..data.camera()
        };
        // Taken out of `self.scene_buffers` and returned by value, so dispatch_chunk and
        // drain_pending_chunk can borrow `self` freely. The caller puts it back once the turn
        // is done. Called on every turn (see `accumulate_turn`).
        let mut upload_mark = timing::Mark::now();
        let frame_buffers = FrameSceneBuffers::ensure(
            self.scene_buffers.take(),
            &self.ctx,
            &SceneBufferInputs {
                camera_params: &camera_params,
                material: &gpu_material,
                planes: packed,
                facet_finishes: gpu_finishes,
                environment: scene.environment,
            },
        )?;
        upload_mark.lap_turn(self.pass_timing.as_ref(), TurnSlot::SceneUpload);

        self.check_uncaptured_error()?;
        let state = ChunkFrameState {
            scene: *scene,
            packed_len: packed.len(),
            tool_count: u32::try_from(request.tools.len())
                .expect("a stone's tool count is bounded far below u32::MAX"),
            pipeline_class,
            sample_offset: request.sample_offset,
            spp: request.spp,
            env_mode,
            temp_k,
            spot_mult,
            exposure,
            light_yaw,
            light_pitch,
            white_balance,
            use_d65,
            studio_model,
            backdrop,
            estimator,
            ideal_surface,
        };

        Ok(TurnSetup {
            state,
            frame_buffers,
            byte_budget_pixels,
        })
    }

    /// The estimator this turn's frame asks for: the request's own, else the renderer's, else the
    /// process default ([`Self::frame_estimator_for`]). A Tray Reflection turns exit collection
    /// off on the GPU as on the CPU (a collected leaf cannot follow a floor bounce), so such a
    /// frame asks for the branching estimator. Part of [`Self::prepare_turn`].
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LegacyWavefrontCollect`] when the frame would collect (the request's
    /// own estimator, else the renderer's, else the process default, which the apps set to
    /// exit collection), where collection applies to it, on a renderer running the legacy
    /// bounce wavefront, which never collects: the frame is traced elsewhere (the CPU collects)
    /// rather than with the other estimator.
    pub(in super::super) fn turn_estimator(
        &self,
        request: &TurnRequest<'_>,
        env_mode: u32,
        studio_model: u32,
        ideal_surface: bool,
    ) -> Result<crate::optics::raytracer::Estimator, GpuFrameError> {
        let tray_mirror = request.scene.environment.tray_mirror().is_some();
        // What the frame would run on an engine that collects: the precedence of
        // `resolve_estimator` without the legacy wavefront's own answer.
        let collect_asked = resolve_estimator(
            request.estimator,
            self.estimator,
            crate::optics::raytracer::default_estimator(),
            GpuPipelineKind::Megakernel,
        ) == crate::optics::raytracer::Estimator::ExitCollection;
        if collect_asked
            && matches!(self.pipeline_kind, GpuPipelineKind::Wavefront)
            && collect_applies(
                env_mode,
                studio_model,
                ideal_surface,
                request.tools.len(),
                tray_mirror,
            )
        {
            return Err(GpuFrameError::LegacyWavefrontCollect);
        }
        Ok(if tray_mirror {
            crate::optics::raytracer::Estimator::Branching
        } else {
            self.frame_estimator_for(request.estimator)
        })
    }

    /// The pipeline class of this turn, with its resources ready: the class as this renderer can
    /// run it (the optics-table bit dropped when it cannot, the tray bits set when the scene
    /// carries a Stone Shadow or a Tray Reflection), the tray and table buffers prepared and the
    /// transport pipeline built. Part of [`Self::prepare_turn`].
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::TrayVariant`] when this renderer cannot bind the scene's Stone Shadow or
    /// Tray Reflection; [`GpuFrameError::DeviceLost`] when the device reported an error.
    fn prepare_turn_pipeline(&mut self, request: &TurnRequest<'_>) -> Result<u32, GpuFrameError> {
        let scene = request.scene;
        let mut pipeline_class = self.effective_class(
            request.pipeline_class & !(material_class::TRAY_SHADOW | material_class::TRAY_MIRROR),
        );
        let shadow = scene.environment.tray_shadow();
        let mirror = scene.environment.tray_mirror();
        if shadow.is_some() {
            pipeline_class |= material_class::TRAY_SHADOW;
        }
        if mirror.is_some() {
            pipeline_class |= material_class::TRAY_MIRROR;
        }
        if material_class::uses_tray_variant(pipeline_class)
            && !self.supports_tray_shadow_class(pipeline_class, false)
        {
            return Err(GpuFrameError::TrayVariant);
        }
        self.prepare_tray_shadow(shadow, mirror)?;
        self.prepare_tables(pipeline_class, scene.material)?;

        self.check_uncaptured_error()?;
        self.ensure_transport_pipeline(pipeline_class);
        self.check_uncaptured_error()?;
        Ok(pipeline_class)
    }
}
