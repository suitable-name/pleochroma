//! The browser's reusable dispatch and readback slot: one chunk at a time.
use super::{WhittedGpuError, WhittedGpuRenderer, WhittedGpuScene};
use crate::renderer::{
    buffers::whitted::GpuWhittedParams,
    gpu::{
        compute,
        event_wavefront::{
            clock::{ReadDeadline, chunk_deadline_ms},
            readback,
        },
    },
};
use glam::Vec3;

/// Pixels of one browser chunk: the capacity of the reusable slot (`CHUNK_PIXELS` on wasm32).
pub(super) const WEB_CHUNK_PIXELS: u32 = 4096;

/// Pending once, then ready: gives the tests a point where the chunk future can be dropped
/// while its slot is taken (the native readback never yields).
#[cfg(test)]
struct YieldOnce(bool);

#[cfg(test)]
impl std::future::Future for YieldOnce {
    type Output = ();

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if self.0 {
            std::task::Poll::Ready(())
        } else {
            self.0 = true;
            context.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    }
}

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
    /// How many bind groups this slot has built (a chunk of a bound scene builds none).
    #[cfg(test)]
    binds: u32,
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
        let bytes = u64::from(WEB_CHUNK_PIXELS) * 12;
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
            #[cfg(test)]
            binds: 0,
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
            #[cfg(test)]
            {
                self.binds += 1;
            }
        }
    }

    /// Writes `params`, dispatches `pixels` pixels and copies the output into the staging buffer.
    ///
    /// The submission is detached: the browser queue returns no submission index and the
    /// readback awaits the map instead of waiting on one (see `compute::submit_detached`).
    ///
    /// # Errors
    ///
    /// [`WhittedGpuError::DeviceLost`] on a native target (the tests drive this slot there) if
    /// the queue did not start the submission. The browser backend never reports that.
    pub(super) fn submit(
        &self,
        renderer: &WhittedGpuRenderer,
        params: &GpuWhittedParams,
        pixels: u32,
    ) -> Result<(), WhittedGpuError> {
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
        compute::submit_detached(&renderer.ctx.queue, Some(encoder.finish()))
            .map_err(|error| super::operation_failed(&renderer.ctx, &error.to_string()))
    }

    /// The buffer the readback maps.
    pub(super) const fn staging(&self) -> &wgpu::Buffer {
        &self.staging
    }
}

impl WhittedGpuRenderer {
    /// The browser's chunk path (see [`Self::trace_chunk_async`]): one reusable slot, one chunk
    /// at a time. Built for the tests too, which drive it on a native device.
    ///
    /// # Errors
    ///
    /// See [`Self::trace_chunk_async`].
    pub(super) async fn trace_web_chunk_async(
        &mut self,
        scene: &WhittedGpuScene,
        first_pixel: u32,
        pixels: u32,
        sample_offset: u32,
        spp: u32,
    ) -> Result<Vec<Vec3>, WhittedGpuError> {
        self.healthy()?;
        if scene.device_id != self.id {
            return Err(WhittedGpuError::Declined(
                "Ray-Traced uploads belong to a replaced GPU device".into(),
            ));
        }
        if pixels == 0
            || pixels > WEB_CHUNK_PIXELS
            || first_pixel
                .checked_add(pixels)
                .is_none_or(|end| end > scene.pixels)
            || spp == 0
            || sample_offset
                .checked_add(spp)
                .is_none_or(|end| end > scene.taps)
        {
            return Err(WhittedGpuError::Declined(
                "Ray-Traced pixel/tap range is outside the prepared scene".into(),
            ));
        }
        let mut slot = self
            .web_slot
            .take()
            .unwrap_or_else(|| WebSlot::new(&self.ctx.device));
        // A validation error of the bind group or the dispatch is a decline of this chunk, as on
        // the native paths. The scope covers bind and submit only: it is popped right after the
        // submit, with no await in between, so another chunk's scope on the same device cannot
        // interleave with it; the awaited readback runs outside it.
        let scope = self
            .ctx
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        slot.bind(self, scene);
        let submitted = {
            // In a block of its own: the 2496-byte params must not live across the awaited
            // map below, where they would be part of this future's state.
            let mut params = scene.params;
            params.range = [first_pixel, pixels, sample_offset, spp];
            slot.submit(self, &params, pixels)
        };
        let validation = scope.pop();
        let read = if submitted.is_ok() {
            #[cfg(test)]
            YieldOnce(false).await;
            Some(
                readback::map_read(
                    &self.ctx.device,
                    &self.ctx.queue,
                    slot.staging(),
                    pixels as usize * 3,
                    // This path keeps no timing estimate: every chunk gets the bound of a
                    // chunk that has none.
                    &ReadDeadline::new(chunk_deadline_ms(None, 0)),
                )
                .await,
            )
        } else {
            None
        };
        if let Some(error) = validation.await {
            // The slot's bind group or buffers may be invalid: the next chunk builds a new one.
            return Err(super::dispatch_declined(&error));
        }
        submitted?;
        let floats = read
            .expect("a submitted chunk is read back")
            .map_err(|error| super::operation_failed(&self.ctx, &error.to_string()))?;
        self.web_slot = Some(slot);
        self.healthy()?;
        let result: Vec<Vec3> = floats
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| Vec3::new(p[0], p[1], p[2]))
            .collect();
        if result.len() != pixels as usize {
            return Err(WhittedGpuError::DeviceLost(
                "Ray-Traced GPU returned an incomplete frame".into(),
            ));
        }
        super::check_finite(&floats)?;
        Ok(result)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
