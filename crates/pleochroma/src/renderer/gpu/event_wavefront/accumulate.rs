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
        tool::{GPU_MAX_TOOL_PRIMITIVES, ToolPrimitive, pack_planes_and_tools},
    },
    optics::raytracer::{environment::environment_white_balance, head_shadow_cosines},
    render_setup::hash_planes,
    renderer::{
        buffers::{
            EwHit, EwParams, GpuCameraParams, GpuGemMaterial, GpuSurfaceScene, GpuTransportParams,
        },
        frame_scene::FrameScene,
        gpu::{
            GpuContext, compute,
            event_wavefront::{
                EwError,
                chunk::{
                    ChunkBinds, ChunkRayBuffers, SceneBuffers, bind_kernel, execute_chunk,
                    scene_binding_bytes,
                },
                clock,
                kernels::{EwKernel, needed_kernels_with_surface},
                pipelines::EwPipelines,
            },
            frame::{
                SceneBufferInputs, classify_material, environment_params, material_class,
                tables_supported_by,
            },
        },
    },
};

mod live;

#[inline]
fn count_u32(count: usize) -> u32 {
    u32::try_from(count).expect("a chunk's pixel and tuple counts fit u32")
}

/// Target wall-clock duration for one dispatch-to-drain cycle, in milliseconds.
#[cfg(target_arch = "wasm32")]
pub const TARGET_CHUNK_MS: f64 = 30.0;
#[cfg(not(target_arch = "wasm32"))]
pub const TARGET_CHUNK_MS: f64 = 150.0;

/// Default output-buffer budget for a single dispatch, in bytes.
pub const CHUNK_BUDGET_BYTES: usize = 64 * 1024 * 1024;

/// Output bytes of the smallest chunk the timing may ask for (64 KiB), as in the frame engine.
pub const MIN_CHUNK_BYTES: usize = 64 * 1024;

/// Ray tuples of the smallest chunk the timing may ask for: [`MIN_CHUNK_BYTES`] of output at
/// one XYZ triplet (twelve bytes) a tuple.
///
/// A chunk pays a fixed cost whatever its size: its dispatches, the submission and one
/// readback, which a browser resolves a frame or more later. Where that cost alone reaches
/// [`TARGET_CHUNK_MS`], the estimate of a small chunk is nearly all overhead and asks for a
/// smaller chunk still. Without this floor the chunks end at one pixel and a frame does not
/// finish.
pub const MIN_CHUNK_TUPLES: usize = MIN_CHUNK_BYTES / (3 * size_of::<f32>());

/// Tuples the very first dispatch uses before an EMA measurement exists.
pub const FIRST_DISPATCH_MAX_TUPLES: usize = 1_000_000;

/// Smoothing factor for exponential moving average of chunk duration.
pub const CHUNK_TIMING_EMA_ALPHA: f64 = 0.3;

/// Memory footprint per ray across the core, chan, hit and `out_xyz` buffers.
pub const BYTES_PER_RAY: usize = 128 + 288 + size_of::<EwHit>() + 12;

/// Maximum workgroups per compute dimension supported on WebGPU baseline.
pub const MAX_WORKGROUPS_PER_DIMENSION: usize = 65535;

/// Workgroup thread size.
pub const WORKGROUP_SIZE: usize = 64;

/// The most rays one chunk can hold on a device with storage bindings limited to
/// `max_storage_binding` bytes.
///
/// The `ray_chan` binding (288 bytes per ray) must fit one binding and one dispatch addresses
/// `MAX_WORKGROUPS_PER_DIMENSION` workgroups of `WORKGROUP_SIZE`.
#[must_use]
pub fn max_rays_per_chunk(max_storage_binding: u64) -> usize {
    let max_rays_binding = (max_storage_binding / 288) as usize;
    max_rays_binding.min(MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE)
}

/// Refuses a sample count that one pixel's rays cannot fit in a chunk: the chunk is at least one
/// pixel, so `spp` rays must fit [`max_rays_per_chunk`].
///
/// # Errors
///
/// [`EwError::InvalidBufferSize`] with the ray limit as `expected` and `spp` as `actual`.
pub(super) fn check_samples_per_pixel(spp: u32, max_storage_binding: u64) -> Result<(), EwError> {
    let limit = max_rays_per_chunk(max_storage_binding);
    if spp as usize > limit {
        return Err(EwError::InvalidBufferSize {
            expected: limit,
            actual: spp as usize,
        });
    }
    Ok(())
}

