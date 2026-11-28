//! The fragment and refine kernels (beam guide §14.7 item 2).
//!
//! One invocation per (leaf, covered pixel), lighting through the tracer's own WGSL environment
//! functions, refine pass up to six levels. Each fragment writes its own XYZ slot;
//! `reduce_beam_fragments.wgsl` sums the slots per pixel in fixed order.
//!
//! # How the kernel source is made
//!
//! `build.rs` assembles the megakernel text as prelude + zoned-patched bounce text + the
//! `transport_main` body. The fragment kernel takes that generated text up to `transport_main`
//! (so `GpuGemMaterial` keeps its zoned layout and the environment functions are the shipped
//! ones) and appends `shaders/beam/fragments.wgsl`; the refine kernel appends `refine.wgsl` too.
//! Anchors are counted: any other count declines (`None`).
//!
//! # Bindings
//!
//! Group 0 only (the pipelines use an inferred layout, so exactly the statically reached
//! resources are bound): the scene bindings `0` camera, `1` params, `10` `hdr_texels` and `11`
//! `hdr_env_dims` of the megakernel, and the beam range `200..=208`.

use std::sync::OnceLock;

use super::buffers::{FragmentPlan, LeafBufferSet};
use crate::renderer::gpu::frame::SHADER_SRC;
#[cfg(any(test, target_arch = "wasm32"))]
use crate::renderer::{gpu::context::GpuContext, gpu_backend::GpuSceneRef};

/// `shaders/beam/fragments.wgsl`.
pub const FRAGMENTS_WGSL: &str = include_str!("../../shaders/beam/fragments.wgsl");

/// `shaders/beam/refine.wgsl`.
pub const REFINE_WGSL: &str = include_str!("../../shaders/beam/refine.wgsl");

/// The entry point of the first-level kernel.
pub const FRAGMENTS_ENTRY: &str = "bm_fragments_main";

/// The entry point of the refine kernel.
pub const REFINE_ENTRY: &str = "bm_refine_main";

/// The beam bindings of both kernels (group 0), inside the beam range 200-219.
pub const BEAM_BINDINGS: [u32; 9] = [200, 201, 202, 203, 204, 205, 206, 207, 208];

/// The megakernel scene bindings both kernels reach: camera, params, `hdr_texels`, `hdr_env_dims`.
pub const SCENE_BINDINGS: [u32; 4] = [0, 1, 10, 11];

/// Storage buffers per shader stage both kernels need (eight beam buffers and `hdr_texels`).
pub const STORAGE_BUFFERS: u32 = 9;

/// Uniform buffers per shader stage both kernels need (camera, params, `hdr_env_dims`, own).
pub const UNIFORM_BUFFERS: u32 = 4;

/// Invocations per workgroup (matches `@workgroup_size` in the shaders).
pub const WORKGROUP_SIZE: u32 = 16;

/// Workgroup memory per workgroup in bytes (`16 * 40` `vec2<f32>` scratch slots).
pub const WORKGROUP_STORAGE_BYTES: u32 = 5120;

/// The spectral node count of the test entry points (`BeamSettings` default).
#[cfg(test)]
pub const DEFAULT_N_LAMBDA: u32 = 48;

/// The smoothness tolerance `τ_L` of the test entry points (guide §11.4).
#[cfg(test)]
pub const DEFAULT_TOLERANCE: f32 = 1e-3;

/// The deepest refine level (guide §11.4); larger requests are clamped to it.
pub const MAX_REFINE_LEVELS: u32 = 6;

/// The most workgroups along x of one dispatch (the shaders flatten the 2-D grid).
const MAX_GROUPS_X: u32 = 4096;

/// The most fragment slots one kernel submission covers; larger plans run as several chunks.
pub const FRAGMENT_CHUNK: u32 = 4096;

/// The fewest fragment slots one submission covers, a multiple of [`WORKGROUP_SIZE`].
pub const MIN_FRAGMENT_CHUNK: u32 = 256;

