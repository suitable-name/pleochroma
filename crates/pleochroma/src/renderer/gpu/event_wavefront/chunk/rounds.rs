//! The dispatch rounds of one chunk: generation, the bounce rounds with their per-kernel
//! (indirect) dispatches, and survivor finalization.

use std::mem::offset_of;

use crate::renderer::{
    buffers::{EwParams, EwRayCore, GpuTransportParams},
    frame_scene::FrameScene,
    gpu::compute,
};

use super::{
    super::{EwError, accumulate::Cancellation, kernels::EwKernel, pipelines::EwPipelines},
    ChunkRayBuffers, DISPATCH_ARGS_BYTES, SceneBuffers, count_u32,
};

/// How many bounce-round passes were recorded over every ray slot (`direct`) and over the
/// workgroup count of the kernel's flag record (`indirect`) since the chunk buffers were made
/// (tests only).
#[cfg(test)]
#[derive(Debug, Default)]
pub(in crate::renderer::gpu::event_wavefront) struct PassCounts {
    pub(in crate::renderer::gpu::event_wavefront) direct: std::sync::atomic::AtomicU32,
    pub(in crate::renderer::gpu::event_wavefront) indirect: std::sync::atomic::AtomicU32,
    pub(in crate::renderer::gpu::event_wavefront) rounds: std::sync::atomic::AtomicU32,
    pub(in crate::renderer::gpu::event_wavefront) finalizers: std::sync::atomic::AtomicU32,
    pub(in crate::renderer::gpu::event_wavefront) finalizer_bounce: std::sync::atomic::AtomicU32,
    pub(in crate::renderer::gpu::event_wavefront) census_survivors: std::sync::atomic::AtomicU32,
}

/// Both the normal dispatch path and the recording census use the admitted uniform's
/// range and submit the survivor finalizer at its exclusive end.
pub(super) const fn round_schedule(params: &GpuTransportParams) -> (std::ops::Range<u32>, u32) {
    (0..params.max_bounces, params.max_bounces)
}

#[cfg(test)]
pub(super) fn observe_finalization(buffers: &ChunkRayBuffers, bounce: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    buffers.passes.finalizers.fetch_add(1, Relaxed);
    buffers.passes.finalizer_bounce.store(bounce, Relaxed);
}

