//! Chunk ray buffers and chunk dispatch execution for the event wavefront renderer.
//!
//! One submission per bounce round, with `write_buffer` before each round to update
//! `EwParams`, then the finalize pass, a reduction and the staging readback.
//!
//! The scene buffers live in [`scene_buffers`], the per-kernel bind tables in [`bindings`].

mod bindings;
#[cfg(test)]
mod census;
mod scene_buffers;

use std::mem::offset_of;

use wgpu::BufferUsages;

#[cfg(test)]
pub(crate) use bindings::kernel_slots;
pub(crate) use bindings::{bind_generate_live, bind_kernel};
pub(crate) use scene_buffers::SceneBuffers;

use crate::{
    diag::{self, Engine, Step, StepGuard, StepKind},
    renderer::{
        buffers::{EwHit, EwParams, EwRayChan, EwRayCore, GpuTransportParams},
        frame_scene::FrameScene,
        gpu::{compute, frame::GpuReduceParams},
    },
};

use super::{
    EwError,
    accumulate::{MAX_WORKGROUPS_PER_DIMENSION, WORKGROUP_SIZE},
    clock::Instant,
    diagnostics::{SampleRange, validate_chunk_samples},
    kernels::EwKernel,
    pipelines::EwPipelines,
    readback::map_read,
};

#[inline]
fn count_u32(count: usize) -> u32 {
    u32::try_from(count).expect("a chunk's pixel and tuple counts fit u32")
}

/// Debug output buffers hold this many elements: the event renderer always runs with
/// `with_debug_buffers_disabled()`, so `transport_finalize_ray` never writes them (and WGSL
/// bounds-checks any stray write). Sizing them per ray would add 128 B/ray for nothing.
const DEBUG_BUFFER_FLOATS: usize = 8;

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
            storage_rw,
        ),
        out_xyz: compute::zeroed_buffer::<f32>(
            device,
            &format!("ew out xyz{suffix}"),
            rays * 3,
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
        pixels * 3,
        BufferUsages::STORAGE | BufferUsages::COPY_SRC,
    );
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(&format!("ew staging buffer{suffix}")),
        size: (pixels * 3 * size_of::<f32>()) as wgpu::BufferAddress,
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
                usage: BufferUsages::INDIRECT | BufferUsages::COPY_DST,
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

/// Records one compute pass dispatching `pipeline` with `bind_group` over `workgroups`.
fn dispatch_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: u32,
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some(label),
        timestamp_writes: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    pass.dispatch_workgroups(workgroups, 1, 1);
}

/// Records one compute pass dispatching `pipeline` with `bind_group` over the workgroup counts at
/// `offset` in `args` (an indirect dispatch).
fn dispatch_pass_indirect(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    (pipeline, bind_group): (&wgpu::ComputePipeline, &wgpu::BindGroup),
    (args, offset): (&wgpu::Buffer, wgpu::BufferAddress),
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some(label),
        timestamp_writes: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    pass.dispatch_workgroups_indirect(args, offset);
}

/// The byte offset of the `ray_meta` of the flag record of `tag` in `ray_core`: the flag records
/// follow the `total_rays` ray records, and the first word of `ray_meta` is the workgroup count.
fn flag_offset(total_rays: usize, tag: u32) -> wgpu::BufferAddress {
    let record = total_rays + usize::try_from(tag).expect("a tag fits usize");
    (record * size_of::<EwRayCore>() + offset_of!(EwRayCore, ray_meta)) as wgpu::BufferAddress
}

/// Writes the flag records of a chunk of `total_rays` rays as a chunk starts: every kernel has no
/// work (`ray_meta` is `(0, 1, 1, 0)`, the words of an indirect dispatch), until generation hands
/// the rays on.
fn write_flag_records(queue: &wgpu::Queue, chunk_buffers: &ChunkRayBuffers, total_rays: usize) {
    let mut record = <EwRayCore as bytemuck::Zeroable>::zeroed();
    record.ray_meta = [0, 1, 1, 0];
    let records = [record; EwKernel::FLAG_RECORDS];
    queue.write_buffer(
        &chunk_buffers.ray_core,
        (total_rays * size_of::<EwRayCore>()) as wgpu::BufferAddress,
        bytemuck::cast_slice(&records),
    );
}

