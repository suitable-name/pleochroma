//! Pipeline compilation and bind-group construction.
//!
//! This covers the megakernel's own bind group
//! (`build_bind_group_with_tables` and [`build_chunk_bind_group`]) plus the five wavefront
//! pipelines ([`WavefrontPipelines`]) and their four per-round bind groups
//! ([`WavefrontRoundBindGroups`]). `build_bind_group_with_tables` and its argument struct exist in
//! the unit tests and with the `gpu-self-test` feature: the self-tests use them, neither
//! production path (native or browser) does.

#[cfg(any(test, feature = "gpu-self-test"))]
use crate::renderer::{
    buffers::{GpuCameraParams, GpuGemMaterial, GpuTransportParams},
    env_map_gpu::HdrEnvGpuData,
};
use crate::{
    geometry::GpuFacetPlane,
    optics::tables::OPTICS_TABLES_BINDING,
    renderer::gpu::{GpuContext, cie_tables::CIE_TABLES_BINDING, compute},
};
#[cfg(any(test, feature = "gpu-self-test"))]
use wgpu::BufferUsages;

use super::scene_buffers::{FrameSceneBuffers, TransportOutputs};
#[cfg(not(target_arch = "wasm32"))]
use super::{WAVEFRONT_SHADER_SRC, kernel_patch::KernelPatch, scene_buffers::WavefrontRayBuffers};

/// The material, scene and output inputs shared by `build_bind_group_with_tables` and its dispatch
/// callers (`encode_and_dispatch_with_tables`).
///
/// A struct only to stay under clippy's `too_many_arguments` limit. `total_tuples` stays a separate
/// parameter of the dispatch functions: it sets the workgroup count and can be smaller than
/// `outputs.capacity` for a partial chunk.
#[cfg(any(test, feature = "gpu-self-test"))]
pub struct TransportDispatchArgs<'a> {
    pub(crate) ctx: &'a GpuContext,
    pub(crate) pipeline: &'a wgpu::ComputePipeline,
    pub(crate) camera_params: &'a GpuCameraParams,
    pub(crate) params: &'a GpuTransportParams,
    pub(crate) material: &'a GpuGemMaterial,
    pub(crate) planes: &'a [GpuFacetPlane],
    pub(crate) facet_finishes: &'a [u32],
    pub(crate) outputs: &'a TransportOutputs,
    /// Bindings 10-14 (`texels`, `dims`, `dist_func`, `dist_cdf`, `dist_dims`) are always
    /// bound, even for a non-HDR dispatch (pass [`HdrEnvGpuData::dummy`]), because the
    /// megakernel's bind group layout always includes them.
    pub(crate) hdr_env: &'a HdrEnvGpuData,
    /// Optional tray buffer (the spectral tray map and the mirror words), present only for the
    /// tray variant.
    pub(crate) tray_shadow: Option<&'a wgpu::Buffer>,
}