/// Computes the pixel count for a single chunk within a given byte budget and device limits.
#[must_use]
pub fn chunk_pixels_for(
    budget_bytes: usize,
    spp: u32,
    num_pixels: usize,
    max_storage_binding: u64,
) -> usize {
    let spp_usize = (spp as usize).max(1);
    let max_rays_budget = budget_bytes / BYTES_PER_RAY;
    let tuples_cap = max_rays_per_chunk(max_storage_binding).min(max_rays_budget);
    (tuples_cap / spp_usize).max(1).min(num_pixels)
}

/// One finished chunk of a pass: its first pixel and its per-pixel XYZ triplets (three floats
/// per pixel), as the readback returned them.
type PassChunk = (usize, Vec<f32>);

/// Adds a completed pass to the caller's accumulator: every chunk's triplets, pixel by pixel,
/// from the chunk's first pixel on.
///
/// The chunks are kept as they were read back and added only here, so a pass needs no
/// full-frame buffer of its own and an error in a later chunk leaves `accum` untouched.
fn commit_pass(accum: &mut [Vec3], chunks: &[PassChunk]) {
    for (pixel_offset, chunk) in chunks {
        for (sum, triplet) in accum[*pixel_offset..]
            .iter_mut()
            .zip(chunk.as_chunks::<3>().0)
        {
            *sum += Vec3::new(triplet[0], triplet[1], triplet[2]);
        }
    }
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

/// Sizing for the next chunk from EMA timing and budget constraints.
///
/// With a measurement the chunk aims at [`TARGET_CHUNK_MS`], between [`MIN_CHUNK_TUPLES`]
/// worth of pixels (the floor) and `byte_budget_pixels` (the ceiling), and never more than
/// `num_pixels`. The byte budget wins where it is smaller than the floor.
#[must_use]
pub fn next_chunk_pixels(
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
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "target_tuples >= 1.0; truncated to non-negative usize"
    )]
    let target_pixels = ((target_tuples / spp_usize as f64).floor() as usize).max(1);
    let min_pixels = (MIN_CHUNK_TUPLES / spp_usize)
        .max(1)
        .min(byte_budget_pixels)
        .min(num_pixels);
    target_pixels
        .clamp(min_pixels, byte_budget_pixels)
        .min(num_pixels)
}

/// Transport parameters of the chunk of `pixels_this_chunk` pixels starting at `pixel_offset`,
/// for a stone with `tool_count` concave-tool records packed after its planes (`0`: planar).
fn chunk_transport_params(
    scene: &FrameScene<'_>,
    tool_count: u32,
    sample_offset: u32,
    pixels_this_chunk: usize,
    pixel_offset: usize,
) -> GpuTransportParams {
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
    let white_balance = environment_white_balance(scene.environment);
    GpuTransportParams::new(
        count_u32(pixels_this_chunk),
        scene.max_bounces,
        sample_offset,
        env_mode,
        0.0,
        temp_k,
        spot_mult,
        exposure,
        light_yaw,
        light_pitch,
        white_balance.to_array(),
    )
    .with_pixel_offset(count_u32(pixel_offset))
    .with_debug_buffers_disabled()
    .with_studio_use_d65(use_d65)
    .with_studio_model(studio_model)
    .with_tent_of(scene.environment)
    .with_hdr_of(scene.environment)
    .with_backdrop(backdrop)
    .with_surface_glare(scene.environment.surface_glare())
    .with_head_shadow(head_shadow_cosines(scene.environment.head_shadow_deg()))
    .with_tool_count(tool_count)
}

/// The tool count of a stone as the shader's `num_tools`.
fn tool_count_u32(tools: &[ToolPrimitive]) -> u32 {
    u32::try_from(tools.len()).expect("a stone's tool count is bounded by GPU_MAX_TOOL_PRIMITIVES")
}

