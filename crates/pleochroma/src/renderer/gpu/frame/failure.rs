//! Preserve the first device error through submission and readback failures.
//!
//! Two kinds of error reach the renderer. A validation or out-of-memory error rejects the
//! request that caused it ([`GpuFrameError::Declined`]); the device and this renderer stay in
//! use. Everything else (a device loss, an internal error) is [`GpuFrameError::DeviceLost`] and
//! is sticky: the renderer is discarded.

use super::{GpuFrameError, renderer::GpuFrameRenderer};
use crate::renderer::gpu::context::OUT_OF_MEMORY_TAG;

/// An engine that grows buffers for a chunk and that the plain megakernel can stand in for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GrowingEngine {
    /// The sorted wavefront (`super::sorted`).
    Sorted,
    /// The staged megakernel (`super::staged`).
    Staged,
}

/// Which engines of a renderer ran out of device memory while growing their buffers.
///
/// A chunk's preparation notes the engine whose buffers it grew; when the request is then
/// declined for an out-of-memory error, that engine is recorded as failed and the renderer
/// takes the plain megakernel for chunks it would have run, instead of declining the same
/// request again. The record belongs to one renderer: a device re-acquisition builds a new
/// renderer, which starts without it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct EngineMemory {
    /// The engine whose buffers the latest chunk preparation grew.
    growing: Option<GrowingEngine>,
    /// The sorted wavefront could not allocate.
    sorted_failed: bool,
    /// The staged megakernel could not allocate.
    staged_failed: bool,
}

impl EngineMemory {
    /// A chunk's preparation starts: nothing is growing yet.
    pub(super) const fn begin_chunk(&mut self) {
        self.growing = None;
    }

    /// The preparation allocates buffers for `engine`.
    pub(super) const fn note_growth(&mut self, engine: GrowingEngine) {
        self.growing = Some(engine);
    }

    /// A request was declined with the device's `detail`. An out-of-memory error while an engine
    /// grew its buffers records that engine as failed; returns it.
    pub(super) fn note_decline(&mut self, detail: &str) -> Option<GrowingEngine> {
        if !is_out_of_memory(detail) {
            return None;
        }
        let engine = self.growing.take()?;
        match engine {
            GrowingEngine::Sorted => self.sorted_failed = true,
            GrowingEngine::Staged => self.staged_failed = true,
        }
        Some(engine)
    }

    /// Whether `engine` may still be used.
    pub(super) const fn allows(self, engine: GrowingEngine) -> bool {
        match engine {
            GrowingEngine::Sorted => !self.sorted_failed,
            GrowingEngine::Staged => !self.staged_failed,
        }
    }
}

/// Whether a device error text is an out-of-memory error: it carries [`OUT_OF_MEMORY_TAG`].
fn is_out_of_memory(detail: &str) -> bool {
    detail.contains(OUT_OF_MEMORY_TAG)
}

impl GpuFrameRenderer {
    /// Rejects a failed context before another GPU operation is submitted.
    ///
    /// A validation or out-of-memory error is reported once as [`GpuFrameError::Declined`] and
    /// forgotten, so the next request starts clean.
    pub(super) fn check_device_error(&self) -> Result<(), GpuFrameError> {
        if let Some(detail) = self.ctx.declined_failure() {
            self.ctx.clear_declined_failure();
            return Err(GpuFrameError::Declined(detail));
        }
        self.ctx
            .failure()
            .map_or(Ok(()), |detail| Err(GpuFrameError::DeviceLost(detail)))
    }

    /// Discards the staging state of the failed work; a loss is sticky and the renderer is
    /// never used again, a declined request leaves it usable.
    pub(super) fn check_uncaptured_error(&mut self) -> Result<(), GpuFrameError> {
        let result = self.check_device_error();
        if let Err(error) = &result {
            self.settle_after_error(error);
        }
        result
    }