/// Uploads the scene inputs and binds every buffer, WITHOUT dispatching, with the optics lookup
/// table buffer `tables` bound at `OPTICS_TABLES_BINDING`, for a pipeline built from the table
/// variant (`None` for every other).
///
/// Used by the self-test path (`encode_and_dispatch_with_tables`) only. The production paths
/// (native `GpuFrameRenderer::dispatch_chunk` and the browser's async dispatch) do not call this,
/// since it would re-upload the scene every chunk; [`FrameSceneBuffers`] and
/// [`build_chunk_bind_group`] avoid that. The local upload buffers may be dropped on return:
/// `wgpu` keeps a resource alive while any unfinished submission references it.
#[cfg(any(test, feature = "gpu-self-test"))]
pub fn build_bind_group_with_tables(
    args: &TransportDispatchArgs<'_>,
    tables: Option<&wgpu::Buffer>,
) -> wgpu::BindGroup {
    let camera_buf = compute::upload(
        &args.ctx.device,
        "transport camera",
        std::slice::from_ref(args.camera_params),
        BufferUsages::UNIFORM,
    );
    let params_buf = compute::upload(
        &args.ctx.device,
        "transport params",
        std::slice::from_ref(args.params),
        BufferUsages::UNIFORM,
    );
    let material_buf = compute::upload(
        &args.ctx.device,
        "transport material",
        std::slice::from_ref(args.material),
        BufferUsages::STORAGE,
    );
    let planes_buf = compute::upload(
        &args.ctx.device,
        "transport planes",
        args.planes,
        BufferUsages::STORAGE,
    );
    // A SEPARATE storage buffer, parallel to `planes_buf`, never merged into
    // `GpuFacetPlane` itself -- see `renderer::buffers::facet_finish`'s module doc
    // comment for why.
    let facet_finishes_buf = compute::upload(
        &args.ctx.device,
        "transport facet finishes",
        args.facet_finishes,
        BufferUsages::STORAGE,
    );

    let mut entries = vec![
        (0, &camera_buf),
        (1, &params_buf),
        (2, &material_buf),
        (3, &planes_buf),
        (4, args.outputs.xyz()),
        (5, args.outputs.radiance()),
        (6, args.outputs.lambdas()),
        (7, args.outputs.path_pdf()),
        (8, &facet_finishes_buf),
        (9, args.outputs.compat()),
        (10, &args.hdr_env.texels),
        (11, &args.hdr_env.dims),
        (12, &args.hdr_env.dist_func),
        (13, &args.hdr_env.dist_cdf),
        (14, &args.hdr_env.dist_dims),
        (CIE_TABLES_BINDING, &args.ctx.cie_tables),
    ];
    if let Some(buffer) = tables {
        entries.push((OPTICS_TABLES_BINDING, buffer));
    }
    if let Some(buffer) = args.tray_shadow {
        entries.push((
            crate::optics::raytracer::environment::tray_shadow::TRAY_SHADOW_BINDING,
            buffer,
        ));
    }
    compute::bind_buffers(
        &args.ctx.device,
        "transport bind group",
        args.pipeline,
        &entries,
    )
}

/// Like `build_bind_group_with_tables`, for [`super::GpuFrameRenderer::dispatch_chunk`]'s pipelined path.
///
/// The four scene buffers and `params_buf` are persistent (see [`FrameSceneBuffers`] and
/// [`super::GpuFrameRenderer::params_buffers`]) and already written by the caller, so this
/// function only builds the bind group.
///
/// `planes_len` is the current scene's plane count, which can be smaller than the allocated
/// capacity of `frame_buffers.planes`. `planes` and `facet_finishes` therefore bind an explicit
/// byte range via [`compute::bind_buffers_sized`]. Otherwise `arrayLength(&planes)` in the
/// shader would see the stale larger size.
///
/// `tables` is the optics lookup table buffer, bound at `OPTICS_TABLES_BINDING` for a pipeline
/// built from the table variant (`None` for the shipped kernel, whose bind group is then exactly
/// the fifteen scene and output bindings). `shadow` is the Stone Shadow lookup buffer, bound at
/// `TRAY_SHADOW_BINDING` for a pipeline built from the tray variant (`None` otherwise). A Tray
/// Reflection without a shadow binds the same buffer, header words only. Both optional buffers
/// travel as one `(tables, shadow)` tuple.
pub fn build_chunk_bind_group(
    ctx: &GpuContext,
    pipeline: &wgpu::ComputePipeline,
    frame_buffers: &FrameSceneBuffers,
    params_buf: &wgpu::Buffer,
    planes_len: usize,
    outputs: &TransportOutputs,
    (tables, shadow): (Option<&wgpu::Buffer>, Option<&wgpu::Buffer>),
) -> wgpu::BindGroup {
    let planes_bytes = (planes_len * size_of::<GpuFacetPlane>()) as wgpu::BufferAddress;
    let finishes_bytes = (planes_len * size_of::<u32>()) as wgpu::BufferAddress;
    let mut entries = vec![
        (0, &frame_buffers.camera, None),
        (1, params_buf, None),
        (2, &frame_buffers.material, None),
        (3, &frame_buffers.planes, Some(planes_bytes)),
        (4, outputs.xyz(), None),
        (5, outputs.radiance(), None),
        (6, outputs.lambdas(), None),
        (7, outputs.path_pdf(), None),
        (8, &frame_buffers.facet_finishes, Some(finishes_bytes)),
        (9, outputs.compat(), None),
        (10, &frame_buffers.hdr_env.texels, None),
        (11, &frame_buffers.hdr_env.dims, None),
        (12, &frame_buffers.hdr_env.dist_func, None),
        (13, &frame_buffers.hdr_env.dist_cdf, None),
        (14, &frame_buffers.hdr_env.dist_dims, None),
        (CIE_TABLES_BINDING, &frame_buffers.cie_tables, None),
    ];
    if let Some(table_buffer) = tables {
        entries.push((OPTICS_TABLES_BINDING, table_buffer, None));
    }
    if let Some(buffer) = shadow {
        entries.push((
            crate::optics::raytracer::environment::tray_shadow::TRAY_SHADOW_BINDING,
            buffer,
            None,
        ));
    }
    compute::bind_buffers_sized(
        &ctx.device,
        "transport bind group (pipelined production)",
        pipeline,
        &entries,
    )
}