/// `max_levels * n_lambda` at the defaults (six levels, 48 nodes), where a chunk is
/// [`FRAGMENT_CHUNK`] slots.
const REFERENCE_FRAGMENT_COST: u64 = 6 * 48;

/// The slots one submission covers for refine depth `max_levels` and `n_lambda` spectral nodes.
///
/// A fragment's work grows with the depth and with the node count, so the chunk shrinks in
/// proportion from [`FRAGMENT_CHUNK`] (reached at the defaults and below) down to
/// [`MIN_FRAGMENT_CHUNK`], keeping one submission well inside the operating system's GPU watchdog.
/// A multiple of [`WORKGROUP_SIZE`]. Chunking never changes a slot's value.
#[must_use]
pub fn fragment_chunk(max_levels: u32, n_lambda: u32) -> u32 {
    let cost = u64::from(max_levels.clamp(1, MAX_REFINE_LEVELS)) * u64::from(n_lambda.max(1));
    let scaled = u64::from(FRAGMENT_CHUNK) * REFERENCE_FRAGMENT_COST / cost;
    let scaled = u32::try_from(scaled)
        .unwrap_or(FRAGMENT_CHUNK)
        .min(FRAGMENT_CHUNK);
    (scaled / WORKGROUP_SIZE * WORKGROUP_SIZE).max(MIN_FRAGMENT_CHUNK)
}

// The shaders keep `BM_SLOT_STRIDE` (40) `vec2<f32>` scratch slots for each of `BM_WG` (16)
// invocations; the host's workgroup size and storage requirement must match.
const _: () = assert!(WORKGROUP_STORAGE_BYTES == WORKGROUP_SIZE * 40 * 8);
const _: () = assert!(MIN_FRAGMENT_CHUNK.is_multiple_of(WORKGROUP_SIZE));
const _: () = assert!(FRAGMENT_CHUNK.is_multiple_of(WORKGROUP_SIZE));
const _: () = assert!(crate::renderer::beam::beam::GPU_LEAF_MAX_VERTICES == 8);

/// The bound on the wait for one fragment or refine chunk.
///
/// A chunk is a few thousand fragments, so 30 s is far above a healthy run and still surfaces a
/// wedged or hopelessly slow device as a decline.
pub const BEAM_CHUNK_WAIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// The decline reason when a chunk did not finish within [`BEAM_CHUNK_WAIT_TIMEOUT`].
pub const DECLINE_TIME_BOUND: &str = "fragment kernels exceeded the GPU time bound";

/// The decline reason when the device or the plan cannot run the fragment kernels.
pub const DECLINE_KERNEL: &str = "fragment kernel declined";

/// Why a cancellable fragment dispatch produced no slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FragmentStop {
    /// The cancel token was observed set between chunks.
    Cancelled,
    /// The device declined; the text is the reason for the log and the render note.
    Declined(&'static str),
}

/// Single-line anchors that must occur exactly once in the megakernel text for the kernel to be
/// assembled: the functions and declarations the beam units call.
pub const REQUIRED_ANCHORS: [&str; 14] = [
    "fn sample_environment_with_rig(",
    "fn studio_dispatch(",
    "fn hdr_env_radiance_at(",
    "fn studio_spectral_power(",
    "fn daylight_sun_factor(",
    "fn cie_1931_cmf(",
    "fn studio_rig_key_dir(",
    "fn studio_rig_fill_dir(",
    "var<uniform> camera: GpuCameraParams;",
    "var<uniform> params: GpuTransportParams;",
    "var<storage, read> hdr_texels: array<vec4<f32>>;",
    "var<uniform> hdr_env_dims: HdrEnvDims;",
    "const SUN_DISC_COS: f32",
    "const SUN_ONE_MINUS_COS: f32",
];

/// The per-fragment output of [`dispatch_fragments_cancellable`]: `plan.total` slots of
/// `vec4<f32>` (XYZ and a spare lane), in the plan's fragment order.
pub struct FragmentSlots {
    /// The slot buffer (storage and copy source, read by the reduction).
    pub slots: wgpu::Buffer,
    /// The slot count.
    pub count: u32,
}