    /// What a failed turn leaves behind. [`GpuFrameError::DeviceLost`] poisons the renderer
    /// ([`Self::abandon_in_flight`]). [`GpuFrameError::Declined`] only drops the staging slots,
    /// which may still be mid-read (the next turn rebuilds them) and forgets the chunk timing of
    /// the rejected work; when the rejection is an out-of-memory error while the sorted or the
    /// staged engine grew its buffers, that engine's buffers are released and it is not used
    /// again by this renderer (see [`EngineMemory`]). Other errors are decisions made before any
    /// GPU work and leave the renderer as it is.
    pub(super) fn settle_after_error(&mut self, error: &GpuFrameError) {
        match error {
            GpuFrameError::DeviceLost(_) => self.abandon_in_flight(),
            GpuFrameError::Declined(detail) => {
                self.staging.fill_with(|| None);
                self.ns_per_tuple_ema = None;
                self.measured_chunk_tuples = None;
                self.timing_inherited = false;
                self.timing_owner = None;
                self.last_scene_key = None;
                match self.engine_memory.note_decline(detail) {
                    Some(GrowingEngine::Sorted) => {
                        tracing::warn!(
                            "the sorted wavefront ran out of device memory; this renderer \
                             takes another engine from now on"
                        );
                        self.release_sorted_buffers();
                    }
                    Some(GrowingEngine::Staged) => {
                        tracing::warn!(
                            "the staged megakernel ran out of device memory; this renderer \
                             takes another engine from now on"
                        );
                        self.release_staged_buffers();
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EngineMemory, GrowingEngine, is_out_of_memory};

    /// The text an out-of-memory error gets, as `declined_failure` hands it on (the prefix
    /// stripped).
    const OOM: &str = "[out of memory] Out of Memory";

    #[test]
    fn an_out_of_memory_decline_while_an_engine_grew_records_that_engine() {
        let mut memory = EngineMemory::default();
        assert!(memory.allows(GrowingEngine::Sorted) && memory.allows(GrowingEngine::Staged));
        memory.begin_chunk();
        memory.note_growth(GrowingEngine::Sorted);
        assert_eq!(memory.note_decline(OOM), Some(GrowingEngine::Sorted));
        assert!(!memory.allows(GrowingEngine::Sorted));
        assert!(
            memory.allows(GrowingEngine::Staged),
            "only the engine that grew is recorded"
        );
        // The same request declined again does not change the record.
        memory.begin_chunk();
        assert_eq!(memory.note_decline(OOM), None);
        assert!(!memory.allows(GrowingEngine::Sorted));
    }

    #[test]
    fn a_decline_that_is_not_out_of_memory_or_not_during_growth_records_nothing() {
        let mut memory = EngineMemory::default();
        memory.begin_chunk();
        memory.note_growth(GrowingEngine::Staged);
        assert_eq!(memory.note_decline("Validation Error: bind group"), None);
        assert!(memory.allows(GrowingEngine::Staged));
        // Growth was noted, then a new chunk started that grew nothing.
        memory.begin_chunk();
        assert_eq!(memory.note_decline(OOM), None);
        assert!(memory.allows(GrowingEngine::Staged));
        assert!(memory.allows(GrowingEngine::Sorted));
    }

    #[test]
    fn a_fresh_record_allows_every_engine() {
        // A re-acquired device builds a new renderer, whose record starts like this one.
        let mut failed = EngineMemory::default();
        failed.note_growth(GrowingEngine::Staged);
        let _ = failed.note_decline(OOM);
        assert!(!failed.allows(GrowingEngine::Staged));
        let fresh = EngineMemory::default();
        assert!(fresh.allows(GrowingEngine::Staged) && fresh.allows(GrowingEngine::Sorted));
    }

    #[test]
    fn out_of_memory_is_found_by_its_tag_not_by_wording() {
        assert!(is_out_of_memory(OOM));
        assert!(!is_out_of_memory("Out of Memory"));
        assert!(!is_out_of_memory(
            "Validation Error: out of memory in a label"
        ));
    }
}
