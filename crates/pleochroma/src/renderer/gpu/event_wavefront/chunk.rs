//! Chunk ray buffers and chunk dispatch execution for the event wavefront renderer.
//!
//! One submission per bounce round, with `write_buffer` before each round to update
//! `EwParams`, then the finalize pass, a reduction and the staging readback.
//!
//! The scene buffers live in [`scene_buffers`], the per-kernel bind tables in [`bindings`], the
//! dispatch rounds of a chunk in `rounds`.

mod bindings;
mod binds;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod census;
mod rounds;
mod scene_buffers;

use wgpu::BufferUsages;

#[cfg(test)]
pub(crate) use bindings::kernel_slots;
pub(crate) use bindings::{bind_generate_live, bind_kernel};
pub(crate) use binds::ChunkBinds;
use binds::ensure_binds;
use rounds::{ChunkRoundContext, dispatch_chunk_rounds, dispatch_pass};
pub(crate) use scene_buffers::SceneBuffers;

use crate::{
    diag::{self, Engine, Step, StepGuard, StepKind},
    renderer::{
        buffers::{EwHit, EwParams, EwRayChan, EwRayCore, GpuTransportParams},
        frame_scene::FrameScene,
        gpu::{
            GpuContext, compute,
            frame::GpuReduceParams,
            lost_light::{VALUES_PER_PIXEL, VALUES_PER_TUPLE},
        },
    },
};

use super::{
    EwError,
    accumulate::{Cancellation, MAX_WORKGROUPS_PER_DIMENSION, WORKGROUP_SIZE},
    clock::{Instant, ReadDeadline},
    diagnostics::{SampleRange, validate_chunk_samples},
    kernels::EwKernel,
    pipelines::EwPipelines,
    readback::map_read_cancellable,
};

#[inline]
fn count_u32(count: usize) -> u32 {
    u32::try_from(count).expect("a chunk's pixel and tuple counts fit u32")
}

/// Debug output buffers hold this many elements: the event renderer always runs with
/// `with_debug_buffers_disabled()`, so `transport_finalize_ray` never writes them (and WGSL
/// bounds-checks any stray write). Sizing them per ray would add 128 B/ray for nothing.
const DEBUG_BUFFER_FLOATS: usize = 8;

/// Floats per pixel of an ordinary chunk's reduced output: the XYZ sums of all pixels, then the
/// lost-light values of all pixels (`renderer::gpu::lost_light`).
pub(super) const PIXEL_OUTPUT_FLOATS: usize = 3 + VALUES_PER_PIXEL;

/// The size of one indirect dispatch slot in bytes: three `u32` workgroup counts.
const DISPATCH_ARGS_BYTES: wgpu::BufferAddress = 12;

/// Chunk ray buffers, reused and grown across chunks.
pub struct ChunkRayBuffers {
    pub ew_params: wgpu::Buffer,
    /// The ray records of the chunk, followed by [`EwKernel::FLAG_RECORDS`] flag records (see
    /// `dispatch_chunk_rounds`).
    pub ray_core: wgpu::Buffer,
    pub ray_chan: wgpu::Buffer,
    pub ray_hit: wgpu::Buffer,
    pub out_xyz: wgpu::Buffer,
    /// One indirect dispatch slot per tag value: the workgroup counts a bounce round dispatches
    /// each kernel with.
    pub dispatch_args: wgpu::Buffer,
    pub out_radiance: wgpu::Buffer,
    pub out_lambdas: wgpu::Buffer,
    pub out_path_pdf: wgpu::Buffer,
    pub out_compat: wgpu::Buffer,
    pub pixel_output: wgpu::Buffer,
    pub staging: wgpu::Buffer,
    pub reduce_params: wgpu::Buffer,
    pub capacity_rays: usize,
    pub capacity_pixels: usize,
    /// The bounce-round passes recorded over these buffers (tests only).
    #[cfg(test)]
    pub(super) passes: rounds::PassCounts,
}