/// The knobs of one fragment dispatch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FragmentOptions {
    /// The deepest fragment subdivision (clamped to [`MAX_REFINE_LEVELS`]).
    pub max_levels: u32,
    /// The spectral node count `N_λ` the leaves' node indices refer to.
    pub n_lambda: u32,
    /// The smoothness tolerance `τ_L`.
    pub tolerance: f32,
}

#[cfg(test)]
impl FragmentOptions {
    /// The defaults ([`DEFAULT_N_LAMBDA`], [`DEFAULT_TOLERANCE`]) with `max_levels`.
    #[must_use]
    pub const fn new(max_levels: u32) -> Self {
        Self {
            max_levels,
            n_lambda: DEFAULT_N_LAMBDA,
            tolerance: DEFAULT_TOLERANCE,
        }
    }
}

/// The generated megakernel text up to its entry point: prelude and zoned bounce text. `None`
/// when an anchor is missing or ambiguous.
fn kernel_prefix(source: &str) -> Option<&str> {
    for anchor in REQUIRED_ANCHORS {
        if source.matches(anchor).count() != 1 {
            return None;
        }
    }
    let entry = "fn transport_main(";
    if source.matches(entry).count() != 1 {
        return None;
    }
    let at = source.find(entry)?;
    let attribute = source[..at].rfind("@compute")?;
    if source[attribute..at].contains(['{', ';']) {
        return None;
    }
    Some(&source[..attribute])
}

/// The first-level fragment kernel: the generated text up to `transport_main` plus
/// `fragments.wgsl`; built once, `None` when an anchor drifted.
#[must_use]
pub fn fragment_kernel_source() -> Option<&'static str> {
    static SOURCE: OnceLock<Option<String>> = OnceLock::new();
    SOURCE
        .get_or_init(|| {
            kernel_prefix(SHADER_SRC).map(|prefix| format!("{prefix}\n{FRAGMENTS_WGSL}"))
        })
        .as_deref()
}

/// The refine kernel: [`fragment_kernel_source`] plus `refine.wgsl`.
#[must_use]
pub fn refine_kernel_source() -> Option<&'static str> {
    static SOURCE: OnceLock<Option<String>> = OnceLock::new();
    SOURCE
        .get_or_init(|| {
            kernel_prefix(SHADER_SRC)
                .map(|prefix| format!("{prefix}\n{FRAGMENTS_WGSL}\n{REFINE_WGSL}"))
        })
        .as_deref()
}

/// Runs the fragment kernel and its refine pass over the batch's leaves under the scene's
/// lighting; `None` when the device declines (limits, pipeline creation, a lost device).
///
/// Uses the default `N_λ` and `τ_L`; [`dispatch_fragments_with`] takes them explicitly.
#[cfg(test)]
#[must_use]
pub fn dispatch_fragments(
    ctx: &GpuContext,
    scene: &GpuSceneRef<'_>,
    leaves: &LeafBufferSet,
    plan: &FragmentPlan,
    max_levels: u32,
) -> Option<FragmentSlots> {
    dispatch_fragments_with(ctx, scene, leaves, plan, &FragmentOptions::new(max_levels))
}

/// Whether `plan` describes `leaves`.
fn plan_matches(plan: &FragmentPlan, leaves: &LeafBufferSet) -> bool {
    let count = leaves.leaf_count as usize;
    plan.first_fragment.len() == count + 1
        && plan.pixel_rects.len() == count
        && plan.first_fragment.last() == Some(&plan.total)
}

#[cfg(all(test, target_arch = "wasm32"))]
/// Beam fragments are not offered in the browser.
#[must_use]
pub fn dispatch_fragments_with(
    ctx: &GpuContext,
    scene: &GpuSceneRef<'_>,
    leaves: &LeafBufferSet,
    plan: &FragmentPlan,
    options: &FragmentOptions,
) -> Option<FragmentSlots> {
    let _ = (ctx, scene, leaves, plan, options);
    None
}

