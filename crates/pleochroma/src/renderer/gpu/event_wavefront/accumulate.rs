//! Accumulation loop and dynamic chunk sizing for [`EventWavefrontRenderer`].
//!
//! Maintains the sum contract of `GpuFrameRenderer::accumulate`: the pass adds its accumulated
//! XYZ values to the caller's `accum` slice (`accum[px] +=`) once every chunk has finished. A
//! failed call leaves `accum` as it was.

use glam::Vec3;

use crate::{
    diag::{self, Engine, PrepareStep},
    geometry::{
        GpuFacetPlane,
        tool::{ToolPrimitive, pack_planes_and_tools},
    },
    optics::raytracer::FrameSolveReport,
    renderer::{
        buffers::GpuSurfaceScene,
        frame_scene::FrameScene,
        gpu::{
            GpuContext,
            event_wavefront::{
                EwError,
                chunk::{ChunkBinds, ChunkRayBuffers, ChunkWork, SceneBuffers, execute_chunk},
                clock,
                kernels::{self, EwKernel, kernels_for_surface},
                pipelines::EwPipelines,
            },
            frame::{classify_material, material_class, tables_supported_by},
        },
        gpu_backend::{GpuSceneDecline, admission},
        scene_admission::FrameLayout,
    },
};

mod cancel;
mod chunk_outcome;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod extend_exit_tests;
mod live;
mod losses;
mod pass_guard;
mod prepare;
mod sizing;
mod test_dispatch;

#[inline]
fn count_u32(count: usize) -> u32 {
    u32::try_from(count).expect("a chunk's pixel and tuple counts fit u32")
}

pub(super) use cancel::Cancellation;
pub use live::LivePassRequest;
use losses::split_off_losses;
use prepare::{PassSurface, chunk_transport_params};
#[cfg(test)]
pub(crate) use sizing::check_samples_per_pixel;
#[cfg(test)]
pub(crate) use sizing::check_tool_limit;
pub use sizing::{
    BYTES_PER_RAY, CHUNK_BUDGET_BYTES, CHUNK_TIMING_EMA_ALPHA, FIRST_DISPATCH_MAX_TUPLES,
    MAX_WORKGROUPS_PER_DIMENSION, MIN_CHUNK_BYTES, MIN_CHUNK_TUPLES, TARGET_CHUNK_MS,
    WORKGROUP_SIZE, chunk_pixels_for, max_rays_per_chunk, next_chunk_pixels,
};
use sizing::{PassChunks, commit_live_pass, tool_count_u32};

/// What one pass has prepared before its chunk loop: the packed planes binding as the shader
/// sees it (the planes, then the tool records), the kernels it needs, its tool count and its
/// material class.
///
/// Shared by the ordinary pass and the live-tile pass; both take it by value.
#[derive(Clone, Copy)]
struct PreparedPass<'a> {
    /// The planes binding, then the packed tool records.
    packed: &'a [GpuFacetPlane],
    surface: &'a PassSurface,
    /// The kernels the pass compiles and runs.
    kernels: &'a [EwKernel],
    /// The number of tool records at the end of `packed`.
    tool_count: u32,
    /// The supported material class value of the pass.
    material_class: u32,
    /// The validated bounce limit used for the entire pass.
    bounce_budget: u32,
    cancel: Cancellation<'a>,
}

/// What the timing estimate of a renderer is valid for: another design, resolution, material
/// class, scattering switch, bounce count or kernel set changes the cost of a ray tuple.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SceneKey {
    width: u32,
    height: u32,
    planes_hash: u64,
    material_class: u32,
    scatters: bool,
    max_bounces: u32,
    /// One bit per [`EwKernel`] variant of the kernel list.
    kernel_mask: u32,
}