/// The per-ray storage buffers, which grow together.
struct RayStorage {
    ray_core: wgpu::Buffer,
    ray_chan: wgpu::Buffer,
    ray_hit: wgpu::Buffer,
    out_xyz: wgpu::Buffer,
}

fn alloc_ray_storage(device: &wgpu::Device, rays: usize, suffix: &str) -> RayStorage {
    let storage_rw = BufferUsages::STORAGE | BufferUsages::COPY_DST;
    RayStorage {
        // The rays, then the flag records; the flags are copied out to the dispatch arguments (and
        // the census reads the records back).
        ray_core: compute::zeroed_buffer::<EwRayCore>(
            device,
            &format!("ew ray core{suffix}"),
            rays + EwKernel::FLAG_RECORDS,
            storage_rw | BufferUsages::COPY_SRC,
        ),
        ray_chan: compute::zeroed_buffer::<EwRayChan>(
            device,
            &format!("ew ray chan{suffix}"),
            rays,
            storage_rw,
        ),
        ray_hit: compute::zeroed_buffer::<EwHit>(
            device,
            &format!("ew ray hit{suffix}"),
            rays,
            // Test builds read the hit records back.
            storage_rw
                | if cfg!(test) {
                    BufferUsages::COPY_SRC
                } else {
                    BufferUsages::empty()
                },
        ),
        out_xyz: compute::zeroed_buffer::<f32>(
            device,
            &format!("ew out xyz{suffix}"),
            rays * VALUES_PER_TUPLE,
            storage_rw | BufferUsages::COPY_SRC,
        ),
    }
}

fn alloc_pixel_buffers(
    device: &wgpu::Device,
    pixels: usize,
    suffix: &str,
) -> (wgpu::Buffer, wgpu::Buffer) {
    let output = compute::zeroed_buffer::<f32>(
        device,
        &format!("ew pixel output{suffix}"),
        pixels * PIXEL_OUTPUT_FLOATS,
        BufferUsages::STORAGE | BufferUsages::COPY_SRC,
    );
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(&format!("ew staging buffer{suffix}")),
        size: (pixels * PIXEL_OUTPUT_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    (output, staging)
}

impl ChunkRayBuffers {
    /// Allocates chunk ray buffers for `capacity_pixels` pixels and `capacity_rays` rays.
    #[must_use]
    pub fn new(device: &wgpu::Device, capacity_pixels: usize, capacity_rays: usize) -> Self {
        let storage_rw = BufferUsages::STORAGE | BufferUsages::COPY_DST;
        let uniform_usage = BufferUsages::UNIFORM | BufferUsages::COPY_DST;
        let rays = alloc_ray_storage(device, capacity_rays, "");
        let (pixel_output, staging) = alloc_pixel_buffers(device, capacity_pixels, "");

        Self {
            ew_params: compute::zeroed_buffer::<EwParams>(
                device,
                "ew params uniform",
                1,
                uniform_usage,
            ),
            ray_core: rays.ray_core,
            ray_chan: rays.ray_chan,
            ray_hit: rays.ray_hit,
            out_xyz: rays.out_xyz,
            dispatch_args: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ew dispatch args"),
                size: EwKernel::FLAG_RECORDS as wgpu::BufferAddress * DISPATCH_ARGS_BYTES,
                // Test builds read the slots back.
                usage: BufferUsages::INDIRECT
                    | BufferUsages::COPY_DST
                    | if cfg!(test) {
                        BufferUsages::COPY_SRC
                    } else {
                        BufferUsages::empty()
                    },
                mapped_at_creation: false,
            }),
            out_radiance: compute::zeroed_buffer::<f32>(
                device,
                "ew out radiance",
                DEBUG_BUFFER_FLOATS,
                storage_rw,
            ),
            out_lambdas: compute::zeroed_buffer::<f32>(
                device,
                "ew out lambdas",
                DEBUG_BUFFER_FLOATS,
                storage_rw,
            ),
            out_path_pdf: compute::zeroed_buffer::<f32>(
                device,
                "ew out path pdf",
                DEBUG_BUFFER_FLOATS,
                storage_rw,
            ),
            out_compat: compute::zeroed_buffer::<u32>(
                device,
                "ew out compat",
                DEBUG_BUFFER_FLOATS,
                storage_rw,
            ),
            pixel_output,
            staging,
            reduce_params: compute::zeroed_buffer::<GpuReduceParams>(
                device,
                "ew reduce params",
                1,
                uniform_usage,
            ),
            capacity_rays,
            capacity_pixels,
            #[cfg(test)]
            passes: rounds::PassCounts::default(),
        }
    }

    /// Grows chunk ray buffers if the required capacities exceed current allocations.
    pub fn ensure_capacity(
        &mut self,
        device: &wgpu::Device,
        required_pixels: usize,
        required_rays: usize,
    ) {
        if required_rays > self.capacity_rays {
            let rays = alloc_ray_storage(device, required_rays, " (grown)");
            self.ray_core = rays.ray_core;
            self.ray_chan = rays.ray_chan;
            self.ray_hit = rays.ray_hit;
            self.out_xyz = rays.out_xyz;
            self.capacity_rays = required_rays;
        }

        if required_pixels > self.capacity_pixels {
            let (pixel_output, staging) = alloc_pixel_buffers(device, required_pixels, " (grown)");
            self.pixel_output = pixel_output;
            self.staging = staging;
            self.capacity_pixels = required_pixels;
        }
    }
}