/// The seven `wavefront_transport.wgsl` entry points. See
/// [`super::GpuFrameRenderer::dispatch_chunk_wavefront`] for how they are driven.
#[cfg(not(target_arch = "wasm32"))]
pub struct WavefrontPipelines {
    pub(super) generate: wgpu::ComputePipeline,
    pub(super) bounce: wgpu::ComputePipeline,
    pub(super) compact_scan: wgpu::ComputePipeline,
    pub(super) compact_offsets: wgpu::ComputePipeline,
    pub(super) compact_scatter: wgpu::ComputePipeline,
    pub(super) round_advance: wgpu::ComputePipeline,
    pub(super) finalize_survivors: wgpu::ComputePipeline,
}

#[cfg(not(target_arch = "wasm32"))]
impl WavefrontPipelines {
    pub(super) fn new(device: &wgpu::Device, class: u32, patch: KernelPatch) -> Self {
        let constants = super::material_class::pipeline_constants(class);
        let source = patch.apply(WAVEFRONT_SHADER_SRC);
        let pipeline = |entry| {
            compute::create_compute_pipeline_with_constants(
                device, entry, &source, entry, &constants,
            )
        };
        Self {
            generate: pipeline("wavefront_generate"),
            bounce: pipeline("wavefront_bounce"),
            compact_scan: pipeline("wavefront_compact_scan"),
            compact_offsets: pipeline("wavefront_compact_offsets"),
            compact_scatter: pipeline("wavefront_compact_scatter"),
            round_advance: pipeline("wavefront_round_advance"),
            finalize_survivors: pipeline("wavefront_finalize_survivors"),
        }
    }
}

/// Bytes per tuple of the longest wavefront binding, the 8-channel Stokes vector.
#[cfg(not(target_arch = "wasm32"))]
pub const WAVEFRONT_STOKES_BYTES_PER_TUPLE: usize = 8 * 16;

/// Maximum whole pixels whose samples fit one wavefront storage binding.
#[must_use]
#[cfg(all(test, not(target_arch = "wasm32")))]
pub fn wavefront_pixel_cap(max_binding_bytes: usize, spp: u32, byte_budget_pixels: usize) -> usize {
    storage_pixel_cap(
        max_binding_bytes,
        WAVEFRONT_STOKES_BYTES_PER_TUPLE,
        spp,
        byte_budget_pixels,
    )
}

pub(super) fn storage_pixel_cap(
    max_binding_bytes: usize,
    tuple_bytes: usize,
    spp: u32,
    budget_pixels: usize,
) -> usize {
    if spp == 0 {
        return budget_pixels;
    }
    budget_pixels.min(max_binding_bytes / tuple_bytes / spp as usize)
}

/// Bytes per pixel of the widest reduced output of a chunk (a live pass: the sum, the
/// half-buffer and the lost-light values).
const CHUNK_OUTPUT_PIXEL_BYTES: u64 =
    ((6 + crate::renderer::gpu::lost_light::VALUES_PER_PIXEL) * size_of::<f32>()) as u64;

