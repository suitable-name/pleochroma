use super::{WhittedGpuError, WhittedGpuRenderer, WhittedGpuScene};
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
            self.trace_web_chunk_async(scene, first_pixel, pixels, sample_offset, spp)
                .await
        }
    }
}