/// Records the dispatch of `kernel` in a bounce round: the count its flag record holds goes to its
/// dispatch slot, the flag is cleared so that it collects the rays handed to the kernel from now
/// on, and the pass runs over that count (the ray workgroups, or none).
///
/// With `direct` set (an adapter without indirect dispatches) the pass runs over that many
/// workgroups whatever the flag says.
fn dispatch_round_kernel(
    encoder: &mut wgpu::CommandEncoder,
    chunk_buffers: &ChunkRayBuffers,
    total_rays: usize,
    kernel: EwKernel,
    (pipeline, bind_group): (&wgpu::ComputePipeline, &wgpu::BindGroup),
    direct: Option<u32>,
) {
    if let Some(workgroups) = direct {
        dispatch_pass(
            encoder,
            kernel.entry_point(),
            pipeline,
            bind_group,
            workgroups,
        );
        return;
    }
    let tag = kernel
        .tag()
        .expect("a bounce kernel takes the rays of a tag");
    let flag = flag_offset(total_rays, tag);
    let slot = wgpu::BufferAddress::from(tag) * DISPATCH_ARGS_BYTES;
    encoder.copy_buffer_to_buffer(
        &chunk_buffers.ray_core,
        flag,
        &chunk_buffers.dispatch_args,
        slot,
        DISPATCH_ARGS_BYTES,
    );
    encoder.clear_buffer(&chunk_buffers.ray_core, flag, Some(4));
    dispatch_pass_indirect(
        encoder,
        kernel.entry_point(),
        (pipeline, bind_group),
        (&chunk_buffers.dispatch_args, slot),
    );
}

/// Uploads one dispatch round's [`EwParams`] into the chunk's uniform.
fn write_ew_params(queue: &wgpu::Queue, chunk_buffers: &ChunkRayBuffers, params: &EwParams) {
    queue.write_buffer(&chunk_buffers.ew_params, 0, bytemuck::bytes_of(params));
}

/// Executes one chunk dispatch and reads back the GPU-reduced per-pixel XYZ floats.
///
/// `kernels` is the scene's kernel list in dispatch order (`needed_kernels_with_surface`), which
/// the caller computes once per call.
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        clippy::future_not_send,
        reason = "wasm is single-threaded: the wgpu handles the future holds are not `Send` there"
    )
)]
#[expect(
    clippy::too_many_arguments,
    reason = "chunk dispatch needs device, queue, pipelines, persistent scene and chunk buffers, and chunk metrics"
)]
pub(crate) async fn execute_chunk(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (pipelines, binds): (&mut EwPipelines, &mut Option<ChunkBinds>),
    scene_buffers: &SceneBuffers,
    chunk_buffers: &ChunkRayBuffers,
    scene: &FrameScene<'_>,
    (material_class, kernels): (u32, &[EwKernel]),
    pixel_offset: usize,
    pixels_this_chunk: usize,
    spp: u32,
    params: &GpuTransportParams,
    (validate_raw_samples, first_of_session): (bool, bool),
) -> Result<Vec<f32>, EwError> {
    let total_rays = pixels_this_chunk * spp as usize;
    if total_rays == 0 {
        return Ok(Vec::new());
    }
    // A single sample slice larger than one dispatch can address (spp above the chunk cap makes
    // `chunk_pixels_for` return one pixel with `spp` rays) or than the buffers hold.
    let max_rays = MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE;
    if total_rays > max_rays || total_rays > chunk_buffers.capacity_rays {
        return Err(EwError::InvalidBufferSize {
            expected: max_rays.min(chunk_buffers.capacity_rays),
            actual: total_rays,
        });
    }

    // Compile every needed pipeline, then take one bind group per kernel (kept while the buffers
    // stay the same). The kernel list is in dispatch order: generate, extend, [scatter,
    // scatter_oriented, nee_hg], surface, [zoned_absorb], arms (the uniaxial entry's transmit
    // half after its reflect half), split, tail, finalize.
    for &kernel in kernels {
        pipelines.ensure(device, kernel, material_class);
    }
    let cached = ensure_binds(
        binds,
        device,
        pipelines,
        (material_class, kernels),
        scene_buffers,
        chunk_buffers,
    );
    // The first dispatch of a session is a breadcrumb step and a tracer event.
    let first_dispatch =
        first_of_session.then(|| (first_step(StepKind::FirstDispatch), Instant::now()));
    dispatch_chunk_rounds(&ChunkRoundContext {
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
    });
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
        )
        .await?;
    }

    // Reduce out_xyz -> pixel_output, copy to staging, read back.
    reduce_to_staging(
        device,
        queue,
        (&*pipelines, &cached.reduce),
        chunk_buffers,
        pixels_this_chunk,
        spp,
    );
    let first_readback =
        first_of_session.then(|| (first_step(StepKind::FirstReadback), Instant::now()));
    let result = map_read(device, queue, &chunk_buffers.staging, pixels_this_chunk * 3).await;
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
/// than `chunk_buffers` holds.
#[expect(
    clippy::too_many_arguments,
    reason = "execute_chunk's parameter list minus the readback inputs, plus the live generate kernel"
)]
pub(crate) fn dispatch_chunk_live(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (pipelines, binds): (&mut EwPipelines, &mut Option<ChunkBinds>),
    (scene_buffers, chunk_buffers): (&SceneBuffers, &ChunkRayBuffers),
    scene: &FrameScene<'_>,
    (material_class, kernels): (u32, &[EwKernel]),
    params: &GpuTransportParams,
    total_rays: usize,
    live_generate: (&wgpu::ComputePipeline, &wgpu::BindGroup),
) -> Result<(), EwError> {
    if total_rays == 0 {
        return Ok(());
    }
    let max_rays = MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE;
    if total_rays > max_rays || total_rays > chunk_buffers.capacity_rays {
        return Err(EwError::InvalidBufferSize {
            expected: max_rays.min(chunk_buffers.capacity_rays),
            actual: total_rays,
        });
    }
    for &kernel in kernels {
        pipelines.ensure(device, kernel, material_class);
    }
    let cached = ensure_binds(
        binds,
        device,
        pipelines,
        (material_class, kernels),
        scene_buffers,
        chunk_buffers,
    );
    dispatch_chunk_rounds(&ChunkRoundContext {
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
    });
    Ok(())
}