/// `budget_pixels` cut to what one binding of reduced output holds. A chunk of one sample per
/// pixel needs more bytes per pixel there than per tuple, so the tuple cap alone does not cover it.
pub(super) fn pixel_output_cap(limits: &wgpu::Limits, budget_pixels: usize) -> usize {
    let bytes = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size);
    let fit = usize::try_from(bytes / CHUNK_OUTPUT_PIXEL_BYTES).unwrap_or(usize::MAX);
    budget_pixels.min(fit.max(1))
}

/// Plans whole-pixel chunks before reserving buffers. All bindings of the selected engine
/// fit when its widest per-tuple binding fits; the dispatch and copy counters also need room.
pub(super) fn transport_pixel_cap(
    limits: &wgpu::Limits,
    tuple_bytes: usize,
    spp: u32,
    budget_pixels: usize,
) -> Result<usize, crate::renderer::gpu_backend::GpuSceneDecline> {
    use crate::renderer::gpu_backend::GpuSceneDecline;

    if budget_pixels == 0 || spp == 0 {
        return Ok(budget_pixels);
    }
    let groups = u64::from(limits.max_compute_workgroups_per_dimension)
        .min(super::MAX_WORKGROUPS_PER_DIMENSION as u64);
    let dispatch_tuples = groups * super::WORKGROUP_SIZE as u64;
    let dispatch_pixels = usize::try_from(dispatch_tuples / u64::from(spp))
        .expect("one dispatch fits the host word size");
    if dispatch_pixels == 0 {
        return Err(GpuSceneDecline::SampleCount);
    }
    let bytes = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size)
        .min(isize::MAX as u64);
    let binding = usize::try_from(bytes).expect("buffer size is addressable");
    let pixels = storage_pixel_cap(
        binding,
        tuple_bytes,
        spp,
        budget_pixels.min(dispatch_pixels),
    );
    if pixels == 0 {
        return Err(GpuSceneDecline::SampleBinding);
    }
    Ok(pixels)
}

/// Fails when the cap forgets the 40 bytes per pixel of a live chunk (the tuple cap alone
/// lets 4.19 million pixels through at the baseline binding, 168 MB of reduced output).
#[cfg(test)]
#[test]
fn the_pixel_cap_keeps_a_chunk_output_within_one_binding() {
    let limits = |binding: u64| wgpu::Limits {
        max_storage_buffer_binding_size: binding,
        max_buffer_size: binding,
        ..wgpu::Limits::default()
    };
    let dispatch_pixels = 65_535 * 64;
    let baseline = pixel_output_cap(&limits(128 << 20), dispatch_pixels);
    assert_eq!(baseline, 3_355_443);
    assert!(baseline * 40 <= 128 << 20);
    assert_eq!(
        pixel_output_cap(&limits(160 << 20), dispatch_pixels),
        dispatch_pixels,
        "a larger binding does not shrink a chunk"
    );
    assert_eq!(pixel_output_cap(&limits(128 << 20), 100), 100);
    assert_eq!(pixel_output_cap(&limits(8), 100), 1, "never an empty chunk");
}