/// Refuses a stone with more tools than the kernels trace (the same limit the megakernel route
/// declines at, `renderer::gpu_backend::scene_routes_to_gpu_with_tools`).
///
/// # Errors
///
/// [`EwError::TooManyTools`] beyond [`GPU_MAX_TOOL_PRIMITIVES`].
pub(super) const fn check_tool_limit(tools: &[ToolPrimitive]) -> Result<(), EwError> {
    if tools.len() > GPU_MAX_TOOL_PRIMITIVES {
        return Err(EwError::TooManyTools {
            tools: tools.len(),
            limit: GPU_MAX_TOOL_PRIMITIVES,
        });
    }
    Ok(())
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
    /// The device. Declared last on purpose: the pipelines and buffers above drop first, so
    /// the context's last clone tears the device down.
    ctx: GpuContext,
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
        let pipelines = EwPipelines::new(&ctx.device, ctx.adapter.get_info(), indirect_dispatch);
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

    /// Whether the most recent frame ran the optics lookup table kernels: its class carried
    /// `material_class::OPTICS_TABLES` and the device could bind the table buffer.
    #[must_use]
    pub const fn optics_tables_in_use(&self) -> bool {
        self.tables_in_use
    }

    /// Constructs a renderer that rejects nonfinite finalized XYZ samples before
    /// production reduction can discard them. Checks every component of every ray
    /// in every chunk of the ordinary passes (`accumulate*`), reporting its global pixel and
    /// sample index on failure. Adaptive passes (`accumulate_live_with_tools`) are not
    /// validated.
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

    /// Accessor to the underlying [`GpuContext`].
    #[must_use]
    pub const fn context(&self) -> &GpuContext {
        &self.ctx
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

    /// Compiles or retrieves the compute pipeline for `(kernel, material_class)`.
    ///
    /// # Panics
    /// Panics when the class requests a stone shadow or a tray reflection, which event wavefront
    /// cannot render.
    pub fn ensure_pipeline(&mut self, kernel: EwKernel, class: u32) -> &wgpu::ComputePipeline {
        assert!(
            !material_class::uses_tray_variant(class),
            "event wavefront cannot compile a stone-shadow or tray-reflection pipeline"
        );
        self.pipelines.ensure(&self.ctx.device, kernel, class)
    }

    /// Builds the pipelines of `kernels` for `material_class` that are not built yet, one at a
    /// time. When the driver cannot build a kernel, wgpu loses the whole device. On native
    /// targets the failure is recorded before `create_compute_pipeline` returns, so the check
    /// right after each kernel names the one that failed; a browser reports it later, as a
    /// lost device.
    ///
    /// # Errors
    ///
    /// [`EwError::KernelCompile`] for the kernel after which the device recorded a failure,
    /// [`EwError::DeviceLost`] for a failure recorded before the first build.
    fn compile_kernels(
        &mut self,
        kernels: &[EwKernel],
        material_class: u32,
    ) -> Result<(), EwError> {
        // A failure already recorded (by the scene upload, say) is no kernel's.
        self.check_uncaptured_error()?;
        let total = count_u32(kernels.len());
        let mut done = count_u32(
            kernels
                .iter()
                .filter(|&&kernel| self.pipelines.contains(kernel, material_class))
                .count(),
        );
        // Nothing to build leaves the preparation step alone.
        if done < total {
            diag::set_prepare(
                Engine::PathTraced,
                PrepareStep::BuildingShaders,
                done,
                total,
            );
        }
        for &kernel in kernels {
            if self.pipelines.contains(kernel, material_class) {
                continue;
            }
            self.pipelines
                .ensure(&self.ctx.device, kernel, material_class);
            if let Some(detail) = self.ctx.failure() {
                tracing::error!(
                    target: diag::TRACER_TARGET,
                    kernel = kernel.entry_point(),
                    class = compute::class_kind_name(material_class & material_class::KIND_MASK),
                    class_value = material_class,
                    detail = %detail,
                    "kernel rejected by the driver"
                );
                return Err(EwError::KernelCompile {
                    kernel,
                    class: material_class,
                    detail,
                });
            }
            done += 1;
            diag::set_prepare(
                Engine::PathTraced,
                PrepareStep::BuildingShaders,
                done,
                total,
            );
        }
        Ok(())
    }

    /// Encodes and submits a test dispatch of 1 workgroup with `chunk_rays = 0`.
    ///
    /// This triggers GPU driver shader compilation and pipeline validation without
    /// reading or writing any ray data.
    ///
    /// Returns `Ok(())` right after `submit`, without waiting for the GPU: a shader or
    /// pipeline failure surfaces only through wgpu error scopes (or the uncaptured-error
    /// flag), so callers must wrap this call in `push_error_scope`/`pop_error_scope` as
    /// the web worker's staged `GpuCompile` does.
    ///
    /// # Errors
    ///
    /// Returns an [`EwError`] when the dummy scene buffers cannot be created.
    ///
    /// # Panics
    ///
    /// Never in practice: the scene and chunk buffers it expects are created just above.
    pub fn test_dispatch_kernel(&mut self, kernel: EwKernel, class: u32) -> Result<(), EwError> {
        if material_class::uses_tray_variant(class) {
            return Err(EwError::TrayVariant);
        }
        let class = self.supported_class(class);
        let dummy_camera: GpuCameraParams = bytemuck::Zeroable::zeroed();
        let dummy_params: GpuTransportParams = bytemuck::Zeroable::zeroed();
        let dummy_material: GpuGemMaterial = bytemuck::Zeroable::zeroed();
        let dummy_planes: [GpuFacetPlane; 1] = [bytemuck::Zeroable::zeroed()];
        let dummy_finishes = [0u32];

        if self.scene_buffers.is_none() {
            self.scene_buffers = Some(SceneBuffers::new(
                &self.ctx.device,
                &dummy_camera,
                &dummy_params,
                &dummy_material,
                &dummy_planes,
                &dummy_finishes,
                crate::optics::raytracer::LightingPreset::LightTent.studio(1.0, 0.0, 0.0),
            )?);
        }

        // A table kernel reaches the table binding: the dummy scene holds a disabled buffer.
        if material_class::uses_optics_tables(class)
            && let Some(ref mut sb) = self.scene_buffers
        {
            sb.optics_tables.ensure_disabled(&self.ctx.device);
        }

        if self.chunk_buffers.is_none() {
            self.chunk_buffers = Some(ChunkRayBuffers::new(&self.ctx.device, 1, 64));
        }

        let chunk_buffers = self
            .chunk_buffers
            .as_mut()
            .expect("chunk buffers initialized");
        let ew_params = EwParams {
            chunk_rays: 0,
            bounce: 0,
            finalize_all: 1,
            has_scatter: 0,
            pad0: 0,
            pad1: 0,
            pad2: 0,
            pad3: 0,
        };
        self.ctx
            .queue
            .write_buffer(&chunk_buffers.ew_params, 0, bytemuck::bytes_of(&ew_params));

        self.pipelines.ensure(&self.ctx.device, kernel, class);
        let pipeline = self.pipelines.get(kernel, class);

        let scene_buffers = self
            .scene_buffers
            .as_ref()
            .expect("scene buffers initialized");
        let sizes = scene_binding_bytes(dummy_planes.len());

        let bg = bind_kernel(
            &self.ctx.device,
            pipeline,
            kernel,
            scene_buffers,
            chunk_buffers,
            sizes,
            class,
        );

        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ew test dispatch"),
            });
        {
            let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("ew test compute pass"),
                timestamp_writes: None,
            });
            compute_pass.set_pipeline(pipeline);
            compute_pass.set_bind_group(0, &bg, &[]);
            compute_pass.dispatch_workgroups(1, 1, 1);
        }
        self.ctx.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// Accumulates `spp` samples of `scene` into `accum` using the material's classified pipeline.
    ///
    /// Sums into `accum[pixel_index] += Vec3::new(X, Y, Z)` per the sum contract: the pass is
    /// added once, when every chunk has finished, so a failed call leaves `accum` as it was.
    ///
    /// # Errors
    ///
    /// See [`Self::accumulate_via_class`].
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::future_not_send,
            reason = "wgpu web backend buffer mapping futures are !Send; wasm32 is single-threaded"
        )
    )]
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
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::future_not_send,
            reason = "wgpu web backend buffer mapping futures are !Send; wasm32 is single-threaded"
        )
    )]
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
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::future_not_send,
            reason = "wgpu web backend buffer mapping futures are !Send; wasm32 is single-threaded"
        )
    )]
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
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::future_not_send,
            reason = "wgpu web backend buffer mapping futures are !Send; wasm32 is single-threaded"
        )
    )]
    pub async fn accumulate_via_class_with_tools(
        &mut self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        material_class: u32,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), EwError> {
        let num_pixels = scene.width as usize * scene.height as usize;
        if accum.len() != num_pixels {
            return Err(EwError::InvalidBufferSize {
                expected: num_pixels,
                actual: accum.len(),
            });
        }
        if spp == 0 || num_pixels == 0 {
            return Ok(());
        }

        if scene.environment.tray_shadow().is_some()
            || scene.environment.tray_mirror().is_some()
            || material_class::uses_tray_variant(material_class)
        {
            return Err(EwError::TrayVariant);
        }
        if !scene.material.gpu_supported() {
            return Err(EwError::UnsupportedMaterial(scene.material.name.clone()));
        }
        check_tool_limit(tools)?;
        check_samples_per_pixel(
            spp,
            self.ctx.device.limits().max_storage_buffer_binding_size,
        )?;
        let material_class = self.supported_class(material_class);

        // The planes binding as the shader sees it: the planes, then the packed tool records
        // (borrowed unchanged for a convex stone). Hashing it keys the EMA on the tools too.
        let packed = pack_planes_and_tools(scene.planes, tools);
        let kernels =
            needed_kernels_with_surface(material_class, scene, self.surface.needs_ground_arm());
        self.reset_timing_for(scene, &packed, material_class, &kernels);

        // A failed context must be replaced, never revived by clearing its error.
        self.check_uncaptured_error()?;

        let result = self
            .accumulate_prepared(
                scene,
                (&packed, &kernels),
                tool_count_u32(tools),
                material_class,
                sample_offset,
                spp,
                accum,
            )
            .await;
        if result.is_err() {
            // A failed or timed-out chunk can leave the staging buffer mapped-pending;
            // rebuild the per-chunk buffers on the next call.
            self.chunk_buffers = None;
            self.binds = None;
            // The preparation step ends when the step fails.
            diag::clear_prepare(Engine::PathTraced);
        }
        result
    }

    /// Turns an uncaptured wgpu validation/internal error seen since the last check into
    /// [`EwError::DeviceLost`], so a bad bind group or oversize buffer can never yield a
    /// silent black or stale frame (mirrors `GpuFrameRenderer::check_uncaptured_error`).
    pub(super) fn check_uncaptured_error(&self) -> Result<(), EwError> {
        self.ctx
            .failure()
            .map_or(Ok(()), |detail| Err(EwError::DeviceLost(detail)))
    }

    /// Drops the timing estimate when the scene is not the one it was measured on. The estimate
    /// is a per-scene cost; a different design, resolution, material class, scattering switch,
    /// bounce count or kernel set (`kernel_mask`) makes the old one size the first chunk
    /// wrongly.
    fn reset_timing_for(
        &mut self,
        scene: &FrameScene<'_>,
        packed: &[GpuFacetPlane],
        material_class: u32,
        kernels: &[EwKernel],
    ) {
        let kernel_mask = kernels
            .iter()
            .fold(0u32, |mask, kernel| mask | 1u32 << (*kernel as u32));
        let key = SceneKey {
            width: scene.width,
            height: scene.height,
            planes_hash: hash_planes(packed),
            material_class,
            scatters: scene.material.scatters(),
            max_bounces: scene.max_bounces,
            kernel_mask,
        };
        if self.last_scene_key != Some(key) {
            self.ns_per_tuple_ema = None;
            self.last_scene_key = Some(key);
        }
    }

    /// Records a chunk that ran `elapsed_ns` without finishing: its wall time stands in for its
    /// cost per ray tuple, so the next call sizes its first chunk to finish in time instead of
    /// repeating the one that did not.
    pub(super) fn note_chunk_failure(
        &mut self,
        error: &EwError,
        elapsed_ns: f64,
        chunk_rays: usize,
    ) {
        if matches!(error, EwError::ChunkTimeout) {
            self.ns_per_tuple_ema =
                clock::timeout_ema(self.ns_per_tuple_ema, elapsed_ns, chunk_rays);
        }
    }

    /// Encodes the camera, material, planes and environment of `scene` into the scene
    /// buffers, creating them on first use. `packed` is the planes binding: `scene.planes`
    /// followed by the packed tool records (`pack_planes_and_tools`). When `material_class`
    /// carries `material_class::OPTICS_TABLES` it also builds the material's optics table buffer.
    fn upload_scene(
        &mut self,
        scene: &FrameScene<'_>,
        packed: &[GpuFacetPlane],
        (spp, material_class): (u32, u32),
    ) -> Result<(), EwError> {
        let camera_params = GpuCameraParams {
            origin: scene.camera.origin.to_array(),
            fov_tan: scene.camera.fov_tan,
            forward: scene.camera.forward.to_array(),
            width: scene.width as f32,
            right: scene.camera.right.to_array(),
            height: scene.height as f32,
            up: scene.camera.up.to_array(),
            num_samples: spp,
        };
        let material_params = self
            .surface
            .apply_to_material(GpuGemMaterial::encode(scene.material));
        // One finish entry per packed `planes` entry, not per facet: the two bindings are sized
        // alike (`scene_binding_bytes`), and a facet id (planes, then tools) only ever indexes
        // the first `planes + tools` of them -- the rest are never read.
        let facet_finishes = self
            .surface
            .encode_finishes(scene.facet_finishes, packed.len());
        let dummy_transport_params =
            GpuTransportParams::new(0, 0, 0, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, [0.0; 3]);

        if let Some(ref mut sb) = self.scene_buffers {
            sb.update(
                &self.ctx.device,
                &self.ctx.queue,
                &SceneBufferInputs {
                    camera_params: &camera_params,
                    material: &material_params,
                    planes: packed,
                    facet_finishes: &facet_finishes,
                    environment: scene.environment,
                },
            )?;
        } else {
            self.scene_buffers = Some(SceneBuffers::new(
                &self.ctx.device,
                &camera_params,
                &dummy_transport_params,
                &material_params,
                packed,
                &facet_finishes,
                scene.environment,
            )?);
        }
        if material_class::uses_optics_tables(material_class)
            && let Some(ref mut sb) = self.scene_buffers
        {
            sb.optics_tables.ensure(
                &self.ctx.device,
                scene.material,
                bytemuck::bytes_of(&material_params),
            );
        }
        Ok(())
    }

    /// Makes sure the per-chunk ray buffers can hold `pixels` pixels and `rays` ray tuples.
    fn ensure_chunk_buffers(&mut self, pixels: usize, rays: usize) {
        if let Some(ref mut cb) = self.chunk_buffers {
            cb.ensure_capacity(&self.ctx.device, pixels, rays);
        } else {
            self.chunk_buffers = Some(ChunkRayBuffers::new(&self.ctx.device, pixels, rays));
        }
    }

    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::future_not_send,
            reason = "wgpu web backend buffer mapping futures are !Send; wasm32 is single-threaded"
        )
    )]
    #[expect(
        clippy::too_many_arguments,
        reason = "the packed planes binding and its tool count ride beside the scene so the \
                  planar callers keep the scene struct they have"
    )]
    async fn accumulate_prepared(
        &mut self,
        scene: &FrameScene<'_>,
        (packed, kernels): (&[GpuFacetPlane], &[EwKernel]),
        tool_count: u32,
        material_class: u32,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> Result<(), EwError> {
        let num_pixels = accum.len();
        diag::set_prepare(Engine::PathTraced, PrepareStep::Uploading, 0, 1);
        self.upload_scene(scene, packed, (spp, material_class))?;
        self.compile_kernels(kernels, material_class)?;
        diag::set_prepare(Engine::PathTraced, PrepareStep::FirstTrace, 0, 1);
        // The preparation ends with the first chunk's readback of this call.
        let mut preparing = true;

        let max_storage_binding = self.ctx.device.limits().max_storage_buffer_binding_size;
        let byte_budget_pixels = chunk_pixels_for(
            self.chunk_budget_bytes,
            spp,
            num_pixels,
            max_storage_binding,
        );

        // The chunks are kept here and added to `accum` once every one has finished, so an
        // error in a later chunk never leaves the first pixels one pass ahead of the rest.
        let mut chunks: Vec<PassChunk> = Vec::new();
        let mut pixel_offset = 0usize;
        while pixel_offset < num_pixels {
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
                tool_count,
                sample_offset,
                pixels_this_chunk,
                pixel_offset,
            )
            .with_estimator(self.frame_estimator(), self.surface.is_ideal_for_cpu());

            clock::set_readback_deadline_ms(clock::chunk_deadline_ms(
                self.ns_per_tuple_ema,
                chunk_rays,
            ));
            let start = clock::Instant::now();
            let first_of_session = !self.traced_once;

            let outcome = {
                let scene_buffers = self
                    .scene_buffers
                    .as_ref()
                    .expect("scene buffers initialized");
                let chunk_buffers = self
                    .chunk_buffers
                    .as_ref()
                    .expect("chunk buffers initialized");

                execute_chunk(
                    &self.ctx.device,
                    &self.ctx.queue,
                    (&mut self.pipelines, &mut self.binds),
                    scene_buffers,
                    chunk_buffers,
                    scene,
                    (material_class, kernels),
                    pixel_offset,
                    pixels_this_chunk,
                    spp,
                    &chunk_params,
                    (self.validate_raw_samples, first_of_session),
                )
                .await
                .map_err(|error| match self.ctx.failure() {
                    Some(_) => {
                        EwError::DeviceLost(self.ctx.failure_with_symptom(&error.to_string()))
                    }
                    None => error,
                })
            };
            let result = match outcome {
                Ok(result) => result,
                Err(error) => {
                    self.note_chunk_failure(&error, start.elapsed().as_nanos() as f64, chunk_rays);
                    return Err(error);
                }
            };

            // A validation error never fails the dispatch call itself: the pass is skipped
            // and the readback returns zeros or the previous chunk. Never accept that.
            self.check_uncaptured_error()?;
            self.traced_once = true;
            if preparing {
                diag::clear_prepare(Engine::PathTraced);
                preparing = false;
            }

            // The first chunk of a session carries pipeline warm-up and first-use driver cost,
            // which is not the cost of a chunk: it does not seed the estimate.
            if !first_of_session {
                let ns_per_tuple = start.elapsed().as_nanos() as f64 / chunk_rays as f64;
                self.ns_per_tuple_ema = Some(clock::blend_ema(self.ns_per_tuple_ema, ns_per_tuple));
            }

            chunks.push((pixel_offset, result));

            pixel_offset += pixels_this_chunk;
        }

        commit_pass(accum, &chunks);
        Ok(())
    }
}