/// State shared by generation, bounce rounds, and survivor finalization.
struct ChunkRoundContext<'a, 'scene> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    pipelines: &'a EwPipelines,
    scene_buffers: &'a SceneBuffers,
    chunk_buffers: &'a ChunkRayBuffers,
    scene: &'a FrameScene<'scene>,
    material_class: u32,
    params: &'a GpuTransportParams,
    total_rays: usize,
    binds: &'a [(EwKernel, wgpu::BindGroup)],
    /// The pipeline and bind group generation dispatches instead of the table's `Generate`
    /// entry: the live variant of an adaptive pass. `None` for an ordinary chunk.
    live_generate: Option<(&'a wgpu::ComputePipeline, &'a wgpu::BindGroup)>,
}

/// Submits generate, each bounce round, and survivor finalization in that order.
fn dispatch_chunk_rounds(context: &ChunkRoundContext<'_, '_>) {
    // A recording census (test builds) runs the rounds itself, one kernel per submission.
    #[cfg(test)]
    {
        if census::recording() {
            census::dispatch_rounds(context);
            return;
        }
    }
    let ChunkRoundContext {
        device,
        queue,
        pipelines,
        scene_buffers,
        chunk_buffers,
        scene,
        material_class,
        params,
        total_rays,
        binds,
        live_generate,
    } = *context;
    let ray_workgroups = count_u32(total_rays).div_ceil(64);
    let has_scatter = scene.material.scatters();
    let bind_of = |kernel: EwKernel| -> &wgpu::BindGroup {
        &binds
            .iter()
            .find(|(k, _)| *k == kernel)
            .expect("kernel is in the needed list")
            .1
    };
    let ew_params = |bounce: u32, finalize_all: u32| EwParams {
        chunk_rays: count_u32(total_rays),
        bounce,
        finalize_all,
        has_scatter: u32::from(has_scatter),
        pad0: 0,
        pad1: 0,
        pad2: 0,
        pad3: 0,
    };

    // 2. Upload per-chunk transport params and the empty flag records, and dispatch ew_generate
    // (bounce = 0), which hands every ray to the extend kernel.
    queue.write_buffer(&scene_buffers.params, 0, bytemuck::bytes_of(params));
    write_ew_params(queue, chunk_buffers, &ew_params(0, 0));
    write_flag_records(queue, chunk_buffers, total_rays);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ew_generate encoder"),
    });
    let (generate_pipeline, generate_bind) = live_generate.unwrap_or_else(|| {
        (
            pipelines.get(EwKernel::Generate, material_class),
            bind_of(EwKernel::Generate),
        )
    });
    dispatch_pass(
        &mut encoder,
        "ew_generate pass",
        generate_pipeline,
        generate_bind,
        ray_workgroups,
    );
    queue.submit(Some(encoder.finish()));

    // 3. Bounce loop: every kernel after Generate, in list order, once per round, over the
    // workgroups its flag record counts (none when no ray waits for it). An adapter without
    // indirect dispatches runs every kernel over every ray slot.
    let direct = (!pipelines.indirect_dispatch()).then_some(ray_workgroups);
    for bounce in 0..scene.max_bounces {
        write_ew_params(queue, chunk_buffers, &ew_params(bounce, 0));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ew bounce round encoder"),
        });
        for (kernel, bind_group) in binds.iter().skip(1) {
            dispatch_round_kernel(
                &mut encoder,
                chunk_buffers,
                total_rays,
                *kernel,
                (pipelines.get(*kernel, material_class), bind_group),
                direct,
            );
        }
        queue.submit(Some(encoder.finish()));
    }

    // 4. Post-loop: finalize survivors (finalize_all = 1).
    write_ew_params(queue, chunk_buffers, &ew_params(scene.max_bounces, 1));
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ew finalize survivors encoder"),
    });
    dispatch_pass(
        &mut encoder,
        "ew finalize survivors pass",
        pipelines.get(EwKernel::Finalize, material_class),
        bind_of(EwKernel::Finalize),
        ray_workgroups,
    );
    queue.submit(Some(encoder.finish()));
}