#[cfg(test)]
#[test]
fn transport_pixel_capacity_matches_exact_binding_and_dispatch_limits() {
    use crate::renderer::gpu_backend::GpuSceneDecline;

    for tuple_bytes in [12usize, 128] {
        for spp in [1u32, 63, 64, 65, 1_048_576, 1_048_577] {
            let allocation = tuple_bytes as u64 * u64::from(spp);
            for (binding, buffer, groups) in [
                (allocation - 1, allocation + 1, 65_535),
                (allocation, allocation + 1, 65_535),
                (allocation + 1, allocation, 65_535),
                (allocation + 1, allocation - 1, 65_535),
                (allocation + 1, allocation + 1, 1),
                (128 * 1_048_576, 128 * 1_048_576, 65_535),
            ] {
                let limits = wgpu::Limits {
                    max_storage_buffer_binding_size: binding,
                    max_buffer_size: buffer,
                    max_compute_workgroups_per_dimension: groups,
                    ..wgpu::Limits::default()
                };
                let expected = if u128::from(spp) > u128::from(groups) * 64 {
                    Err(GpuSceneDecline::SampleCount)
                } else {
                    let bytes = u128::from(binding).min(u128::from(buffer));
                    let samples = u128::from(spp);
                    let pixels = (bytes / (tuple_bytes as u128 * samples))
                        .min(u128::from(groups) * 64 / samples)
                        .min(3);
                    if pixels == 0 {
                        Err(GpuSceneDecline::SampleBinding)
                    } else {
                        Ok(pixels as usize)
                    }
                };
                assert_eq!(transport_pixel_cap(&limits, tuple_bytes, spp, 3), expected);
            }
        }
    }
}

/// Deterministic exclusive prefix sum over `counts` (one entry per compaction
/// workgroup), plus the total. The host-side reference of `wavefront_compact_offsets`
/// (`wavefront_transport.wgsl`): the host-synced round loop of the tests uses it, the production
/// loop sums on the device.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub fn exclusive_prefix_sum(counts: &[u32]) -> (Vec<u32>, u32) {
    let mut offsets = Vec::with_capacity(counts.len());
    let mut running = 0u32;
    for &c in counts {
        offsets.push(running);
        running += c;
    }
    (offsets, running)
}

/// `wavefront_generate`'s binding list -- see `wavefront_transport.wgsl`'s own module
/// doc comment for why this entry point reaches `camera`/`params` (binding 0/1, camera
/// ray generation) but none of the other shared scene bindings.
#[cfg(not(target_arch = "wasm32"))]
pub const fn wavefront_generate_bindings<'a>(
    camera: &'a wgpu::Buffer,
    params_buf: &'a wgpu::Buffer,
    wf_params_buf: &'a wgpu::Buffer,
    rays: &'a WavefrontRayBuffers,
) -> [(u32, &'a wgpu::Buffer); 19] {
    [
        (0, camera),
        (1, params_buf),
        (15, wf_params_buf),
        (16, &rays.origin),
        (17, &rays.dir),
        (18, &rays.k),
        (19, &rays.prev_plane_normal),
        (20, &rays.flags),
        (21, &rays.stokes),
        (22, &rays.radiance),
        (23, &rays.path_pdf),
        (24, &rays.split_radiance),
        (25, &rays.compat),
        (26, &rays.pending_light_mis),
        (27, &rays.lambdas),
        (28, &rays.seed),
        (29, &rays.active_in),
        (34, &rays.pending_light_mis_dir),
        (35, &rays.nee_xyz),
    ]
}

/// The six bind groups every bounce round (plus the final survivors pass) dispatches
/// through, built ONCE per chunk since the buffers they reference never change across
/// rounds -- see [`super::GpuFrameRenderer::run_wavefront_rounds`]'s own comment on
/// why `active_ray_indices`/`active_ray_indices_next` are copied between rounds instead of
/// the bind groups being rebuilt.
#[cfg(not(target_arch = "wasm32"))]
pub struct WavefrontRoundBindGroups {
    pub(super) bounce: wgpu::BindGroup,
    pub(super) compact_scan: wgpu::BindGroup,
    pub(super) compact_offsets: wgpu::BindGroup,
    pub(super) compact_scatter: wgpu::BindGroup,
    pub(super) round_advance: wgpu::BindGroup,
    pub(super) finalize: wgpu::BindGroup,
}

/// Builds [`WavefrontRoundBindGroups`] for one chunk.
///
/// Split out of [`super::GpuFrameRenderer::dispatch_chunk_wavefront`] to keep that function
/// under clippy's function-length limit, and split again into one function per bind group.
#[cfg(not(target_arch = "wasm32"))]
pub fn build_wavefront_round_bind_groups(
    sources: WavefrontRoundSources<'_>,
) -> WavefrontRoundBindGroups {
    let WavefrontRoundSources {
        device,
        pipelines,
        params_buf,
        outputs,
        wf_params_buf,
        rays,
        ..
    } = sources;
    WavefrontRoundBindGroups {
        bounce: wavefront_bounce_bind_group(sources),
        compact_scan: wavefront_compact_scan_bind_group(device, pipelines, wf_params_buf, rays),
        compact_offsets: compute::bind_buffers(
            device,
            "wavefront compact offsets bind group",
            &pipelines.compact_offsets,
            &[
                (15, wf_params_buf),
                (32, &rays.block_alive_count),
                (33, &rays.block_offset),
                (36, &rays.indirect),
            ],
        ),
        round_advance: compute::bind_buffers(
            device,
            "wavefront round advance bind group",
            &pipelines.round_advance,
            &[(15, wf_params_buf), (36, &rays.indirect)],
        ),
        compact_scatter: wavefront_compact_scatter_bind_group(
            device,
            pipelines,
            wf_params_buf,
            rays,
        ),
        finalize: wavefront_finalize_bind_group(
            device,
            pipelines,
            params_buf,
            outputs,
            wf_params_buf,
            (rays, &sources.frame_buffers.cie_tables),
        ),
    }
}

/// The buffer sources one chunk's four wavefront bind groups draw from: the device, the
/// pipelines, the scene buffers, the params buffer, the geometry length, the transport outputs,
/// the wavefront params and the ray state.
#[derive(Clone, Copy)]
#[cfg(not(target_arch = "wasm32"))]
pub struct WavefrontRoundSources<'a> {
    pub device: &'a wgpu::Device,
    pub pipelines: &'a WavefrontPipelines,
    pub frame_buffers: &'a FrameSceneBuffers,
    pub params_buf: &'a wgpu::Buffer,
    pub planes_len: usize,
    pub outputs: &'a TransportOutputs,
    pub wf_params_buf: &'a wgpu::Buffer,
    pub rays: &'a WavefrontRayBuffers,
}

