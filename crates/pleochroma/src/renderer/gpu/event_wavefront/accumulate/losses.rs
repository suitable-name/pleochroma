//! What the passes of [`EventWavefrontRenderer`] lost to failed crystal boundary solves.

use super::{EventWavefrontRenderer, EwError, count_u32};
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::gpu::{event_wavefront::chunk::PIXEL_OUTPUT_FLOATS, lost_light},
};

impl EventWavefrontRenderer {
    /// Takes what every pass published since the last call lost to crystal boundary solves,
    /// per frame pixel and channel. A failed or cancelled pass publishes neither sums nor
    /// losses. A caller that shows the sums hands this on with them.
    pub fn take_solve_report(&mut self) -> FrameSolveReport {
        std::mem::take(&mut self.lost)
    }
}

/// Splits a chunk's readback into its XYZ sums, returned, and its lost-light values, recorded
/// in `lost` at the frame pixels from `first_pixel` on.
///
/// # Errors
///
/// [`EwError::InvalidBufferSize`] if the readback does not hold the chunk's `pixels`.
pub(super) fn split_off_losses(
    mut readback: Vec<f32>,
    pixels: usize,
    first_pixel: usize,
    lost: &mut FrameSolveReport,
) -> Result<Vec<f32>, EwError> {
    if readback.len() != pixels * PIXEL_OUTPUT_FLOATS {
        return Err(EwError::InvalidBufferSize {
            expected: pixels,
            actual: readback.len() / PIXEL_OUTPUT_FLOATS,
        });
    }
    let tail = readback.split_off(pixels * 3);
    lost_light::record_tail(lost, &tail, |local| count_u32(first_pixel + local));
    Ok(readback)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