/// Reduces `out_xyz` into `pixel_output` and copies the result into the staging buffer.
fn reduce_to_staging(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (pipelines, bg_reduce): (&EwPipelines, &wgpu::BindGroup),
    chunk_buffers: &ChunkRayBuffers,
    pixels_this_chunk: usize,
    spp: u32,
) {
    let reduce_workgroups = count_u32(pixels_this_chunk).div_ceil(64);
    queue.write_buffer(
        &chunk_buffers.reduce_params,
        0,
        bytemuck::bytes_of(&GpuReduceParams {
            num_pixels: count_u32(pixels_this_chunk),
            num_samples: spp,
            _pad0: 0,
            _pad1: 0,
        }),
    );

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ew reduce and copy encoder"),
    });
    dispatch_pass(
        &mut encoder,
        "ew reduce pass",
        pipelines.reduce_pipeline(),
        bg_reduce,
        reduce_workgroups,
    );

    let copy_bytes = (pixels_this_chunk * 3 * size_of::<f32>()) as wgpu::BufferAddress;
    encoder.copy_buffer_to_buffer(
        &chunk_buffers.pixel_output,
        0,
        &chunk_buffers.staging,
        0,
        copy_bytes,
    );
    queue.submit(Some(encoder.finish()));
}

/// The binding sizes of the two unsized scene arrays, in bytes: `planes` holds the planes and
/// the packed tool records (`packed_len` entries of one `GpuFacetPlane`), `facet_finishes` one
/// `u32` per entry. The shader's `arrayLength(&planes)` is derived from the first, so it must
/// follow the current scene, never a buffer's grown capacity.
pub(super) const fn scene_binding_bytes(
    packed_len: usize,
) -> (wgpu::BufferAddress, wgpu::BufferAddress) {
    (
        (packed_len * size_of::<crate::geometry::GpuFacetPlane>()) as wgpu::BufferAddress,
        (packed_len * size_of::<u32>()) as wgpu::BufferAddress,
    )
}

/// What a set of bind groups was built from; another key means they are built again.
#[derive(PartialEq)]
struct BindKey {
    /// The material class the pipelines of the kernels were compiled for.
    material_class: u32,
    /// The kernel list, in dispatch order.
    kernels: Vec<EwKernel>,
    /// The entry count of the `planes` and `facet_finishes` bindings.
    planes_len: usize,
    /// Every buffer a kernel or the reduction binds, in a fixed order.
    buffers: Vec<wgpu::Buffer>,
}

