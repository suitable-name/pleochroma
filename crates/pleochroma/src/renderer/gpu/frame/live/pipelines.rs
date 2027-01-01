//! The pipelines and buffers of live passes: the megakernel and reduce pipelines, the reduced
//! output buffer and the readback staging buffer, all built lazily and kept by the renderer.

use wgpu::BufferUsages;

#[cfg(not(target_arch = "wasm32"))]
use super::super::GpuPipelineKind;
use super::{
    super::{
        GpuFrameError, live_source, material_class, renderer::GpuFrameRenderer,
        tray_shadow_source::megakernel_live_source_for,
    },
    GpuReduceLiveParams, LIVE_OUTPUT_FLOATS, LiveOut, LiveStaging,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::gpu::MEGAKERNEL_STORAGE_BUFFERS;
use crate::renderer::gpu::compute;

impl GpuFrameRenderer {
    /// Builds the live megakernel pipeline of `class` and the live reduce pipeline, if not built
    /// yet.
    pub(super) fn ensure_live_pipelines(&mut self, class: u32) -> Result<(), GpuFrameError> {
        let info = self.ctx.adapter.get_info();
        if self.live.reduce_pipeline.is_none() {
            self.live.reduce_pipeline = Some(compute::create_persisted_compute_pipeline(
                &self.ctx.device,
                &info,
                live_source::LIVE_REDUCE_ENTRY,
                live_source::LIVE_REDUCE_SHADER_SRC,
                live_source::LIVE_REDUCE_ENTRY,
                &[],
            ));
        }
        // The shadow, the mirror and both share one pipeline: key and build by the folded class.
        let class = material_class::pipeline_key(class);
        if !self.live.pipelines.contains_key(&class) {
            let source = megakernel_live_source_for(class).ok_or_else(|| {
                GpuFrameError::LivePassUnavailable(
                    "the megakernel unit no longer holds the pixel lookup line".to_string(),
                )
            })?;
            let label = format!(
                "transport_main live (MATERIAL_CLASS={}, features {:#x})",
                class & material_class::KIND_MASK,
                class & material_class::FEATURE_MASK
            );
            let pipeline = compute::create_persisted_compute_pipeline(
                &self.ctx.device,
                &info,
                &label,
                &self.kernel_patch.apply(source),
                "transport_main",
                &material_class::production_pipeline_constants(class),
            );
            self.live.pipelines.insert(class, pipeline);
        }
        Ok(())
    }

    /// Builds the live pipelines of `class` for a shader warm-up when this renderer runs live
    /// passes of that class (the checks of `Self::accumulate_live_turn_body`); else nothing.
    #[cfg(not(target_arch = "wasm32"))]
    pub(in super::super) fn warm_live_pipelines(
        &mut self,
        class: u32,
    ) -> Result<(), GpuFrameError> {
        let runs_live = self.pipeline_kind == GpuPipelineKind::Megakernel
            && self
                .ctx
                .device
                .limits()
                .max_storage_buffers_per_shader_stage
                > MEGAKERNEL_STORAGE_BUFFERS
            && (!material_class::uses_tray_variant(class)
                || self.supports_tray_shadow_class(class, true));
        if !runs_live {
            return Ok(());
        }
        self.ensure_live_pipelines(class)
    }

    /// Grows the reduced-output buffer to `pixels` pixels and creates the reduce uniform.
    pub(super) fn ensure_live_buffers(&mut self, pixels: usize) {
        if self.live.reduce_params.is_none() {
            self.live.reduce_params =
                Some(self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("adaptive live reduce params"),
                    size: size_of::<GpuReduceLiveParams>() as wgpu::BufferAddress,
                    usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
        }
        let big_enough = self.live.out.as_ref().is_some_and(|o| o.capacity >= pixels);
        if !big_enough {
            self.live.out = Some(LiveOut {
                buffer: compute::zeroed_buffer::<f32>(
                    &self.ctx.device,
                    "adaptive live reduced output",
                    pixels * LIVE_OUTPUT_FLOATS,
                    BufferUsages::STORAGE | BufferUsages::COPY_SRC,
                ),
                capacity: pixels,
            });
        }
    }

    /// Grows the readback staging buffer to hold a chunk of `pixels` pixels.
    ///
    /// It grows in doubling steps up to the reduced output's capacity (no chunk is larger), so
    /// chunk sizes that creep upward do not replace it at every chunk.
    pub(super) fn ensure_live_staging(&mut self, pixels: usize) {
        let big_enough = self
            .live
            .staging
            .as_ref()
            .is_some_and(|staging| staging.capacity >= pixels);
        if big_enough {
            return;
        }
        let ceiling = self.live.out.as_ref().map_or(pixels, |out| out.capacity);
        let capacity = pixels.next_power_of_two().min(ceiling).max(pixels);
        let bytes = capacity * LIVE_OUTPUT_FLOATS * size_of::<f32>();
        self.live.staging = Some(LiveStaging {
            buffer: self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("adaptive live readback staging"),
                size: bytes as wgpu::BufferAddress,
                usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            capacity,
        });
    }
}