#[cfg(test)]
mod pass_tests {
    use super::*;

    /// Chunks are kept until the pass is whole; the caller's buffer changes only at the commit,
    /// and then by exactly the per-pixel triplets.
    #[test]
    fn a_pass_reaches_the_callers_buffer_only_at_the_commit() {
        let mut accum = vec![Vec3::new(1.0, 2.0, 3.0); 4];
        let before = accum.clone();
        let mut chunks: Vec<PassChunk> = vec![(0, vec![0.5, 0.25, 0.125, 1.5, 1.25, 1.125])];
        // A later chunk fails here: the chunks are dropped and `accum` was never written.
        assert_eq!(accum, before);
        chunks.push((2, vec![2.5, 2.25, 2.125, 3.5, 3.25, 3.125]));
        commit_pass(&mut accum, &chunks);
        let expected = [
            Vec3::new(1.5, 2.25, 3.125),
            Vec3::new(2.5, 3.25, 4.125),
            Vec3::new(3.5, 4.25, 5.125),
            Vec3::new(4.5, 5.25, 6.125),
        ];
        assert_eq!(accum, expected);
    }

    /// One pixel's rays must fit one chunk: a sample count above the ray limit is refused before
    /// any buffer is sized for it.
    #[test]
    fn samples_per_pixel_above_the_ray_limit_are_refused() {
        // A 128 MiB binding holds 466 033 rays of 288 bytes.
        let binding = 128 * 1024 * 1024;
        assert_eq!(max_rays_per_chunk(binding), 466_033);
        assert!(check_samples_per_pixel(466_033, binding).is_ok());
        assert!(matches!(
            check_samples_per_pixel(466_034, binding),
            Err(EwError::InvalidBufferSize {
                expected: 466_033,
                actual: 466_034
            })
        ));
        // A large binding is capped by what one dispatch addresses.
        assert_eq!(
            max_rays_per_chunk(u64::MAX / 2),
            MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE
        );
        assert!(check_samples_per_pixel(1, 288).is_ok());
    }
}