/// Records one compute pass dispatching `pipeline` with `bind_group` over `workgroups`.
pub(super) fn dispatch_pass(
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

/// The dispatch record starts in the last word of the observer field. Its three words are the
/// atomic workgroup count and the first two words of `ray_meta` (the constant counts y and z).
pub(super) fn flag_offset(total_rays: usize, tag: u32) -> wgpu::BufferAddress {
    let record = total_rays as u64 + u64::from(tag);
    record * size_of::<EwRayCore>() as u64 + offset_of!(EwRayCore, dispatch_workgroups) as u64
}

/// Initializes the dispatch records after the last ray. Every kernel starts with no work
/// (the indirect dispatch words are `[0, 1, 1]`) until generation hands the rays on.
pub(super) fn write_flag_records(
    queue: &wgpu::Queue,
    chunk_buffers: &ChunkRayBuffers,
    total_rays: usize,
) {
    let mut record = <EwRayCore as bytemuck::Zeroable>::zeroed();
    record.ray_meta = [1, 1, 0, 0];
    let records = [record; EwKernel::FLAG_RECORDS];
    queue.write_buffer(
        &chunk_buffers.ray_core,
        total_rays as u64 * size_of::<EwRayCore>() as u64,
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
        #[cfg(test)]
        chunk_buffers
            .passes
            .direct
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
    #[cfg(test)]
    chunk_buffers
        .passes
        .indirect
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Uploads one dispatch round's [`EwParams`] into the chunk's uniform.
pub(super) fn write_ew_params(
    queue: &wgpu::Queue,
    chunk_buffers: &ChunkRayBuffers,
    params: &EwParams,
) {
    queue.write_buffer(&chunk_buffers.ew_params, 0, bytemuck::bytes_of(params));
}

/// State shared by generation, bounce rounds, and survivor finalization.
pub(super) struct ChunkRoundContext<'a, 'scene> {
    /// The context the device and queue belong to; the census reads its ray records through it.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) ctx: &'a crate::renderer::gpu::GpuContext,
    pub(super) device: &'a wgpu::Device,
    pub(super) queue: &'a wgpu::Queue,
    pub(super) pipelines: &'a EwPipelines,
    pub(super) scene_buffers: &'a SceneBuffers,
    pub(super) chunk_buffers: &'a ChunkRayBuffers,
    pub(super) scene: &'a FrameScene<'scene>,
    pub(super) material_class: u32,
    pub(super) params: &'a GpuTransportParams,
    pub(super) total_rays: usize,
    pub(super) binds: &'a [(EwKernel, wgpu::BindGroup)],
    /// The pipeline and bind group generation dispatches instead of the table's `Generate`
    /// entry: the live variant of an adaptive pass. `None` for an ordinary chunk.
    pub(super) live_generate: Option<(&'a wgpu::ComputePipeline, &'a wgpu::BindGroup)>,
    pub(super) cancel: Cancellation<'a>,
}

impl ChunkRoundContext<'_, '_> {
    /// The workgroups that cover every ray slot of the chunk.
    fn ray_workgroups(&self) -> u32 {
        count_u32(self.total_rays).div_ceil(64)
    }

    /// The bind group of `kernel`, which must be in the needed list.
    fn bind_of(&self, kernel: EwKernel) -> &wgpu::BindGroup {
        &self
            .binds
            .iter()
            .find(|(k, _)| *k == kernel)
            .expect("kernel is in the needed list")
            .1
    }

    /// The [`EwParams`] of the round `bounce`; `finalize_all` is `1` for survivor finalization.
    fn ew_params(&self, bounce: u32, finalize_all: u32) -> EwParams {
        EwParams {
            chunk_rays: count_u32(self.total_rays),
            bounce,
            finalize_all,
            has_scatter: u32::from(self.scene.material.scatters()),
            pad0: 0,
            pad1: 0,
            pad2: 0,
            pad3: 0,
        }
    }

    /// Uploads the per-chunk transport params and the empty flag records, and dispatches
    /// `ew_generate` (bounce = 0), which hands every ray to the extend kernel.
    fn submit_generate(&self) -> Result<(), EwError> {
        self.queue.write_buffer(
            &self.scene_buffers.params,
            0,
            bytemuck::bytes_of(self.params),
        );
        write_ew_params(self.queue, self.chunk_buffers, &self.ew_params(0, 0));
        write_flag_records(self.queue, self.chunk_buffers, self.total_rays);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ew_generate encoder"),
            });
        let (generate_pipeline, generate_bind) = match self.live_generate {
            Some(live) => live,
            None => (
                self.pipelines
                    .get(EwKernel::Generate, self.material_class)?,
                self.bind_of(EwKernel::Generate),
            ),
        };
        dispatch_pass(
            &mut encoder,
            "ew_generate pass",
            generate_pipeline,
            generate_bind,
            self.ray_workgroups(),
        );
        compute::submit_detached(self.queue, Some(encoder.finish()))?;
        Ok(())
    }

    /// The bounce loop: every kernel after Generate, in list order, once per round, over the
    /// workgroups its flag record counts (none when no ray waits for it). An adapter without
    /// indirect dispatches runs every kernel over every ray slot.
    fn submit_bounce_rounds(&self, rounds: std::ops::Range<u32>) -> Result<(), EwError> {
        let direct = (!self.pipelines.indirect_dispatch()).then_some(self.ray_workgroups());
        for bounce in rounds {
            self.cancel.before_round(bounce)?;
            write_ew_params(self.queue, self.chunk_buffers, &self.ew_params(bounce, 0));
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("ew bounce round encoder"),
                });
            for (kernel, bind_group) in self.binds.iter().skip(1) {
                dispatch_round_kernel(
                    &mut encoder,
                    self.chunk_buffers,
                    self.total_rays,
                    *kernel,
                    (
                        self.pipelines.get(*kernel, self.material_class)?,
                        bind_group,
                    ),
                    direct,
                );
            }
            compute::submit_detached(self.queue, Some(encoder.finish()))?;
            #[cfg(test)]
            self.chunk_buffers
                .passes
                .rounds
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }

    /// The post-loop: finalizes the survivors (`finalize_all = 1`).
    fn submit_finalize(&self, bounce: u32) -> Result<(), EwError> {
        write_ew_params(self.queue, self.chunk_buffers, &self.ew_params(bounce, 1));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ew finalize survivors encoder"),
            });
        dispatch_pass(
            &mut encoder,
            "ew finalize survivors pass",
            self.pipelines
                .get(EwKernel::Finalize, self.material_class)?,
            self.bind_of(EwKernel::Finalize),
            self.ray_workgroups(),
        );
        compute::submit_detached(self.queue, Some(encoder.finish()))?;
        #[cfg(test)]
        observe_finalization(self.chunk_buffers, bounce);
        Ok(())
    }
}