/// What one [`execute_chunk`] call traces: the material class and its kernel list, the chunk's
/// pixel range and sample count, the transport parameters, and the two diagnostic flags.
#[derive(Clone, Copy)]
pub(crate) struct ChunkWork<'a> {
    pub(crate) material_class: u32,
    pub(crate) kernels: &'a [EwKernel],
    pub(crate) pixel_offset: usize,
    pub(crate) pixels_this_chunk: usize,
    pub(crate) spp: u32,
    pub(crate) params: &'a GpuTransportParams,
    pub(crate) validate_raw_samples: bool,
    pub(crate) first_of_session: bool,
    pub(super) cancel: Cancellation<'a>,
    /// The deadline of this chunk's readbacks.
    pub(super) deadline: &'a ReadDeadline,
}

/// Rejects a chunk of `total_rays` rays that one dispatch cannot address or that the buffers do
/// not hold.
fn check_ray_capacity(total_rays: usize, chunk_buffers: &ChunkRayBuffers) -> Result<(), EwError> {
    let max_rays = MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE;
    if total_rays > max_rays || total_rays > chunk_buffers.capacity_rays {
        return Err(EwError::InvalidBufferSize {
            expected: max_rays.min(chunk_buffers.capacity_rays),
            actual: total_rays,
        });
    }
    Ok(())
}