/// `wavefront_bounce`'s bind group: everything `transport_bounce_step` and
/// `transport_finalize_ray` can reach, plus this pipeline's per-round state.
///
/// Without `camera` (binding 0): only ray generation reads it, and `wavefront_bounce` takes each
/// ray's observer direction from the ray state. The auto-derived pipeline layout holds exactly
/// the bindings the entry point's call graph reaches, so binding `camera` here fails wgpu
/// validation on every dispatch.
#[cfg(not(target_arch = "wasm32"))]
fn wavefront_bounce_bind_group(sources: WavefrontRoundSources<'_>) -> wgpu::BindGroup {
    let WavefrontRoundSources {
        device,
        pipelines,
        frame_buffers,
        params_buf,
        planes_len,
        outputs,
        wf_params_buf,
        rays,
    } = sources;
    let planes_bytes = (planes_len * size_of::<GpuFacetPlane>()) as wgpu::BufferAddress;
    let finishes_bytes = (planes_len * size_of::<u32>()) as wgpu::BufferAddress;
    compute::bind_buffers_sized(
        device,
        "wavefront bounce bind group",
        &pipelines.bounce,
        &[
            (1, params_buf, None),
            (2, &frame_buffers.material, None),
            (3, &frame_buffers.planes, Some(planes_bytes)),
            (4, outputs.xyz(), None),
            (5, outputs.radiance(), None),
            (6, outputs.lambdas(), None),
            (7, outputs.path_pdf(), None),
            (8, &frame_buffers.facet_finishes, Some(finishes_bytes)),
            (9, outputs.compat(), None),
            (10, &frame_buffers.hdr_env.texels, None),
            (11, &frame_buffers.hdr_env.dims, None),
            (12, &frame_buffers.hdr_env.dist_func, None),
            (13, &frame_buffers.hdr_env.dist_cdf, None),
            (14, &frame_buffers.hdr_env.dist_dims, None),
            (CIE_TABLES_BINDING, &frame_buffers.cie_tables, None),
            (15, wf_params_buf, None),
            (16, &rays.origin, None),
            (17, &rays.dir, None),
            (18, &rays.k, None),
            (19, &rays.prev_plane_normal, None),
            (20, &rays.flags, None),
            (21, &rays.stokes, None),
            (22, &rays.radiance, None),
            (23, &rays.path_pdf, None),
            (24, &rays.split_radiance, None),
            (25, &rays.compat, None),
            (26, &rays.pending_light_mis, None),
            (27, &rays.lambdas, None),
            (28, &rays.seed, None),
            (29, &rays.active_in, None),
            (34, &rays.pending_light_mis_dir, None),
            (35, &rays.nee_xyz, None),
        ],
    )
}