/// Submits generate, each bounce round, and survivor finalization in that order.
///
/// # Errors
///
/// [`EwError::DeviceLost`] if the queue did not start a submission.
pub(super) fn dispatch_chunk_rounds(context: &ChunkRoundContext<'_, '_>) -> Result<(), EwError> {
    context.cancel.check()?;
    // A recording native census runs the rounds itself, one kernel per submission.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    if super::census::recording() {
        return super::census::dispatch_rounds(context);
    }
    let (rounds, finalizer) = round_schedule(context.params);
    context.submit_generate()?;
    context.submit_bounce_rounds(rounds)?;
    context.cancel.check()?;
    context.submit_finalize(finalizer)
}

#[cfg(test)]
#[test]
fn mock_encoder_records_each_round_and_the_exclusive_end() {
    use crate::{
        optics::raytracer::MAX_TRACER_BOUNCES, renderer::scene_admission::effective_bounces,
    };

    for requested in [0, 1, MAX_TRACER_BOUNCES, MAX_TRACER_BOUNCES + 1, u32::MAX] {
        let mut params: GpuTransportParams = bytemuck::Zeroable::zeroed();
        params.sky_axis = GpuTransportParams::TABLE_UP_SKY_AXIS;
        assert_eq!(
            bytemuck::bytes_of(&params)[128..144],
            *bytemuck::bytes_of(&[0.0_f32, 1.0, 0.0, 0.0]),
            "the mock uniform holds the table's zenith"
        );
        params.max_bounces = effective_bounces(requested);
        let (rounds, finalizer) = round_schedule(&params);
        let recording: Vec<_> = rounds
            .map(|bounce| (bounce, false))
            .chain(std::iter::once((finalizer, true)))
            .collect();
        let limit = requested.min(MAX_TRACER_BOUNCES);
        assert_eq!(recording.len(), (limit + 1) as usize);
        assert_eq!(recording.last().copied(), Some((limit, true)));
        assert!(
            recording[..limit as usize]
                .iter()
                .enumerate()
                .all(|(i, &row)| row == (u32::try_from(i).expect("a round index fits u32"), false))
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod flag_tests {
    use super::*;
    use crate::renderer::gpu::{
        GpuContext,
        test_support::{NO_INDIRECT, able_or_skip, context_or_skip},
    };

    /// Whether the adapter of `ctx` dispatches indirectly; else the test `name` skips that part,
    /// or fails when a GPU is required.
    fn indirect_or_skip(name: &str, ctx: &GpuContext) -> bool {
        let able = ctx
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION);
        able_or_skip(name, able, NO_INDIRECT)
    }

    const SOURCE: &str = include_str!("../../../shaders/event_wavefront/00_common.wgsl");
    const FIXTURE: &str = "
@compute @workgroup_size(64)
fn publish(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= ew.chunk_rays) { return; }
    ray_core[id.x].ray_meta = vec4<u32>(0u);
    let tag = select(TAG_EXTEND, TAG_SCATTER, ew.has_scatter != 0u && id.x % 2u == 1u);
    ew_set_tag(id.x, tag);
}

fn process(i: u32, tag: u32, destination: u32) {
    if (i >= ew.chunk_rays || ray_core[i].ray_meta.z != tag) { return; }
    ray_core[i].ray_meta.y += 1u;
    ray_core[i].ray_meta.w += tag;
    ew_set_tag(i, destination);
}

@compute @workgroup_size(64)
fn extend(@builtin(global_invocation_id) id: vec3<u32>) {
    process(id.x, TAG_EXTEND, TAG_SCATTER);
}

@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) id: vec3<u32>) {
    process(id.x, TAG_SCATTER, TAG_EXTEND);
}
";
    const KERNELS: [EwKernel; 2] = [EwKernel::Extend, EwKernel::Scatter];

    fn check_fixture(
        ctx: &GpuContext,
        buffers: &ChunkRayBuffers,
        passes: &[(wgpu::ComputePipeline, wgpu::BindGroup); 3],
        rays: u32,
        mixed: bool,
        indirect: bool,
    ) {
        let workgroups = rays.div_ceil(64);
        write_ew_params(
            &ctx.queue,
            buffers,
            &EwParams {
                chunk_rays: rays,
                has_scatter: u32::from(mixed),
                ..EwParams::default()
            },
        );
        write_flag_records(&ctx.queue, buffers, rays as usize);
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let (pipeline, bind) = &passes[0];
        dispatch_pass(&mut encoder, "publish", pipeline, bind, workgroups);
        compute::submit_detached(&ctx.queue, Some(encoder.finish())).expect("publish flags");

        let mut ledger: Vec<[u32; 4]> = (0..rays)
            .map(|i| {
                let tag = if mixed && i % 2 == 1 { 2 } else { 1 };
                [0, 0, tag, 0]
            })
            .collect();

        for _ in 0..4 {
            for ((kernel, tag), (pipeline, bind)) in
                KERNELS.into_iter().zip(1..=2).zip(&passes[1..])
            {
                let ready = ledger.iter().any(|ray| ray[2] == tag);
                for ray in ledger.iter_mut().filter(|ray| ray[2] == tag) {
                    ray[1] += 1;
                    ray[2] = 3 - tag;
                    ray[3] += tag;
                }
                let mut encoder = ctx
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                dispatch_round_kernel(
                    &mut encoder,
                    buffers,
                    rays as usize,
                    kernel,
                    (pipeline, bind),
                    (!indirect).then_some(workgroups),
                );
                compute::submit_detached(&ctx.queue, Some(encoder.finish()))
                    .expect("consume flags");
                if indirect {
                    let args: Vec<[u32; 3]> = ctx
                        .checked_readback(
                            &buffers.dispatch_args,
                            EwKernel::FLAG_RECORDS,
                            "flag dispatch slots",
                        )
                        .expect("read dispatch slots");
                    assert_eq!(args[tag as usize], [u32::from(ready) * workgroups, 1, 1]);
                }
                let records: Vec<EwRayCore> = ctx
                    .checked_readback(
                        &buffers.ray_core,
                        rays as usize + EwKernel::FLAG_RECORDS,
                        "flag fixture rays",
                    )
                    .expect("read ray records");
                for (i, (record, expected)) in records.iter().zip(&ledger).enumerate() {
                    assert_eq!(
                        &record.ray_meta, expected,
                        "ray {i}, size {rays}, tag {tag}"
                    );
                }
            }
        }
    }

    /// One ray tagged for Extend is left alone, with a dispatch of zero workgroups,
    /// when only its kernel's flag is clear, and is processed when the flag is set; Scatter's
    /// slot is zero in both. Dispatching a cleared kernel, or reading another kernel's slot,
    /// fails one of the two.
    #[test]
    fn ew_a_clear_flag_keeps_its_own_kernels_tagged_ray_untouched() {
        const RAYS: usize = 65;
        const TAGGED: usize = 64;
        const SEEDED: [u32; 4] = [0, 1000, 1, 7000];
        let name = "ew_a_clear_flag_keeps_its_own_kernels_tagged_ray_untouched";
        let Some(ctx) = context_or_skip(name) else {
            return;
        };
        // Every round here is dispatched from the flag record.
        if !indirect_or_skip(name, &ctx) {
            return;
        }
        let (dispatch, _) = SOURCE
            .split_once("fn ew_load(")
            .expect("dispatch declarations");
        let source = format!("{dispatch}{FIXTURE}");
        for flag_set in [true, false] {
            let buffers = ChunkRayBuffers::new(&ctx.device, 1, RAYS);
            write_ew_params(
                &ctx.queue,
                &buffers,
                &EwParams {
                    chunk_rays: 65,
                    ..EwParams::default()
                },
            );
            let mut rays = [<EwRayCore as bytemuck::Zeroable>::zeroed(); RAYS];
            rays[TAGGED].ray_meta = SEEDED;
            ctx.queue
                .write_buffer(&buffers.ray_core, 0, bytemuck::cast_slice(&rays));
            write_flag_records(&ctx.queue, &buffers, RAYS);
            if flag_set {
                // The count `ew_set_tag` stores for 65 rays.
                ctx.queue.write_buffer(
                    &buffers.ray_core,
                    flag_offset(RAYS, 1),
                    bytemuck::bytes_of(&2_u32),
                );
            }
            let kernels = if flag_set { 1 } else { 2 };
            let mut encoder = ctx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            for (kernel, entry) in KERNELS.into_iter().zip(["extend", "scatter"]).take(kernels) {
                let pipeline = compute::create_compute_pipeline(&ctx.device, name, &source, entry);
                let bind = compute::bind_buffers(
                    &ctx.device,
                    name,
                    &pipeline,
                    &[(40, &buffers.ew_params), (41, &buffers.ray_core)],
                );
                dispatch_round_kernel(
                    &mut encoder,
                    &buffers,
                    RAYS,
                    kernel,
                    (&pipeline, &bind),
                    None,
                );
            }
            compute::submit_detached(&ctx.queue, Some(encoder.finish())).expect("the round");

            let args: Vec<[u32; 3]> = ctx
                .checked_readback(&buffers.dispatch_args, EwKernel::FLAG_RECORDS, name)
                .expect("read dispatch slots");
            let records: Vec<EwRayCore> = ctx
                .checked_readback(&buffers.ray_core, RAYS, name)
                .expect("read ray records");
            let meta = records[TAGGED].ray_meta;
            if flag_set {
                assert_eq!(args[1], [2, 1, 1]);
                assert_eq!(meta, [0, 1001, 2, 7001], "the tagged ray was not processed");
            } else {
                assert_eq!((args[1], args[2]), ([0, 1, 1], [0, 1, 1]));
                assert_eq!(meta, SEEDED, "a cleared kernel ran");
            }
        }
    }

    #[test]
    fn ew_shared_flags_match_independent_ray_ledger_at_workgroup_edges() {
        let name = "ew_shared_flags_match_independent_ray_ledger_at_workgroup_edges";
        let Some(ctx) = context_or_skip(name) else {
            return;
        };
        let (dispatch, _) = SOURCE
            .split_once("fn ew_load(")
            .expect("dispatch declarations");
        let source = format!("{dispatch}{FIXTURE}");
        let buffers = ChunkRayBuffers::new(&ctx.device, 1, 4097);
        let passes = ["publish", "extend", "scatter"].map(|entry| {
            let pipeline = compute::create_compute_pipeline(&ctx.device, name, &source, entry);
            let bind = compute::bind_buffers(
                &ctx.device,
                name,
                &pipeline,
                &[(40, &buffers.ew_params), (41, &buffers.ray_core)],
            );
            (pipeline, bind)
        });
        // The direct ledger first: it holds on every adapter.
        let ledger = |indirect| {
            for rays in [4097, 0, 1, 63, 64, 65, 4097] {
                for mixed in [false, true] {
                    check_fixture(&ctx, &buffers, &passes, rays, mixed, indirect);
                }
            }
        };
        ledger(false);
        if indirect_or_skip(name, &ctx) {
            ledger(true);
        }
    }
}