/// Executes one chunk dispatch and reads back the GPU-reduced per-pixel floats
/// ([`PIXEL_OUTPUT_FLOATS`] per pixel: all XYZ sums, then all lost-light values).
///
/// `kernels` is the scene's kernel list in dispatch order (`needed_kernels_with_surface`), which
/// the caller computes once per call.
pub(crate) async fn execute_chunk(
    ctx: &GpuContext,
    (pipelines, binds): (&EwPipelines, &mut Option<ChunkBinds>),
    (scene_buffers, chunk_buffers): (&SceneBuffers, &ChunkRayBuffers),
    scene: &FrameScene<'_>,
    work: ChunkWork<'_>,
) -> Result<Vec<f32>, EwError> {
    let (device, queue) = (&ctx.device, &ctx.queue);
    let ChunkWork {
        material_class,
        kernels,
        pixel_offset,
        pixels_this_chunk,
        spp,
        params,
        validate_raw_samples,
        first_of_session,
        cancel,
        deadline,
    } = work;
    let total_rays = pixels_this_chunk * spp as usize;
    if total_rays == 0 {
        return Ok(Vec::new());
    }
    // A single sample slice larger than one dispatch can address (spp above the chunk cap makes
    // `chunk_pixels_for` return one pixel with `spp` rays) or than the buffers hold.
    check_ray_capacity(total_rays, chunk_buffers)?;

    // Bind only kernels prepared and validated by the pass.
    let cached = ensure_binds(
        binds,
        device,
        pipelines,
        (material_class, kernels),
        scene_buffers,
        chunk_buffers,
    )?;
    // The first dispatch of a session is a breadcrumb step and a tracer event.
    let first_dispatch =
        first_of_session.then(|| (first_step(StepKind::FirstDispatch), Instant::now()));
    dispatch_chunk_rounds(&ChunkRoundContext {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        ctx,
        device,
        queue,
        pipelines,
        scene_buffers,
        chunk_buffers,
        scene,
        material_class,
        params,
        total_rays,
        binds: &cached.kernels,
        live_generate: None,
        cancel,
    })?;
    if let Some((_step, started)) = first_dispatch {
        note_first(StepKind::FirstDispatch, started);
    }

    // Diagnostics must inspect finalized per-ray values before reduce_xyz drops
    // nonfinite tuples. The default renderer avoids this extra readback entirely.
    if validate_raw_samples {
        validate_chunk_samples(
            device,
            queue,
            &chunk_buffers.out_xyz,
            total_rays,
            SampleRange {
                pixel_offset,
                sample_offset: params.sample_offset,
                spp,
            },
            deadline,
        )
        .await?;
    }

    // Reduce out_xyz -> pixel_output, copy to staging, read back.
    reduce_to_staging(
        device,
        queue,
        (pipelines, &cached.reduce),
        chunk_buffers,
        pixels_this_chunk,
        spp,
    )?;
    let first_readback =
        first_of_session.then(|| (first_step(StepKind::FirstReadback), Instant::now()));
    let result = map_read_cancellable(
        device,
        queue,
        &chunk_buffers.staging,
        pixels_this_chunk * PIXEL_OUTPUT_FLOATS,
        cancel,
        deadline,
    )
    .await;
    if let Some((_step, started)) = first_readback
        && result.is_ok()
    {
        note_first(StepKind::FirstReadback, started);
    }
    result
}

/// The breadcrumb step of a session's first dispatch or first readback.
fn first_step(kind: StepKind) -> StepGuard {
    diag::enter(&Step {
        kind,
        engine: Some(Engine::PathTraced),
        label: "ew_chunk",
        class: "",
    })
}

/// Writes the tracer event of a session's first dispatch or first readback.
fn note_first(kind: StepKind, started: Instant) {
    let ms = started.elapsed().as_millis();
    if matches!(kind, StepKind::FirstDispatch) {
        tracing::info!(target: diag::TRACER_TARGET, ms, "first dispatch");
    } else {
        tracing::info!(target: diag::TRACER_TARGET, ms, "first readback");
    }
}