/// The realized shader configuration and synchronized work of a completed event-wavefront pass.
#[derive(Debug, Default)]
pub struct EventExecution {
    /// Number of completed pixel/sample tuples.
    pub tuples: u64,
    /// Estimator encoded in transport parameters, absent for an empty pass.
    pub estimator: Option<crate::optics::raytracer::Estimator>,
    /// Effective material specialization, after device limits are applied.
    pub pipeline_class: u32,
    /// The kernels the pass ran, one bit per [`EwKernel`] discriminant (see
    /// [`kernels::kernel_mask`]).
    pub kernel_mask: u32,
}

/// Native and WebGPU event wavefront gemstone renderer.
pub struct EventWavefrontRenderer {
    pipelines: EwPipelines,
    scene_buffers: Option<SceneBuffers>,
    chunk_buffers: Option<ChunkRayBuffers>,
    /// The bind groups of the kernels and the reduction, kept while the buffers they bind stay
    /// the same.
    binds: Option<ChunkBinds>,
    ns_per_tuple_ema: Option<f64>,
    last_scene_key: Option<SceneKey>,
    chunk_budget_bytes: usize,
    /// The surface finish every later frame is traced with; ideal until
    /// [`Self::set_surface_scene`].
    surface: GpuSurfaceScene,
    /// Opt-in raw-output validation for CPU-reference and equivalence diagnostics.
    validate_raw_samples: bool,
    /// The pipelines and buffers of adaptive (live-tile) passes -- see `live`. Empty until the
    /// first such pass, so ordinary renders allocate and compile nothing for it.
    live: live::LiveEwState,
    /// Whether the most recent frame ran the optics lookup table kernels.
    tables_in_use: bool,
    /// Whether a chunk of this renderer has been dispatched and read back: the first dispatch and
    /// the first readback of a session are breadcrumb steps and tracer events.
    traced_once: bool,
    /// The estimator of every later frame; `None` follows the process default
    /// (`optics::raytracer::default_estimator`). See [`Self::set_estimator`].
    estimator: Option<crate::optics::raytracer::Estimator>,
    /// Test fault seam: `(chunk index within the pass, wall time in ns)`. That chunk of the next
    /// pass fails with [`EwError::ChunkTimeout`] after the reported time instead of running; the
    /// seam clears when it fires.
    #[cfg(test)]
    pub(super) test_timeout_at_chunk: Option<(usize, f64)>,
    /// What the passes published since the last [`Self::take_solve_report`] lost to crystal
    /// boundary solves.
    lost: FrameSolveReport,
    /// Test record: the pixel count of every chunk the passes sized, in order.
    #[cfg(test)]
    pub(super) test_chunk_pixels: Vec<usize>,
    /// Test record: how many times the scene key (kernel set and plane hash) was built.
    #[cfg(test)]
    scene_key_builds: u32,
    /// Test fault seam: a failure text the device records right after the next kernel build.
    #[cfg(test)]
    pub(super) test_build_failure: Option<String>,
    #[cfg(test)]
    pub(super) test_cancel_at_round: Option<u32>,
    /// Test seam of this renderer's maps: the waits they applied and a fault of the next one.
    #[cfg(test)]
    pub(super) test_map_probe: std::sync::Arc<clock::MapProbe>,
    /// The device. Declared last on purpose: the pipelines and buffers above drop first, so
    /// the context's last clone tears the device down.
    pub(super) ctx: GpuContext,
}