/// `wavefront_compact_scan`'s bind group -- see `wavefront_transport.wgsl`'s own doc
/// comment for why it touches only `ray_flags`/`active_ray_indices` plus its own
/// per-workgroup scratch, none of the scene bindings.
#[cfg(not(target_arch = "wasm32"))]
fn wavefront_compact_scan_bind_group(
    device: &wgpu::Device,
    pipelines: &WavefrontPipelines,
    wf_params_buf: &wgpu::Buffer,
    rays: &WavefrontRayBuffers,
) -> wgpu::BindGroup {
    compute::bind_buffers(
        device,
        "wavefront compact scan bind group",
        &pipelines.compact_scan,
        &[
            (15, wf_params_buf),
            (20, &rays.flags),
            (29, &rays.active_in),
            (31, &rays.local_offset),
            (32, &rays.block_alive_count),
        ],
    )
}

/// `wavefront_compact_scatter`'s bind group -- see `wavefront_compact_scan_bind_group`'s
/// own doc comment.
#[cfg(not(target_arch = "wasm32"))]
fn wavefront_compact_scatter_bind_group(
    device: &wgpu::Device,
    pipelines: &WavefrontPipelines,
    wf_params_buf: &wgpu::Buffer,
    rays: &WavefrontRayBuffers,
) -> wgpu::BindGroup {
    compute::bind_buffers(
        device,
        "wavefront compact scatter bind group",
        &pipelines.compact_scatter,
        &[
            (15, wf_params_buf),
            (20, &rays.flags),
            (29, &rays.active_in),
            (30, &rays.active_out),
            (31, &rays.local_offset),
            (33, &rays.block_offset),
        ],
    )
}

/// `wavefront_finalize_survivors`'s bind group: the params and output buffers that
/// `transport_finalize_ray` writes, plus its per-ray scratch. It binds no scene buffers,
/// because a survivor's physics already ran in `wavefront_bounce`.
///
/// It binds `rays.nee_xyz` (35). This entry point reads a surviving ray's accumulated NEE
/// total, and the implicit pipeline layout `wgpu` derives needs every binding it reaches.
/// `pending_light_mis_dir` (34) is not bound because this entry point never reads it. The final
/// spectral integration reads the CIE observer table, so `cie_tables` is bound at
/// `CIE_TABLES_BINDING`.
#[cfg(not(target_arch = "wasm32"))]
fn wavefront_finalize_bind_group(
    device: &wgpu::Device,
    pipelines: &WavefrontPipelines,
    params_buf: &wgpu::Buffer,
    outputs: &TransportOutputs,
    wf_params_buf: &wgpu::Buffer,
    (rays, cie_tables): (&WavefrontRayBuffers, &wgpu::Buffer),
) -> wgpu::BindGroup {
    compute::bind_buffers(
        device,
        "wavefront finalize survivors bind group",
        &pipelines.finalize_survivors,
        &[
            (1, params_buf),
            (4, outputs.xyz()),
            (5, outputs.radiance()),
            (6, outputs.lambdas()),
            (7, outputs.path_pdf()),
            (9, outputs.compat()),
            (15, wf_params_buf),
            (20, &rays.flags),
            (22, &rays.radiance),
            (23, &rays.path_pdf),
            (24, &rays.split_radiance),
            (25, &rays.compat),
            (27, &rays.lambdas),
            (29, &rays.active_in),
            (35, &rays.nee_xyz),
            (CIE_TABLES_BINDING, cie_tables),
        ],
    )
}
