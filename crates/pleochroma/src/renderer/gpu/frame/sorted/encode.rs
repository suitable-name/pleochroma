//! The sorted wavefront's per-chunk bind groups and the compute pass that records its rounds.

use crate::{
    geometry::GpuFacetPlane,
    renderer::gpu::{cie_tables::CIE_TABLES_BINDING, compute},
};

use super::{
    ChunkFrameState, ClassPipelines, DRAIN_ENTRY, FRONT_ENTRY, FrameSceneBuffers,
    PREPARE_DRAIN_ENTRY, PREPARE_ENTRY, PREPARE_SLOTS, PreparePipelines, RAY_CHAN_BINDING,
    RAY_CORE_BINDING, RAY_HIT_BINDING, SW_COUNTS_BINDING, SW_INDIRECT_BINDING, SW_PARAMS_BINDING,
    SW_QUEUES_BINDING, SortedBuffers, SortedGroups, TRANSPORT_SLOTS, TransportOutputs,
};
use crate::renderer::gpu::frame::sorted_plan::{SW_I_ARM, SW_I_DRAIN, SW_I_FRONT};

/// One `(binding, buffer, size)` entry of a bind group.
pub(super) type Entry<'a> = (u32, &'a wgpu::Buffer, Option<wgpu::BufferAddress>);

/// The transport kernels' bindings ([`TRANSPORT_SLOTS`], in that order): the megakernel's
/// fifteen as `build_chunk_bind_group` binds them, the ray records, the parameters, the queues
/// and the CIE tables.
pub(super) fn transport_entries<'a>(
    state: &ChunkFrameState<'_>,
    frame_buffers: &'a FrameSceneBuffers,
    params_buf: &'a wgpu::Buffer,
    outputs: &'a TransportOutputs,
    buffers: &'a SortedBuffers,
) -> [Entry<'a>; 22] {
    let planes_bytes = (state.packed_len * size_of::<GpuFacetPlane>()) as wgpu::BufferAddress;
    let finishes_bytes = (state.packed_len * size_of::<u32>()) as wgpu::BufferAddress;
    let entries: [Entry<'a>; 22] = [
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
        (RAY_CORE_BINDING, &buffers.ray_core, None),
        (RAY_CHAN_BINDING, &buffers.ray_chan, None),
        (RAY_HIT_BINDING, &buffers.ray_hit, None),
        (SW_PARAMS_BINDING, &buffers.params, None),
        (SW_QUEUES_BINDING, &buffers.queues, None),
        (SW_COUNTS_BINDING, &buffers.counts, None),
        (CIE_TABLES_BINDING, &frame_buffers.cie_tables, None),
    ];
    debug_assert!(entries.iter().map(|entry| entry.0).eq(TRANSPORT_SLOTS));
    entries
}

/// One chunk's bind groups: the transport table for the front, every arm and the drain kernel,
/// the prepare table for the two one-thread kernels.
pub(super) fn sorted_groups(
    device: &wgpu::Device,
    pipelines: &ClassPipelines,
    prepare: &PreparePipelines,
    transport: &[Entry<'_>],
    buffers: &SortedBuffers,
) -> SortedGroups {
    let prepare_entries: [Entry<'_>; 3] = [
        (SW_PARAMS_BINDING, &buffers.params, None),
        (SW_COUNTS_BINDING, &buffers.counts, None),
        (SW_INDIRECT_BINDING, &buffers.indirect, None),
    ];
    debug_assert!(
        prepare_entries
            .iter()
            .map(|entry| entry.0)
            .eq(PREPARE_SLOTS)
    );
    SortedGroups {
        prepare_round: compute::bind_buffers_sized(
            device,
            PREPARE_ENTRY,
            &prepare.round,
            &prepare_entries,
        ),
        prepare_drain: compute::bind_buffers_sized(
            device,
            PREPARE_DRAIN_ENTRY,
            &prepare.drain,
            &prepare_entries,
        ),
        front: compute::bind_buffers_sized(device, FRONT_ENTRY, &pipelines.front, transport),
        arms: pipelines
            .arms
            .iter()
            .map(|(arm, pipeline)| {
                compute::bind_buffers_sized(device, arm.entry_point(), pipeline, transport)
            })
            .collect(),
        drain: compute::bind_buffers_sized(device, DRAIN_ENTRY, &pipelines.drain, transport),
    }
}

/// Records the rounds and the drain of one chunk into one compute pass: per round the kernel
/// that opens it, the front kernel and every arm kernel, each over the indirect arguments the
/// opening kernel just wrote; then the drain's layout and the drain. wgpu makes each dispatch of
/// a compute pass its own usage scope, so every dispatch sees the writes of the ones before.
pub(super) fn encode_sorted(
    encoder: &mut wgpu::CommandEncoder,
    pipelines: &ClassPipelines,
    prepare: &PreparePipelines,
    groups: &SortedGroups,
    indirect: &wgpu::Buffer,
    rounds: u32,
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("pleochroma gpu sorted wavefront pass"),
        timestamp_writes: None,
    });
    for _ in 0..rounds {
        pass.set_pipeline(&prepare.round);
        pass.set_bind_group(0, &groups.prepare_round, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        pass.set_pipeline(&pipelines.front);
        pass.set_bind_group(0, &groups.front, &[]);
        pass.dispatch_workgroups_indirect(indirect, indirect_offset(SW_I_FRONT));
        for ((arm, pipeline), group) in pipelines.arms.iter().zip(&groups.arms) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups_indirect(indirect, indirect_offset(SW_I_ARM + arm.index()));
        }
    }
    pass.set_pipeline(&prepare.drain);
    pass.set_bind_group(0, &groups.prepare_drain, &[]);
    pass.dispatch_workgroups(1, 1, 1);
    pass.set_pipeline(&pipelines.drain);
    pass.set_bind_group(0, &groups.drain, &[]);
    pass.dispatch_workgroups_indirect(indirect, indirect_offset(SW_I_DRAIN));
}

/// The byte offset of the indirect arguments at `index` (three words each).
const fn indirect_offset(index: usize) -> wgpu::BufferAddress {
    (index * 3 * size_of::<u32>()) as wgpu::BufferAddress
}