#[cfg(target_arch = "wasm32")]
/// Beam fragments are not offered in the browser.
///
/// # Errors
///
/// Always [`FragmentStop::Declined`].
pub fn dispatch_fragments_cancellable(
    ctx: &GpuContext,
    scene: &GpuSceneRef<'_>,
    leaves: &LeafBufferSet,
    plan: &FragmentPlan,
    options: &FragmentOptions,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<FragmentSlots, FragmentStop> {
    let _ = (ctx, scene, leaves, plan, options, cancel);
    Err(FragmentStop::Declined(DECLINE_KERNEL))
}

#[cfg(target_arch = "wasm32")]
/// Beam fragments are not offered in the browser.
#[must_use]
pub const fn precompile_pipelines(ctx: &GpuContext) -> bool {
    let _ = ctx;
    false
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub use native::dispatch_fragments_with;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{dispatch_fragments_cancellable, precompile_pipelines};

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        sync::{
            Arc, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
    };

    use bytemuck::{Pod, Zeroable};

    use super::{
        BEAM_CHUNK_WAIT_TIMEOUT, DECLINE_KERNEL, DECLINE_TIME_BOUND, FRAGMENTS_ENTRY,
        FragmentOptions, FragmentSlots, FragmentStop, MAX_GROUPS_X, MAX_REFINE_LEVELS,
        REFINE_ENTRY, STORAGE_BUFFERS, UNIFORM_BUFFERS, WORKGROUP_SIZE, WORKGROUP_STORAGE_BYTES,
        fragment_chunk, fragment_kernel_source, plan_matches, refine_kernel_source,
    };
    use crate::{
        optics::raytracer::{EnvironmentSource, head_shadow_cosines},
        renderer::{
            beam::lighting::sigma_l,
            buffers::{GpuCameraParams, GpuTransportParams},
            env_map_gpu::{GpuHdrEnvDims, HdrEnvGpuData},
            gpu::{compute, context::GpuContext, frame::environment_params},
            gpu_backend::GpuSceneRef,
        },
    };

    use super::super::{
        buffers::{
            FragmentPlan, LeafBufferSet, ScopeFault, busy_reason, note_abandoned, with_error_scopes,
        },
        device_caches::{BeamFragmentPipelines, BeamHdr},
        engine::DECLINE_OUT_OF_MEMORY,
    };

    /// `BmParams` of the shaders (32 bytes).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Pod, Zeroable)]
    struct FragParams {
        total: u32,
        leaf_count: u32,
        n_lambda: u32,
        max_levels: u32,
        tolerance: f32,
        sigma: f32,
        grid_width: u32,
        /// The chunk's first slot; the shaders add it to the invocation's slot.
        slot_base: u32,
    }

    const _: () = assert!(size_of::<FragParams>() == 32);

    /// The texels and size of an HDR environment as the beam kernels bind them (bindings 10, 11).
    fn upload_hdr(
        device: &wgpu::Device,
        label: &str,
        texels: &[[f32; 4]],
        size: (u32, u32),
    ) -> BeamHdr {
        let dims = GpuHdrEnvDims {
            width: size.0,
            height: size.1,
            _pad0: 0,
            _pad1: 0,
        };
        BeamHdr {
            texels: compute::upload(device, label, texels, wgpu::BufferUsages::STORAGE),
            dims: compute::upload(
                device,
                label,
                std::slice::from_ref(&dims),
                wgpu::BufferUsages::UNIFORM,
            ),
        }
    }

    /// The HDR environment of `map` on `ctx`'s device, uploaded once per distinct map.
    ///
    /// The cache key is the map's process-unique id and its size, so a hit costs no pass over
    /// the texels. Only the texels and the size are uploaded: the kernels do not importance-sample
    /// the map. `None` when the map's size does not fit the GPU size words.
    fn hdr_for(
        ctx: &GpuContext,
        map: &crate::renderer::env_map::EnvironmentMap,
    ) -> Option<Arc<BeamHdr>> {
        let key = (map.id(), map.width(), map.height());
        let mut slot = ctx
            .beam_caches
            .hdr
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((cached, data)) = slot.as_ref()
            && *cached == key
        {
            return Some(Arc::clone(data));
        }
        let size = (
            u32::try_from(map.width()).ok()?,
            u32::try_from(map.height()).ok()?,
        );
        let texels: Vec<[f32; 4]> = map
            .pixels()
            .iter()
            .map(|&[r, g, b]| [r, g, b, 0.0])
            .collect();
        let data = Arc::new(upload_hdr(&ctx.device, "beam hdr env", &texels, size));
        *slot = Some((key, Arc::clone(&data)));
        drop(slot);
        Some(data)
    }

    /// The one-texel black environment bound while the scene's environment is not an HDR map.
    fn studio_hdr_for(ctx: &GpuContext) -> Arc<BeamHdr> {
        let mut slot = ctx
            .beam_caches
            .studio_hdr
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = slot.as_ref() {
            return Arc::clone(found);
        }
        let data = Arc::new(upload_hdr(
            &ctx.device,
            "beam hdr env (placeholder)",
            &[[0.0; 4]],
            (1, 1),
        ));
        *slot = Some(Arc::clone(&data));
        drop(slot);
        data
    }

    /// An image size as `f32`; sizes are far below 2^24, so the cast is exact.
    #[expect(
        clippy::cast_precision_loss,
        reason = "image sizes are far below 2^24, exactly representable"
    )]
    const fn px_f32(v: u32) -> f32 {
        v as f32
    }

    fn device_suffices(ctx: &GpuContext) -> bool {
        let limits = ctx.device.limits();
        limits.max_storage_buffers_per_shader_stage >= STORAGE_BUFFERS
            && limits.max_uniform_buffers_per_shader_stage >= UNIFORM_BUFFERS
            && limits.max_compute_workgroup_storage_size >= WORKGROUP_STORAGE_BYTES
            && limits.max_compute_invocations_per_workgroup >= WORKGROUP_SIZE
            && limits.max_compute_workgroup_size_x >= WORKGROUP_SIZE
    }

    /// The compiled kernels of `ctx`'s device, compiled once; `None` when compilation fails.
    fn pipelines_for(ctx: &GpuContext) -> Option<Arc<BeamFragmentPipelines>> {
        let mut slot = ctx
            .beam_caches
            .fragment_pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = slot.as_ref() {
            return Some(Arc::clone(found));
        }
        let fragments_source = fragment_kernel_source()?;
        let refine_source = refine_kernel_source()?;
        let info = ctx.adapter.get_info();
        let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let built = catch_unwind(AssertUnwindSafe(|| BeamFragmentPipelines {
            fragments: compute::create_persisted_compute_pipeline(
                &ctx.device,
                &info,
                "beam fragments",
                fragments_source,
                FRAGMENTS_ENTRY,
                &[],
            ),
            refine: compute::create_persisted_compute_pipeline(
                &ctx.device,
                &info,
                "beam refine",
                refine_source,
                REFINE_ENTRY,
                &[],
            ),
        }));
        let error = pollster::block_on(scope.pop());
        if let Some(error) = error {
            tracing::warn!(%error, "beam fragment kernels failed to compile");
            return None;
        }
        let pipelines = Arc::new(built.ok()?);
        *slot = Some(Arc::clone(&pipelines));
        drop(slot);
        Some(pipelines)
    }

    /// The megakernel's camera and params uniforms for the scene's environment.
    fn scene_uniforms(scene: &GpuSceneRef<'_>) -> (GpuCameraParams, GpuTransportParams) {
        let camera = scene.camera;
        let camera_params = GpuCameraParams {
            origin: camera.origin.to_array(),
            fov_tan: camera.fov_tan,
            forward: camera.forward.to_array(),
            width: px_f32(scene.width),
            right: camera.right.to_array(),
            height: px_f32(scene.height),
            up: camera.up.to_array(),
            num_samples: 1,
        };
        let env = scene.environment;
        let (env_mode, temp_k, spot_mult, exposure, yaw, pitch, use_d65, model, backdrop) =
            environment_params(env);
        let params = GpuTransportParams::new(
            1, 1, 0, env_mode, 0.0, temp_k, spot_mult, exposure, yaw, pitch, [1.0; 3],
        )
        .with_studio_use_d65(use_d65)
        .with_studio_model(model)
        .with_tent_of(env)
        .with_hdr_of(env)
        .with_backdrop(backdrop)
        .with_surface_glare(env.surface_glare())
        .with_head_shadow(head_shadow_cosines(env.head_shadow_deg()));
        (camera_params, params)
    }

    /// `(groups_x, groups_y)` covering `total` fragments within the device's dispatch limit.
    fn grid(ctx: &GpuContext, total: u32) -> Option<(u32, u32)> {
        let limit = ctx.device.limits().max_compute_workgroups_per_dimension;
        let groups = total.div_ceil(WORKGROUP_SIZE).max(1);
        let x = groups.min(MAX_GROUPS_X.min(limit));
        let y = groups.div_ceil(x);
        (y <= limit).then_some((x, y))
    }

    fn empty_slots(ctx: &GpuContext) -> FragmentSlots {
        FragmentSlots {
            slots: compute::zeroed_buffer::<[f32; 4]>(
                &ctx.device,
                "beam fragment slots (empty)",
                1,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
            count: 0,
        }
    }

    /// Runs the fragment kernel and its refine pass with explicit options.
    ///
    /// [`dispatch_fragments_cancellable`] with a token that is never set; `None` on any decline.
    #[cfg(test)]
    #[must_use]
    pub fn dispatch_fragments_with(
        ctx: &GpuContext,
        scene: &GpuSceneRef<'_>,
        leaves: &LeafBufferSet,
        plan: &FragmentPlan,
        options: &FragmentOptions,
    ) -> Option<FragmentSlots> {
        dispatch_fragments_cancellable(ctx, scene, leaves, plan, options, &AtomicBool::new(false))
            .ok()
    }

    /// Compiles the two beam kernels of `ctx`'s device ahead of the first batch; `false` when the
    /// device cannot run them or compilation fails.
    #[must_use]
    pub fn precompile_pipelines(ctx: &GpuContext) -> bool {
        device_suffices(ctx) && pipelines_for(ctx).is_some()
    }

    /// Runs the fragment kernel and its refine pass in chunks of [`fragment_chunk`] slots.
    ///
    /// Every fragment chunk runs first, then the refine chunks over the refine list: the list is
    /// global and the number of its entries is read back after the fragment chunks, so the refine
    /// pass covers only the fragments that need it. Each chunk's submission is waited for with
    /// [`BEAM_CHUNK_WAIT_TIMEOUT`] and `cancel` is polled between chunks, so one piece can neither
    /// run unbounded nor ignore a cancel. A chunk that misses the bound is recorded as an
    /// abandoned dispatch of the device. Allocation and validation errors are captured in error
    /// scopes around the whole dispatch.
    ///
    /// # Errors
    ///
    /// [`FragmentStop::Cancelled`] when `cancel` was observed set; [`FragmentStop::Declined`] for
    /// a device that is busy, too small or lost, a plan that does not match the leaves, an
    /// out-of-memory or validation error, or a chunk that exceeded the time bound.
    pub fn dispatch_fragments_cancellable(
        ctx: &GpuContext,
        scene: &GpuSceneRef<'_>,
        leaves: &LeafBufferSet,
        plan: &FragmentPlan,
        options: &FragmentOptions,
        cancel: &AtomicBool,
    ) -> Result<FragmentSlots, FragmentStop> {
        if cancel.load(Ordering::Relaxed) {
            return Err(FragmentStop::Cancelled);
        }
        if !plan_matches(plan, leaves) || !device_suffices(ctx) || ctx.failure().is_some() {
            return Err(FragmentStop::Declined(DECLINE_KERNEL));
        }
        if let Some(reason) = busy_reason(ctx) {
            return Err(FragmentStop::Declined(reason));
        }
        if plan.total == 0 {
            return Ok(empty_slots(ctx));
        }
        let result = match with_error_scopes(ctx, || run(ctx, scene, leaves, plan, options, cancel))
        {
            Ok(result) => result,
            Err(ScopeFault::OutOfMemory) => {
                return Err(FragmentStop::Declined(DECLINE_OUT_OF_MEMORY));
            }
            Err(ScopeFault::Validation) => return Err(FragmentStop::Declined(DECLINE_KERNEL)),
        };
        if ctx.failure().is_some() {
            return Err(FragmentStop::Declined(DECLINE_KERNEL));
        }
        result
    }

    /// What every chunk of one dispatch shares: the context, the cancel token, the slots one chunk
    /// covers, the parameters a chunk starts from and the uniform buffer (binding 208) they are
    /// written to before each submission.
    struct ChunkJob<'a> {
        ctx: &'a GpuContext,
        cancel: &'a AtomicBool,
        chunk: u32,
        params: FragParams,
        params_buffer: &'a wgpu::Buffer,
    }

    impl ChunkJob<'_> {
        /// Submits `pipeline` with `group` over the chunk starting at entry `base` (the chunk
        /// ends at `end` at the latest) and waits for it.
        ///
        /// The previous chunk's wait has returned before the parameters are rewritten, so one
        /// uniform buffer serves every chunk.
        fn run(
            &self,
            pipeline: &wgpu::ComputePipeline,
            group: &wgpu::BindGroup,
            (base, end): (u32, u32),
        ) -> Result<(), FragmentStop> {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(FragmentStop::Cancelled);
            }
            let device = &self.ctx.device;
            let size = (end - base).min(self.chunk);
            let (groups_x, groups_y) =
                grid(self.ctx, size).ok_or(FragmentStop::Declined(DECLINE_KERNEL))?;
            self.ctx.queue.write_buffer(
                self.params_buffer,
                0,
                bytemuck::bytes_of(&FragParams {
                    total: size,
                    grid_width: groups_x * WORKGROUP_SIZE,
                    slot_base: base,
                    ..self.params
                }),
            );
            let index = compute::dispatch(
                device,
                &self.ctx.queue,
                pipeline,
                group,
                (groups_x, groups_y, 1),
            );
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(index.clone()),
                    timeout: Some(BEAM_CHUNK_WAIT_TIMEOUT),
                })
                .map_err(|error| {
                    tracing::warn!(%error, base, "beam fragment chunk missed the GPU time bound");
                    note_abandoned(self.ctx, index);
                    FragmentStop::Declined(DECLINE_TIME_BOUND)
                })?;
            Ok(())
        }
    }

    fn run(
        ctx: &GpuContext,
        scene: &GpuSceneRef<'_>,
        leaves: &LeafBufferSet,
        plan: &FragmentPlan,
        options: &FragmentOptions,
        cancel: &AtomicBool,
    ) -> Result<FragmentSlots, FragmentStop> {
        let declined = FragmentStop::Declined(DECLINE_KERNEL);
        let device = &ctx.device;
        let pipelines = pipelines_for(ctx).ok_or(declined)?;
        let chunk = fragment_chunk(options.max_levels, options.n_lambda);
        grid(ctx, chunk.min(plan.total)).ok_or(declined)?;
        let (camera_params, transport) = scene_uniforms(scene);
        let hdr = match scene.environment {
            EnvironmentSource::HdrMap { map, .. } => {
                if !HdrEnvGpuData::fits_storage_binding(device, map) {
                    return Err(declined);
                }
                hdr_for(ctx, map).ok_or(declined)?
            }
            EnvironmentSource::Studio { .. } => studio_hdr_for(ctx),
        };
        let uniform = wgpu::BufferUsages::UNIFORM;
        let storage = wgpu::BufferUsages::STORAGE;
        let camera = compute::upload(device, "beam camera", &[camera_params], uniform);
        let params = compute::upload(device, "beam scene params", &[transport], uniform);
        let first = compute::upload(device, "beam first fragment", &plan.first_fragment, storage);
        let rects = compute::upload(device, "beam pixel rects", &plan.pixel_rects, storage);
        // wgpu buffers start zeroed, so the slot and list buffers need no host-side zeros.
        let slots = zero_buffer(
            device,
            "beam fragment slots",
            u64::from(plan.total) * SLOT_BYTES,
            storage | wgpu::BufferUsages::COPY_SRC,
        );
        let list = zero_buffer(
            device,
            "beam refine list",
            u64::from(plan.total) * LIST_ENTRY_BYTES,
            storage,
        );
        let count = zero_buffer(
            device,
            "beam refine count",
            LIST_ENTRY_BYTES,
            storage | wgpu::BufferUsages::COPY_SRC,
        );
        let params_buffer = frag_params_buffer(device);
        let job = ChunkJob {
            ctx,
            cancel,
            chunk,
            params: FragParams {
                total: plan.total,
                leaf_count: leaves.leaf_count,
                n_lambda: options.n_lambda.max(1),
                max_levels: options.max_levels.min(MAX_REFINE_LEVELS),
                tolerance: options.tolerance,
                sigma: sigma_l(&scene.environment),
                grid_width: 0,
                slot_base: 0,
            },
            params_buffer: &params_buffer,
        };
        let entries = [
            (0, &camera),
            (1, &params),
            (10, &hdr.texels),
            (11, &hdr.dims),
            (200, &leaves.headers),
            (201, &leaves.vertices),
            (202, &leaves.nodes),
            (203, &first),
            (204, &rects),
            (205, &slots),
            (206, &list),
            (207, &count),
            (208, &params_buffer),
        ];
        let fragments_group = compute::bind_buffers(
            device,
            "beam fragments bind group",
            &pipelines.fragments,
            &entries,
        );
        for base in (0..plan.total).step_by(chunk as usize) {
            job.run(&pipelines.fragments, &fragments_group, (base, plan.total))?;
        }
        let refine_total = refine_count(ctx, &count)?.min(plan.total);
        if refine_total > 0 {
            let refine_group = compute::bind_buffers(
                device,
                "beam refine bind group",
                &pipelines.refine,
                &entries,
            );
            for base in (0..refine_total).step_by(chunk as usize) {
                job.run(&pipelines.refine, &refine_group, (base, refine_total))?;
            }
        }
        Ok(FragmentSlots {
            slots,
            count: plan.total,
        })
    }

    /// Bytes of one fragment slot (`vec4<f32>`).
    const SLOT_BYTES: u64 = 16;

    /// Bytes of one refine-list entry and of the refine count (`u32`).
    const LIST_ENTRY_BYTES: u64 = 4;

    /// The uniform buffer the chunks of one run rewrite their [`FragParams`] into.
    fn frag_params_buffer(device: &wgpu::Device) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("beam fragment params"),
            size: size_of::<FragParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// A device buffer of `bytes` bytes, zeroed by wgpu (no host copy).
    fn zero_buffer(
        device: &wgpu::Device,
        label: &str,
        bytes: u64,
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes.max(LIST_ENTRY_BYTES),
            usage,
            mapped_at_creation: false,
        })
    }

    /// The number of entries the fragment chunks put on the refine list, read back from `count`
    /// (a `COPY_SRC` buffer of one `u32`).
    fn refine_count(ctx: &GpuContext, count: &wgpu::Buffer) -> Result<u32, FragmentStop> {
        let device = &ctx.device;
        let (staging, copy) =
            compute::copy_to_staging::<u32>(device, &ctx.queue, count, 1, "beam refine count copy");
        let receiver = compute::begin_map_read(&staging);
        compute::finish_map_read::<u32>(device, &staging, copy, &receiver)
            .ok()
            .and_then(|words| words.first().copied())
            .ok_or_else(|| {
                tracing::warn!("beam refine count readback failed");
                FragmentStop::Declined(DECLINE_KERNEL)
            })
    }
}