impl EventWavefrontRenderer {
    /// Constructs a new [`EventWavefrontRenderer`] with the given [`GpuContext`].
    #[must_use]
    pub fn new(ctx: GpuContext) -> Self {
        // The adapter is kept for the pipeline cache shards, which are stored per adapter.
        let indirect_dispatch = ctx
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION);
        let pipelines = EwPipelines::new(&ctx, indirect_dispatch);
        Self {
            ctx,
            pipelines,
            scene_buffers: None,
            chunk_buffers: None,
            binds: None,
            ns_per_tuple_ema: None,
            last_scene_key: None,
            chunk_budget_bytes: CHUNK_BUDGET_BYTES,
            surface: GpuSurfaceScene::default(),
            validate_raw_samples: false,
            live: live::LiveEwState::default(),
            tables_in_use: false,
            traced_once: false,
            estimator: None,
            lost: FrameSolveReport::default(),
            #[cfg(test)]
            test_timeout_at_chunk: None,
            #[cfg(test)]
            test_chunk_pixels: Vec::new(),
            #[cfg(test)]
            scene_key_builds: 0,
            #[cfg(test)]
            test_build_failure: None,
            #[cfg(test)]
            test_cancel_at_round: None,
            #[cfg(test)]
            test_map_probe: std::sync::Arc::default(),
        }
    }

    /// `class` as this device can run it: without `material_class::OPTICS_TABLES` when the device
    /// grants too few storage buffers for the table buffer beside the kernels' own, and records
    /// whether the frame about to run uses the tables ([`Self::optics_tables_in_use`]).
    pub(super) fn supported_class(&mut self, class: u32) -> u32 {
        let class = if material_class::uses_optics_tables(class)
            && !tables_supported_by(&self.ctx.device)
        {
            tracing::warn!(
                "too few storage buffers per shader stage for the optics lookup tables; \
                 rendering without them"
            );
            class & !material_class::OPTICS_TABLES
        } else {
            class
        };
        self.tables_in_use = material_class::uses_optics_tables(class);
        class
    }

    /// The most ray tuples one dispatch can address and its storage bindings can hold.
    fn chunk_ray_limit(&self) -> usize {
        let limits = self.ctx.device.limits();
        sizing::max_rays_in_limits(
            limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size),
            limits.max_compute_workgroups_per_dimension,
        )
    }

    /// The most samples per pixel one pass can ask for on this device (tests only): the bound
    /// both entry points check against.
    #[cfg(test)]
    pub(super) fn max_samples_per_pixel(&self) -> usize {
        self.chunk_ray_limit()
    }

    /// How many times the scene key was built since the renderer was made: once per pass (tests
    /// only).
    #[cfg(test)]
    pub(super) const fn scene_key_builds(&self) -> u32 {
        self.scene_key_builds
    }

    /// Whether the adapter dispatches the bounce kernels over their flag records (tests only).
    #[cfg(test)]
    pub(super) const fn has_indirect_dispatch(&self) -> bool {
        self.pipelines.indirect_dispatch()
    }

    /// How many times the bind groups were built in the current cache slot (tests only; `0`
    /// while none exists).
    #[cfg(test)]
    pub(super) fn bind_builds(&self) -> u32 {
        self.binds.as_ref().map_or(0, ChunkBinds::builds)
    }

    /// Whether the most recent frame ran the optics lookup table kernels: its class carried
    /// `material_class::OPTICS_TABLES` and the device could bind the table buffer.
    #[must_use]
    pub const fn optics_tables_in_use(&self) -> bool {
        self.tables_in_use
    }

    /// Constructs a renderer that rejects nonfinite finalized XYZ samples before
    /// production reduction can discard them. Checks every component of every ray
    /// in every chunk of the ordinary passes (`accumulate*`) and of the adaptive passes
    /// (`accumulate_live_with_tools`), reporting its frame pixel and sample index on failure.
    ///
    /// This diagnostic mode reads back an additional 12 bytes per ray and waits for
    /// that readback before reduction. It does not inspect intermediate shader state
    /// or values already clamped by transport finalization. Normal rendering should
    /// use [`Self::new`].
    #[must_use]
    pub fn new_diagnostic(ctx: GpuContext) -> Self {
        let mut renderer = Self::new(ctx);
        renderer.validate_raw_samples = true;
        renderer
    }

    /// Makes every later frame dispatch over each ray slot instead of by the flag record, as an
    /// adapter without indirect dispatch does (tests only).
    #[cfg(test)]
    pub(super) const fn force_direct_dispatch(&mut self) {
        self.pipelines.force_direct_dispatch();
    }

    /// Sets the surface finish of every later frame (see
    /// `GpuFrameRenderer::set_surface_scene`). A non-ideal scene with a Ground facet or an
    /// abraded edge also schedules the ground arm kernel for scenes without a frosted finish.
    pub fn set_surface_scene(
        &mut self,
        scene: &crate::optics::raytracer::surface::SurfaceScene<'_>,
    ) {
        self.surface = GpuSurfaceScene::from_scene(scene);
    }

    /// Chooses the estimator of every later frame (see `GpuFrameRenderer::set_estimator`);
    /// `None` (the default) follows the process default.
    pub const fn set_estimator(&mut self, estimator: Option<crate::optics::raytracer::Estimator>) {
        self.estimator = estimator;
    }

    /// The estimator the next frame asks for: this renderer's own choice, else the process
    /// default.
    fn frame_estimator(&self) -> crate::optics::raytracer::Estimator {
        self.estimator
            .unwrap_or_else(crate::optics::raytracer::default_estimator)
    }

    /// Overrides the per-dispatch output-buffer budget (default [`CHUNK_BUDGET_BYTES`]).
    pub const fn set_chunk_budget_bytes(&mut self, bytes: usize) {
        self.chunk_budget_bytes = bytes;
    }

    /// Returns the current chunk budget in bytes.
    #[must_use]
    pub const fn chunk_budget_bytes(&self) -> usize {
        self.chunk_budget_bytes
    }

    /// Running exponential moving average of nanoseconds per ray tuple.
    #[must_use]
    pub const fn ns_per_tuple_ema(&self) -> Option<f64> {
        self.ns_per_tuple_ema
    }

    /// Returns an iterator over all compiled pipeline variants `(kernel, material_class)`.
    pub fn compiled_pipelines(&self) -> impl Iterator<Item = (EwKernel, u32)> + '_ {
        self.pipelines.compiled()
    }

    /// Compiles or retrieves the validated compute pipeline for this kernel and class.
    ///
    /// # Errors
    ///
    /// Reports an unsupported tray variant or a rejected pipeline.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn ensure_pipeline(
        &mut self,
        kernel: EwKernel,
        class: u32,
    ) -> Result<&wgpu::ComputePipeline, EwError> {
        pollster::block_on(self.ensure_pipeline_async(kernel, class))
    }

    /// Compiles or retrieves the validated compute pipeline for this kernel and class.
    ///
    /// # Errors
    ///
    /// Reports an unsupported tray variant or a rejected pipeline.
    pub async fn ensure_pipeline_async(
        &mut self,
        kernel: EwKernel,
        class: u32,
    ) -> Result<&wgpu::ComputePipeline, EwError> {
        if material_class::uses_tray_variant(class) {
            return Err(EwError::TrayVariant);
        }
        let class = self.supported_class(class);
        self.pipelines.ensure(&self.ctx, kernel, class).await?;
        self.pipelines.get(kernel, class)
    }

    /// Accumulates `spp` samples of `scene` into `accum` using the material's classified pipeline.
    ///
    /// Sums into `accum[pixel_index] += Vec3::new(X, Y, Z)` per the sum contract: the pass is
    /// added once, when every chunk has finished, so a failed call leaves `accum` as it was.
    ///
    /// # Errors
    ///
    /// See [`Self::accumulate_via_class`].
    pub async fn accumulate(
        &mut self,
        scene: &FrameScene<'_>,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), EwError> {
        self.accumulate_with_tools(scene, &[], sample_offset, spp, accum)
            .await
    }

    /// [`Self::accumulate`] for a concave stone: the stone is `scene.planes` minus `tools`.
    ///
    /// The tool records ride in the `planes` storage binding after the planes (see
    /// `geometry::tool::pack_planes_and_tools`; the count goes to the shader in
    /// `GpuTransportParams::num_tools`), so no kernel binds anything it did not before and the
    /// storage-buffer budget is unchanged. `scene.facet_finishes` is indexed by facet id, tool
    /// `k` being `scene.planes.len() + k`. Empty `tools` is exactly [`Self::accumulate`]: the
    /// planar upload is byte-identical.
    ///
    /// # Errors
    ///
    /// [`EwError::TooManyTools`] beyond `GPU_MAX_TOOL_PRIMITIVES` tools (route first with the
    /// same limit); otherwise see [`Self::accumulate_via_class`].
    pub async fn accumulate_with_tools(
        &mut self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), EwError> {
        let class = classify_material(scene.material);
        self.accumulate_via_class_with_tools(scene, tools, class, sample_offset, spp, accum)
            .await
    }

    /// Accumulates a frame and returns the tuple count of its synchronized, merged output.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::accumulate_with_tools`].
    pub async fn accumulate_observed(
        &mut self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<EventExecution, EwError> {
        let class = classify_material(scene.material);
        self.accumulate_impl::<true>(
            scene,
            tools,
            class,
            (sample_offset, spp, Cancellation::default()),
            accum,
        )
        .await
    }

    /// Accumulates `spp` samples of `scene` into `accum` forcing a specific `material_class`.
    ///
    /// # Errors
    ///
    /// [`EwError::InvalidBufferSize`] if `accum` does not hold one entry per pixel or `spp` is
    /// more than one chunk can hold ([`max_rays_per_chunk`] rays),
    /// [`EwError::NonFiniteSample`] in diagnostic mode if a finalized sample is nonfinite,
    /// [`EwError::UnsupportedMaterial`] if the material has no GPU support,
    /// [`EwError::KernelCompile`] if the driver cannot build one of the kernels, or any GPU,
    /// readback or device-loss error raised while running a chunk.
    pub async fn accumulate_via_class(
        &mut self,
        scene: &FrameScene<'_>,
        material_class: u32,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), EwError> {
        self.accumulate_via_class_with_tools(scene, &[], material_class, sample_offset, spp, accum)
            .await
    }

    /// [`Self::accumulate_via_class`] for a concave stone; see [`Self::accumulate_with_tools`].
    ///
    /// # Errors
    ///
    /// As [`Self::accumulate_via_class`], and [`EwError::TooManyTools`] beyond
    /// `GPU_MAX_TOOL_PRIMITIVES` tools.
    pub async fn accumulate_via_class_with_tools(
        &mut self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        material_class: u32,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), EwError> {
        self.accumulate_impl::<false>(
            scene,
            tools,
            material_class,
            (sample_offset, spp, Cancellation::default()),
            accum,
        )
        .await
        .map(|_| ())
    }

    async fn accumulate_impl<const OBSERVE: bool>(
        &mut self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        material_class: u32,
        (sample_offset, spp, cancel): (u32, u32, Cancellation<'_>),
        accum: &mut [Vec3],
    ) -> Result<EventExecution, EwError> {
        cancel.check()?;
        let num_pixels = FrameLayout::new(scene.width, scene.height)
            .map_err(GpuSceneDecline::Invalid)?
            .pixels();
        if accum.len() != num_pixels {
            return Err(EwError::InvalidBufferSize {
                expected: num_pixels,
                actual: accum.len(),
            });
        }
        if spp == 0 || num_pixels == 0 {
            return Ok(EventExecution::default());
        }

        if scene.environment.tray_shadow().is_some()
            || scene.environment.tray_mirror().is_some()
            || material_class::uses_tray_variant(material_class)
        {
            return Err(EwError::TrayVariant);
        }
        let bounce_budget = self.admit_scene(scene, tools, sample_offset, spp)?;
        admission::check_material_class(scene.material, material_class)?;
        let material_class = self.supported_class(material_class);

        // The planes binding as the shader sees it: the planes, then the packed tool records
        // (borrowed unchanged for a convex stone). Hashing it keys the EMA on the tools too.
        let packed = pack_planes_and_tools(scene.planes, tools);
        let surface = self.prepare_surface(scene, tools.len(), packed.len())?;
        let kernels = kernels_for_surface(material_class, scene, surface.needs_ground_arm);
        let pass = PreparedPass {
            packed: &packed,
            surface: &surface,
            kernels: &kernels,
            tool_count: tool_count_u32(tools),
            material_class,
            bounce_budget,
            cancel,
        };
        self.reset_timing_for(scene, pass);

        // A failed context must be replaced, never revived by clearing its error.
        self.check_uncaptured_error()?;

        let guard = pass_guard::PassGuard::new(self, false);
        let result = guard
            .renderer
            .accumulate_prepared::<OBSERVE>(scene, pass, (sample_offset, spp), accum)
            .await;
        guard.finish(&result);
        result
    }

    fn admit_scene(
        &self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        sample_offset: u32,
        spp: u32,
    ) -> Result<u32, EwError> {
        admission::check_sample_range(sample_offset, spp)?;
        sizing::check_samples_with_ray_limit(spp, self.chunk_ray_limit())?;
        let admitted = admission::admit(scene, tools, self.surface.as_scene(), None)?;
        admission::check_geometry_binding(scene, tools, &self.ctx.device.limits())?;
        Ok(admitted.bounce_budget)
    }

    /// Turns an uncaptured wgpu error seen since the last check into an error, so a bad bind
    /// group or oversize buffer can never yield a silent black or stale frame (mirrors
    /// `GpuFrameRenderer::check_device_error`): a validation or out-of-memory error is reported
    /// once as [`EwError::Declined`] and forgotten; any other failure is
    /// [`EwError::DeviceLost`] and stays.
    pub(super) fn check_uncaptured_error(&self) -> Result<(), EwError> {
        self.device_error(None).map_or(Ok(()), Err)
    }

    /// The error the device's recorded failure stands for, `None` when none was recorded. A
    /// declined failure (validation or out of memory) becomes [`EwError::Declined`] and is
    /// cleared; a loss becomes [`EwError::DeviceLost`], with `symptom` (the failure that
    /// followed it) appended when given.
    pub(super) fn device_error(&self, symptom: Option<&str>) -> Option<EwError> {
        use crate::renderer::gpu::context::GpuFailure;

        self.ctx.root_cause(symptom).map(|failure| match failure {
            GpuFailure::Declined(detail) => EwError::Declined(detail),
            GpuFailure::Lost(detail) => EwError::DeviceLost(detail),
        })
    }

    /// Runs one chunk against the scene and chunk buffers of this renderer and reads back its
    /// reduced pixels. A recorded device failure replaces the error the chunk returned.
    async fn run_chunk(
        &mut self,
        scene: &FrameScene<'_>,
        work: ChunkWork<'_>,
    ) -> Result<Vec<f32>, EwError> {
        let scene_buffers = self
            .scene_buffers
            .as_ref()
            .expect("scene buffers initialized");
        let chunk_buffers = self
            .chunk_buffers
            .as_ref()
            .expect("chunk buffers initialized");

        execute_chunk(
            &self.ctx,
            (&self.pipelines, &mut self.binds),
            (scene_buffers, chunk_buffers),
            scene,
            work,
        )
        .await
        .map_err(|error| self.device_error(Some(&error.to_string())).unwrap_or(error))
    }

    async fn prepare_accumulated_pass(
        &mut self,
        scene: &FrameScene<'_>,
        pass: PreparedPass<'_>,
        spp: u32,
        num_pixels: usize,
    ) -> Result<usize, EwError> {
        #[cfg(test)]
        self.test_chunk_pixels.clear();
        diag::set_prepare(Engine::PathTraced, PrepareStep::Uploading, 0, 1);
        self.upload_scene(scene, pass, spp)?;
        self.compile_kernels(pass.kernels, pass.material_class)
            .await?;
        self.pipelines.ensure_reduce(&self.ctx).await?;
        diag::set_prepare(Engine::PathTraced, PrepareStep::FirstTrace, 0, 1);
        Ok(sizing::chunk_pixels_with_ray_limit(
            self.chunk_budget_bytes,
            spp,
            num_pixels,
            self.chunk_ray_limit(),
        ))
    }

    /// The packed planes binding and its tool count ride beside the scene in `pass` so the planar
    /// callers keep the scene struct they have; the samples are `(sample_offset, spp)`.
    async fn accumulate_prepared<const OBSERVE: bool>(
        &mut self,
        scene: &FrameScene<'_>,
        pass: PreparedPass<'_>,
        (sample_offset, spp): (u32, u32),
        accum: &mut [Vec3],
    ) -> Result<EventExecution, EwError> {
        let num_pixels = accum.len();
        let estimator = self.frame_estimator();
        let ideal_surface = pass.surface.ideal;
        let byte_budget_pixels = self
            .prepare_accumulated_pass(scene, pass, spp, num_pixels)
            .await?;
        // The preparation ends with the first chunk's readback of this call.
        let mut preparing = true;

        // `PassChunks::commit` adds the chunks to `accum` once every one has finished, so an error
        // in a later chunk never leaves the first pixels one pass ahead of the rest.
        // The loop is written out here, not given to a generic runner as an async closure: the
        // browser build must prove this future `Send`, which an `AsyncFnMut` future defeats.
        let mut effective_estimator = None;
        let mut chunks = PassChunks::default();
        let mut lost = FrameSolveReport::default();
        while chunks.next_pixel() < num_pixels {
            let pixel_offset = chunks.next_pixel();
            pass.cancel.check()?;
            self.check_uncaptured_error()?;
            let pixels_remaining = num_pixels - pixel_offset;
            let pixels_this_chunk = next_chunk_pixels(
                self.ns_per_tuple_ema,
                byte_budget_pixels,
                spp,
                pixels_remaining,
            )
            .min(pixels_remaining);
            let chunk_rays = pixels_this_chunk * spp as usize;

            self.ensure_chunk_buffers(pixels_this_chunk, chunk_rays);

            let chunk_params = chunk_transport_params(
                scene,
                pass.tool_count,
                pass.bounce_budget,
                sample_offset,
                pixels_this_chunk,
                pixel_offset,
            )
            .with_estimator(estimator, ideal_surface);
            if OBSERVE {
                effective_estimator = Some(chunk_params.estimator());
            }

            let deadline = self.read_deadline(chunk_rays);
            let start = clock::Instant::now();
            let first_of_session = !self.traced_once;

            #[cfg(test)]
            let injected = self.test_inject_timeout(pixels_this_chunk);
            #[cfg(not(test))]
            let injected: Option<f64> = None;
            let validate_raw_samples = self.validate_raw_samples;
            let outcome = if injected.is_some() {
                Err(EwError::ChunkTimeout)
            } else {
                self.run_chunk(
                    scene,
                    ChunkWork {
                        material_class: pass.material_class,
                        kernels: pass.kernels,
                        pixel_offset,
                        pixels_this_chunk,
                        spp,
                        params: &chunk_params,
                        validate_raw_samples,
                        first_of_session,
                        cancel: pass.cancel,
                        deadline: &deadline,
                    },
                )
                .await
            };
            let result = self.note_outcome(outcome, (start, injected), chunk_rays)?;

            // A validation error never fails the dispatch call itself: the pass is skipped
            // and the readback returns zeros or the previous chunk. Never accept that.
            self.check_uncaptured_error()?;
            pass.cancel.check()?;
            self.traced_once = true;
            if preparing {
                diag::clear_prepare(Engine::PathTraced);
                preparing = false;
            }

            // The first chunk of a session does not seed the estimate.
            self.ns_per_tuple_ema = clock::ema_after_chunk(
                self.ns_per_tuple_ema,
                first_of_session,
                start.elapsed().as_nanos() as f64,
                chunk_rays,
            );

            let sums = split_off_losses(result, pixels_this_chunk, pixel_offset, &mut lost)?;
            chunks.push(num_pixels, (pixels_this_chunk, sums))?;
        }
        let synchronized_pixels = chunks.commit(accum);
        self.lost.merge(lost);
        Ok(if OBSERVE {
            EventExecution {
                tuples: synchronized_pixels as u64 * u64::from(spp),
                estimator: effective_estimator,
                pipeline_class: pass.material_class,
                kernel_mask: kernels::kernel_mask(pass.kernels),
            }
        } else {
            EventExecution::default()
        })
    }
}
