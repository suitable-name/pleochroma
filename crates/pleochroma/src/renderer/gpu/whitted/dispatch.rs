#[cfg(target_arch = "wasm32")]
use super::web_dispatch::WebSlot;
use super::{WhittedGpuError, WhittedGpuRenderer, WhittedGpuScene};
#[cfg(target_arch = "wasm32")]
use crate::renderer::gpu::event_wavefront::readback;
use glam::Vec3;

impl WhittedGpuRenderer {
    /// Blocking form of [`Self::trace_chunk_async`].
    ///
    /// # Errors
    ///
    /// See [`Self::trace_chunk_async`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn trace_chunk(
        &mut self,
        scene: &WhittedGpuScene,
        first_pixel: u32,
        pixels: u32,
        sample_offset: u32,
        spp: u32,
    ) -> Result<Vec<Vec3>, WhittedGpuError> {
        self.trace_native_chunk(scene, first_pixel, pixels, sample_offset, spp)
    }

    /// Returns detached sums, never mutating the caller's accumulation before
    /// cancellation/device-health checks and the whole request commit succeed.
    ///
    /// # Errors
    ///
    /// Returns [`WhittedGpuError::Declined`] when the scene belongs to a replaced
    /// device or the pixel/tap range lies outside it, and
    /// [`WhittedGpuError::DeviceLost`] when the device is unhealthy, the readback
    /// fails, or the result is incomplete, and [`WhittedGpuError::NonFinite`] when a value is
    /// NaN or infinite.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::future_not_send,
            reason = "wgpu's web backend futures are inherently !Send (browser-side Rc \
                      handles); wasm32-unknown-unknown has no second thread regardless"
        )
    )]
    pub async fn trace_chunk_async(
        &mut self,
        scene: &WhittedGpuScene,
        first_pixel: u32,
        pixels: u32,
        sample_offset: u32,
        spp: u32,
    ) -> Result<Vec<Vec3>, WhittedGpuError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.trace_native_chunk_async(scene, first_pixel, pixels, sample_offset, spp)
                .await
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.healthy()?;
            if scene.device_id != self.id {
                return Err(WhittedGpuError::Declined(
                    "Ray-Traced uploads belong to a replaced GPU device".into(),
                ));
            }
            if pixels == 0
                || pixels > super::CHUNK_PIXELS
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
            slot.bind(self, scene);
            {
                // In a block of its own: the 2480-byte params must not live across the awaited
                // map below, where they would be part of this future's state.
                let mut params = scene.params;
                params.range = [first_pixel, pixels, sample_offset, spp];
                slot.submit(self, &params, pixels);
            }
            let floats = readback::map_read(
                &self.ctx.device,
                &self.ctx.queue,
                slot.staging(),
                pixels as usize * 3,
            )
            .await
            .map_err(|error| WhittedGpuError::DeviceLost(error.to_string()))?;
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
            if result.iter().any(|p| !p.is_finite()) {
                return Err(WhittedGpuError::NonFinite(
                    "Ray-Traced GPU returned non-finite output".into(),
                ));
            }
            Ok(result)
        }
    }
}
