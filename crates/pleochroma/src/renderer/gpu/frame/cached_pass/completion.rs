//! The GPU completion of the path cache's fired samples: the per-class decision, the completion
//! pipeline's bind group and its dispatch.
//!
//! A child module of `pass`; see there for the pass as a whole.

use std::sync::OnceLock;

use super::{
    super::{
        ChunkFrameState, GpuFrameError, SHADER_SRC,
        dispatch::workgroups_for,
        material_class,
        renderer::GpuFrameRenderer,
        scene_buffers::{FrameSceneBuffers, TransportOutputs},
        tables_source::{megakernel_tables_source, megakernel_uses_tables},
    },
    BIND_FIRED, BIND_PARAMS, BIND_PIXELS, BIND_TILE_OFFSETS, BIND_WORDS, CachedSlabJob,
    CachedSlabProgress, FIRED_ENTRY_BYTES, FIRED_HEADER_BYTES, GpuSlab,
};
use crate::{
    geometry::GpuFacetPlane,
    optics::tables::OPTICS_TABLES_BINDING,
    renderer::gpu::{
        cie_tables::CIE_TABLES_BINDING,
        compute,
        path_cache::{
            COMPLETE_ENTRY, COMPLETE_STORAGE_BUFFERS, COMPLETE_UNIFORM_BUFFERS, completion_variant,
        },
    },
};

/// How the fired samples of one material class complete.
pub(super) enum Completion {
    /// On the GPU, by the completion variant of the class's megakernel.
    Gpu(wgpu::ComputePipeline),
    /// On the host (`GpuPathCache::complete_residuals`): the variant does not build, or the device
    /// cannot bind it.
    Host,
}

impl Completion {
    /// Whether the GPU completes.
    const fn on_gpu(&self) -> bool {
        matches!(self, Self::Gpu(_))
    }
}

/// The completion unit `class` compiles, built once per megakernel base.
///
/// The completion variant of the shipped unit, or of its optics-table variant when the class
/// uses the tables. `None` when an anchor of that base drifted.
pub(super) fn completion_source_for(class: u32) -> Option<&'static str> {
    static SOURCES: [OnceLock<Option<String>>; 2] = [const { OnceLock::new() }; 2];
    let tables = megakernel_uses_tables(class);
    SOURCES[usize::from(tables)]
        .get_or_init(|| {
            let base = if tables {
                megakernel_tables_source()?
            } else {
                SHADER_SRC
            };
            completion_variant(base)
        })
        .as_deref()
}

/// What the completion pass binds besides the scene buffers.
struct CompletionBindings<'b> {
    /// The packed planes the planes binding holds (bound at the byte size the live pass uses).
    planes_len: usize,
    /// The chunk's transport parameters (binding 1).
    params: &'b wgpu::Buffer,
    /// The chunk's outputs. `out_xyz` holds phase B's values and takes the completions. The
    /// chunk's parameters turn off the debug-buffer writes of `transport_finalize_ray`, so the
    /// other four buffers (production placeholders) are bound but never written.
    outputs: &'b TransportOutputs,
    /// The slab (bindings 180 and 181).
    slab: &'b GpuSlab,
    /// The slab's real pixel indices (binding 182).
    pixels: &'b wgpu::Buffer,
    /// Phase B's pass parameters (binding 183).
    phase_params: &'b wgpu::Buffer,
    /// The fired list (binding 184).
    fired: &'b wgpu::Buffer,
    /// The optics table buffer of a table class (binding 170).
    tables: Option<&'b wgpu::Buffer>,
}

/// The bind group of the completion pipeline: every megakernel binding as the live pass binds it
/// (without the live pixel list), the table buffer of a table class, and phase B's five bindings.
fn completion_bind_group(
    device: &wgpu::Device,
    pipeline: &wgpu::ComputePipeline,
    frame_buffers: &FrameSceneBuffers,
    bind: &CompletionBindings<'_>,
) -> wgpu::BindGroup {
    let planes_bytes = (bind.planes_len * size_of::<GpuFacetPlane>()) as wgpu::BufferAddress;
    let finishes_bytes = (bind.planes_len * size_of::<u32>()) as wgpu::BufferAddress;
    let mut entries = vec![
        (0, &frame_buffers.camera, None),
        (1, bind.params, None),
        (2, &frame_buffers.material, None),
        (3, &frame_buffers.planes, Some(planes_bytes)),
        (4, bind.outputs.xyz(), None),
        (5, bind.outputs.radiance(), None),
        (6, bind.outputs.lambdas(), None),
        (7, bind.outputs.path_pdf(), None),
        (8, &frame_buffers.facet_finishes, Some(finishes_bytes)),
        (9, bind.outputs.compat(), None),
        (10, &frame_buffers.hdr_env.texels, None),
        (11, &frame_buffers.hdr_env.dims, None),
        (12, &frame_buffers.hdr_env.dist_func, None),
        (13, &frame_buffers.hdr_env.dist_cdf, None),
        (14, &frame_buffers.hdr_env.dist_dims, None),
        (CIE_TABLES_BINDING, &frame_buffers.cie_tables, None),
        (BIND_WORDS, &bind.slab.words, None),
        (BIND_TILE_OFFSETS, &bind.slab.tile_offsets, None),
        (BIND_PIXELS, bind.pixels, None),
        (BIND_PARAMS, bind.phase_params, None),
        (BIND_FIRED, bind.fired, None),
    ];
    if let Some(tables) = bind.tables {
        entries.push((OPTICS_TABLES_BINDING, tables, None));
    }
    compute::bind_buffers_sized(
        device,
        "path cache completion bind group",
        pipeline,
        &entries,
    )
}

