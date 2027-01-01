//! What a chunk's end teaches the timing estimate, for both chunk loops.

use super::EventWavefrontRenderer;
use crate::renderer::gpu::event_wavefront::{EwError, clock};

impl EventWavefrontRenderer {
    /// The readback deadline of a chunk of `chunk_rays` rays, from this renderer's own
    /// estimate, taken when the chunk is submitted.
    pub(super) fn read_deadline(&self, chunk_rays: usize) -> clock::ReadDeadline {
        clock::ReadDeadline {
            ms: clock::chunk_deadline_ms(self.ns_per_tuple_ema, chunk_rays),
            #[cfg(test)]
            probe: Some(std::sync::Arc::clone(&self.test_map_probe)),
        }
    }

    /// Records a chunk that ran `elapsed_ns` without finishing: its wall time stands in for its
    /// cost per ray tuple, so the next call sizes its first chunk to finish in time instead of
    /// repeating the one that did not.
    pub(in crate::renderer::gpu::event_wavefront) fn note_chunk_failure(
        &mut self,
        error: &EwError,
        elapsed_ns: f64,
        chunk_rays: usize,
    ) {
        self.ns_per_tuple_ema =
            clock::ema_after_failure(self.ns_per_tuple_ema, error, elapsed_ns, chunk_rays);
    }

    /// Test seam: drops the timing estimate, so that a test can set it from a fixed wall time
    /// instead of a measured one.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in crate::renderer::gpu::event_wavefront) const fn forget_timing_estimate(&mut self) {
        self.ns_per_tuple_ema = None;
    }

    /// Passes `outcome` of the chunk that began at `start` on; a failure first goes to
    /// [`Self::note_chunk_failure`]. `injected` is the wall time the test seam reports in place of
    /// the measured one (always `None` outside tests).
    pub(super) fn note_outcome<T>(
        &mut self,
        outcome: Result<T, EwError>,
        (start, injected): (clock::Instant, Option<f64>),
        chunk_rays: usize,
    ) -> Result<T, EwError> {
        outcome.inspect_err(|error| {
            let elapsed_ns = injected.unwrap_or_else(|| start.elapsed().as_nanos() as f64);
            self.note_chunk_failure(error, elapsed_ns, chunk_rays);
        })
    }

    /// Test seam of both chunk loops, called once per chunk with the chunk's pixel count: records
    /// the count, and returns the injected wall time (ns) when the seam targets this chunk's
    /// index within the pass (the chunks recorded since the pass began).
    #[cfg(test)]
    pub(super) fn test_inject_timeout(&mut self, pixels: usize) -> Option<f64> {
        let chunk_index = self.test_chunk_pixels.len();
        self.test_chunk_pixels.push(pixels);
        match self.test_timeout_at_chunk {
            Some((at, elapsed_ns)) if at == chunk_index => {
                self.test_timeout_at_chunk = None;
                Some(elapsed_ns)
            }
            _ => None,
        }
    }
}