/// Dispatches one chunk of an adaptive (live-tile) pass: generation through `live_generate`
/// (the `ew_generate` pipeline and bind group of the live variant, whose rays come from the
/// live pixel list), every bounce round, and survivor finalization -- everything
/// [`execute_chunk`] does except the reduction and the readback, which the live pass does with
/// its own kernel (`reduce_xyz_live.wgsl`).
///
/// The caller reduces `chunk_buffers.out_xyz` afterwards; submissions execute in order, so no
/// wait is needed in between.
///
/// # Errors
///
/// [`EwError::InvalidBufferSize`] if the chunk has more rays than one dispatch addresses or
/// than `chunk_buffers` holds, [`EwError::DeviceLost`] if the queue did not start a submission.
pub(crate) fn dispatch_chunk_live(
    ctx: &GpuContext,
    (pipelines, binds): (&EwPipelines, &mut Option<ChunkBinds>),
    (scene_buffers, chunk_buffers): (&SceneBuffers, &ChunkRayBuffers),
    scene: &FrameScene<'_>,
    work: LiveChunkWork<'_>,
) -> Result<(), EwError> {
    let (device, queue) = (&ctx.device, &ctx.queue);
    let LiveChunkWork {
        material_class,
        kernels,
        params,
        total_rays,
        live_generate,
        cancel,
    } = work;
    if total_rays == 0 {
        return Ok(());
    }
    check_ray_capacity(total_rays, chunk_buffers)?;
    let cached = ensure_binds(
        binds,
        device,
        pipelines,
        (material_class, kernels),
        scene_buffers,
        chunk_buffers,
    )?;
    dispatch_chunk_rounds(&ChunkRoundContext {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        ctx,
        device,
        queue,
        pipelines,
        scene_buffers,
        chunk_buffers,
        scene,
        material_class,
        params,
        total_rays,
        binds: &cached.kernels,
        live_generate: Some(live_generate),
        cancel,
    })
}

/// What one [`dispatch_chunk_live`] call traces: [`execute_chunk`]'s work minus the readback
/// inputs, plus the live generate kernel.
#[derive(Clone, Copy)]
pub(crate) struct LiveChunkWork<'a> {
    pub(crate) material_class: u32,
    pub(crate) kernels: &'a [EwKernel],
    pub(crate) params: &'a GpuTransportParams,
    pub(crate) total_rays: usize,
    pub(crate) live_generate: (&'a wgpu::ComputePipeline, &'a wgpu::BindGroup),
    pub(super) cancel: Cancellation<'a>,
}

/// Reduces `out_xyz` into `pixel_output` and copies the result into the staging buffer.
///
/// # Errors
///
/// [`EwError::DeviceLost`] if the queue did not start the submission: the read-back would hold
/// a buffer nobody filled.
fn reduce_to_staging(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (pipelines, bg_reduce): (&EwPipelines, &wgpu::BindGroup),
    chunk_buffers: &ChunkRayBuffers,
    pixels_this_chunk: usize,
    spp: u32,
) -> Result<(), EwError> {
    let reduce_workgroups = count_u32(pixels_this_chunk).div_ceil(64);
    queue.write_buffer(
        &chunk_buffers.reduce_params,
        0,
        bytemuck::bytes_of(&GpuReduceParams {
            num_pixels: count_u32(pixels_this_chunk),
            num_samples: spp,
            lost_tail: 1,
            _pad1: 0,
        }),
    );

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ew reduce and copy encoder"),
    });
    dispatch_pass(
        &mut encoder,
        "ew reduce pass",
        pipelines.reduce_pipeline()?,
        bg_reduce,
        reduce_workgroups,
    );

    let copy_bytes =
        (pixels_this_chunk * PIXEL_OUTPUT_FLOATS * size_of::<f32>()) as wgpu::BufferAddress;
    encoder.copy_buffer_to_buffer(
        &chunk_buffers.pixel_output,
        0,
        &chunk_buffers.staging,
        0,
        copy_bytes,
    );
    compute::submit_detached(queue, Some(encoder.finish()))?;
    Ok(())
}

/// The binding sizes of the two unsized scene arrays, in bytes: `planes` holds the planes and
/// the packed tool records (`packed_len` entries of one `GpuFacetPlane`), `facet_finishes` one
/// `u32` per entry. The shader's `arrayLength(&planes)` is derived from the first, so it must
/// follow the current scene, never a buffer's grown capacity.
pub(super) const fn scene_binding_bytes(
    packed_len: std::num::NonZeroU32,
) -> (wgpu::BufferAddress, wgpu::BufferAddress) {
    let entries = packed_len.get() as u64;
    (
        entries * size_of::<crate::geometry::GpuFacetPlane>() as u64,
        entries * size_of::<u32>() as u64,
    )
}