impl GpuFrameRenderer {
    /// The completion decision for `class`: `None` before a fired slab of the class asked.
    #[cfg(test)]
    pub(crate) fn completes_on_gpu(&self, class: u32) -> Option<bool> {
        self.live
            .cached
            .completions
            .get(&class)
            .map(Completion::on_gpu)
    }

    /// Whether the GPU completes the fired samples of `class`. The completion pipeline is built
    /// the first time the class asks.
    ///
    /// Decided once per renderer and class: the completion variant of the class's megakernel base
    /// must build ([`completion_source_for`]) and the device must bind its storage and uniform
    /// buffers. Otherwise the fired samples of the class complete on the host, logged once.
    pub(super) fn ensure_completion(&mut self, class: u32) -> bool {
        if let Some(completion) = self.live.cached.completions.get(&class) {
            return completion.on_gpu();
        }
        let limits = self.ctx.device.limits();
        let storage = COMPLETE_STORAGE_BUFFERS + u32::from(megakernel_uses_tables(class));
        let bindings = storage + COMPLETE_UNIFORM_BUFFERS;
        let fits = limits.max_storage_buffers_per_shader_stage >= storage
            && limits.max_buffers_and_acceleration_structures_per_shader_stage >= bindings;
        let completion = match completion_source_for(class) {
            Some(source) if fits => {
                let label = format!(
                    "path cache completion (MATERIAL_CLASS={}, features {:#x})",
                    class & material_class::KIND_MASK,
                    class & material_class::FEATURE_MASK
                );
                Completion::Gpu(compute::create_persisted_compute_pipeline(
                    &self.ctx.device,
                    &self.ctx.adapter.get_info(),
                    &label,
                    &self.kernel_patch.apply(source),
                    COMPLETE_ENTRY,
                    &material_class::pipeline_constants(class),
                ))
            }
            Some(_) => {
                tracing::info!(
                    storage,
                    available = limits.max_storage_buffers_per_shader_stage,
                    "path cache: this GPU cannot bind the completion pass, so the fired samples \
                     complete on the CPU"
                );
                Completion::Host
            }
            None => {
                tracing::warn!(
                    "path cache: the completion variant no longer matches the megakernel's \
                     anchors, so the fired samples complete on the CPU"
                );
                Completion::Host
            }
        };
        let on_gpu = completion.on_gpu();
        tracing::debug!(
            class,
            on_gpu,
            "path cache: where the fired samples complete"
        );
        self.live.cached.completions.insert(class, completion);
        on_gpu
    }

    /// The most fired-list entries one storage binding of this device holds.
    pub(super) fn fired_entry_limit(&self) -> usize {
        usize::try_from(
            self.storage_binding_limit()
                .saturating_sub(FIRED_HEADER_BYTES)
                / FIRED_ENTRY_BYTES,
        )
        .unwrap_or(usize::MAX)
    }

    /// Dispatches the completion of the chunk's fired samples right behind phase B and before the
    /// reduce, without waiting.
    ///
    /// One invocation runs per fired entry; the dispatch covers `tuples`, an upper bound. Each
    /// invocation adds its sample's completion into the sample's tuple slot of `outputs.xyz()`.
    pub(super) fn submit_completion(
        &self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        (job, progress): (&CachedSlabJob<'_, '_>, &CachedSlabProgress),
        (outputs, params_buf, tuples): (&TransportOutputs, &wgpu::Buffer, usize),
    ) -> Result<(), GpuFrameError> {
        let cached = &self.live.cached;
        let (
            Some(Completion::Gpu(pipeline)),
            Some(phase_params),
            Some((fired, _)),
            Some(slab),
            Some(pixels),
        ) = (
            cached.completions.get(&state.pipeline_class),
            cached.phase_params.as_ref(),
            cached.fired.as_ref(),
            cached.resident.get(&(job.cache_id, job.slab.index)),
            progress.list.as_ref(),
        )
        else {
            return Err(GpuFrameError::LivePassUnavailable(
                "the path cache completion was not prepared".to_string(),
            ));
        };
        let bind_group = completion_bind_group(
            &self.ctx.device,
            pipeline,
            frame_buffers,
            &CompletionBindings {
                planes_len: state.packed_len,
                params: params_buf,
                outputs,
                slab,
                pixels,
                phase_params,
                fired,
                tables: self.optics_tables_for(state.pipeline_class),
            },
        );
        compute::dispatch_detached(
            &self.ctx.device,
            &self.ctx.queue,
            pipeline,
            &bind_group,
            (workgroups_for(tuples), 1, 1),
        )
        .map_err(|e| self.operation_failed(&e))?;
        self.check_device_error()
    }
}