/// The bind groups of one kernel list and the reduction, kept across chunks and calls.
pub(crate) struct ChunkBinds {
    /// What the groups below were built from.
    key: BindKey,
    /// One bind group per kernel, in dispatch order.
    kernels: Vec<(EwKernel, wgpu::BindGroup)>,
    /// The bind group of the reduction.
    reduce: wgpu::BindGroup,
}

/// The key of the bind groups of `kernels` over the given scene and chunk buffers.
fn bind_key(
    kernels: &[EwKernel],
    material_class: u32,
    scene: &SceneBuffers,
    chunk: &ChunkRayBuffers,
) -> BindKey {
    let mut buffers = vec![
        scene.camera.clone(),
        scene.params.clone(),
        scene.material.clone(),
        scene.planes.clone(),
        scene.facet_finishes.clone(),
        scene.hdr_env.texels.clone(),
        scene.hdr_env.dims.clone(),
        scene.hdr_env.dist_func.clone(),
        scene.hdr_env.dist_cdf.clone(),
        scene.hdr_env.dist_dims.clone(),
        chunk.ew_params.clone(),
        chunk.ray_core.clone(),
        chunk.ray_chan.clone(),
        chunk.ray_hit.clone(),
        chunk.out_xyz.clone(),
        chunk.out_radiance.clone(),
        chunk.out_lambdas.clone(),
        chunk.out_path_pdf.clone(),
        chunk.out_compat.clone(),
        chunk.reduce_params.clone(),
        chunk.pixel_output.clone(),
    ];
    buffers.extend(scene.optics_tables.buffer().cloned());
    BindKey {
        material_class,
        kernels: kernels.to_vec(),
        planes_len: scene.planes_len,
        buffers,
    }
}

/// The bind group of the reduction of `out_xyz` into `pixel_output`.
fn bind_reduce(
    device: &wgpu::Device,
    pipelines: &EwPipelines,
    chunk_buffers: &ChunkRayBuffers,
) -> wgpu::BindGroup {
    compute::bind_buffers(
        device,
        "ew reduce bind group",
        pipelines.reduce_pipeline(),
        &[
            (0, &chunk_buffers.reduce_params),
            (1, &chunk_buffers.out_xyz),
            (2, &chunk_buffers.pixel_output),
        ],
    )
}

/// The cached bind groups of `kernels` and the reduction, built again when what they were built
/// from changed. Every pipeline of `kernels` must exist (`EwPipelines::ensure`).
fn ensure_binds<'c>(
    cache: &'c mut Option<ChunkBinds>,
    device: &wgpu::Device,
    pipelines: &EwPipelines,
    (material_class, kernels): (u32, &[EwKernel]),
    scene_buffers: &SceneBuffers,
    chunk_buffers: &ChunkRayBuffers,
) -> &'c ChunkBinds {
    let key = bind_key(kernels, material_class, scene_buffers, chunk_buffers);
    if cache.as_ref().is_none_or(|cached| cached.key != key) {
        *cache = Some(ChunkBinds {
            kernels: build_binds(
                device,
                pipelines,
                kernels,
                material_class,
                scene_buffers,
                chunk_buffers,
            ),
            reduce: bind_reduce(device, pipelines, chunk_buffers),
            key,
        });
    }
    cache.as_ref().expect("the bind groups were just built")
}

/// One bind group per kernel of `kernels`, in the same order.
fn build_binds(
    device: &wgpu::Device,
    pipelines: &EwPipelines,
    kernels: &[EwKernel],
    material_class: u32,
    scene_buffers: &SceneBuffers,
    chunk_buffers: &ChunkRayBuffers,
) -> Vec<(EwKernel, wgpu::BindGroup)> {
    let sizes = scene_binding_bytes(scene_buffers.planes_len);
    kernels
        .iter()
        .map(|&kernel| {
            let bind_group = bind_kernel(
                device,
                pipelines.get(kernel, material_class),
                kernel,
                scene_buffers,
                chunk_buffers,
                sizes,
                material_class,
            );
            (kernel, bind_group)
        })
        .collect()
}
