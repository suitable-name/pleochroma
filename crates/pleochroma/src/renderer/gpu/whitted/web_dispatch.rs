//! The browser's reusable dispatch and readback slot: one chunk at a time.
use super::{WhittedGpuRenderer, WhittedGpuScene};
use crate::renderer::{buffers::whitted::GpuWhittedParams, gpu::compute};

/// The buffers and the bind group of one in-flight chunk, kept between chunks.
pub(super) struct WebSlot {
    /// The per-chunk params, rewritten before every dispatch.
    uniform: wgpu::Buffer,
    /// The kernel's XYZ output, sized for `CHUNK_PIXELS` pixels.
    output: wgpu::Buffer,
    /// The mappable copy of the output that the readback maps.
    staging: wgpu::Buffer,
    /// The bind group and the `upload_id` of the scene it binds.
    binding: Option<(u64, wgpu::BindGroup)>,
}

impl WebSlot {
    /// Creates the three buffers at the full chunk capacity.
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let create = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let bytes = u64::from(super::CHUNK_PIXELS) * 12;
        Self {
            uniform: create(
                "Ray reusable params",
                size_of::<GpuWhittedParams>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            output: create(
                "Ray reusable XYZ",
                bytes,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
            staging: create(
                "Ray reusable readback",
                bytes,
                wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            ),
            binding: None,
        }
    }

    /// Rebuilds the bind group when it does not bind the buffers of `scene`.
    pub(super) fn bind(&mut self, renderer: &WhittedGpuRenderer, scene: &WhittedGpuScene) {
        if self
            .binding
            .as_ref()
            .is_none_or(|(id, _)| *id != scene.upload_id)
        {
            let binding = compute::bind_buffers(
                &renderer.ctx.device,
                "Ray reusable bindings",
                &renderer.pipeline,
                &[
                    (0, &scene.camera),
                    (1, &self.uniform),
                    (2, &scene.planes),
                    (3, &scene.environment),
                    (4, &scene.dimensions),
                    (5, &scene.frost),
                    (6, &self.output),
                ],
            );
            self.binding = Some((scene.upload_id, binding));
        }
    }

    /// Writes `params`, dispatches `pixels` pixels and copies the output into the staging buffer.
    pub(super) fn submit(
        &self,
        renderer: &WhittedGpuRenderer,
        params: &GpuWhittedParams,
        pixels: u32,
    ) {
        renderer
            .ctx
            .queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(params));
        let mut encoder =
            renderer
                .ctx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Ray dispatch and readback"),
                });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Ray compute"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&renderer.pipeline);
            pass.set_bind_group(
                0,
                &self.binding.as_ref().expect("slot bound before submit").1,
                &[],
            );
            pass.dispatch_workgroups(pixels.div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.output, 0, &self.staging, 0, u64::from(pixels) * 12);
        renderer.ctx.queue.submit(Some(encoder.finish()));
    }

    /// The buffer the readback maps.
    pub(super) const fn staging(&self) -> &wgpu::Buffer {
        &self.staging
    }
}
