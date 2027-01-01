//! Preserve the first device error through submission and readback failures.
//!
//! Two kinds of error reach the renderer. A validation or out-of-memory error rejects the
//! request that caused it ([`GpuFrameError::Declined`]); the device and this renderer stay in
//! use. Everything else (a device loss, an internal error) is [`GpuFrameError::DeviceLost`] and
//! is sticky: the renderer is discarded.

use glam::Vec3;

use super::{GpuFrameError, renderer::GpuFrameRenderer};
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::gpu::{
        compute::ComputeWaitError,
        context::{GpuFailure, OUT_OF_MEMORY_TAG},
    },
};

/// The frame renderer's error for a classified device failure.
pub(super) fn frame_error(failure: GpuFailure) -> GpuFrameError {
    match failure {
        GpuFailure::Declined(detail) => GpuFrameError::Declined(detail),
        GpuFailure::Lost(detail) => GpuFrameError::DeviceLost(detail),
    }
}

/// An early exit of a chunk that a test can fail.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultedExit {
    /// The readback copy was not submitted.
    Copy,
    /// The wait for the mapped copy failed.
    Map,
    /// The creation mapping of a path cache slab cannot be written.
    SlabMap,
}

/// Test seam of one renderer: at this exit of the next chunk the device records the text (an
/// empty text records nothing) and the operation fails.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) type ExitFault = std::sync::Mutex<Option<(FaultedExit, String)>>;

/// An engine that grows buffers for a chunk and that the plain megakernel can stand in for.
///
/// Native only: the web build runs neither engine.
#[cfg(not(target_arch = "wasm32"))]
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
///
/// Native only: the web build runs neither engine.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct EngineMemory {
    /// The engine whose buffers the latest chunk preparation grew.
    growing: Option<GrowingEngine>,
    /// The sorted wavefront could not allocate.
    sorted_failed: bool,
    /// The staged megakernel could not allocate.
    staged_failed: bool,
}

#[cfg(not(target_arch = "wasm32"))]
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

/// Ends a frame that summed into the scratch `sums`: on `Ok` they are added to `accum`, on `Err`
/// `accum` stays as the caller passed it. A caller that retries the same sample range elsewhere
/// (the CPU tracer after a failed GPU frame) therefore never counts a pixel twice.
pub(super) fn merge_frame_sums<T>(
    accum: &mut [Vec3],
    sums: &[Vec3],
    outcome: Result<T, GpuFrameError>,
) -> Result<T, GpuFrameError> {
    if outcome.is_ok() {
        for (total, sum) in accum.iter_mut().zip(sums) {
            *total += *sum;
        }
    }
    outcome
}

/// What the error scopes of one chunk of the browser path caught: out of memory (taking
/// precedence, tagged like the uncaptured handler's text) or a validation error decline the
/// request ([`GpuFrameError::Declined`]); the device stays in use. `Ok` when nothing was caught.
#[cfg(any(target_arch = "wasm32", test))]
pub(super) fn scope_decline(
    exhausted: Option<String>,
    invalid: Option<String>,
) -> Result<(), GpuFrameError> {
    match (exhausted, invalid) {
        (Some(text), _) => Err(GpuFrameError::Declined(format!(
            "{OUT_OF_MEMORY_TAG}{text}"
        ))),
        (None, Some(text)) => Err(GpuFrameError::Declined(text)),
        (None, None) => Ok(()),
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
        self.ctx
            .take_declined_failure()
            .map_or(Ok(()), |failure| Err(frame_error(failure)))
    }

    /// The error of a failed submission, copy, wait or map: what the device recorded decides
    /// (a refused request stays recoverable, a loss stays a loss); with nothing recorded it is
    /// [`GpuFrameError::DeviceLost`] with `error` as the text.
    pub(crate) fn operation_failed(&self, error: &ComputeWaitError) -> GpuFrameError {
        frame_error(self.ctx.classify_failed_operation(&error.to_string()))
    }

    /// Arms the exit fault of this renderer's next chunk (tests).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn arm_exit_fault(&self, at: FaultedExit, record: &str) {
        *self
            .test_exit_fault
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((at, record.to_owned()));
    }

    /// `outcome`, or, when a fault is armed for `exit`, the failure that exit reports after the
    /// device has recorded the fault's text (tests).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn faulted<T>(
        &self,
        exit: FaultedExit,
        outcome: Result<T, ComputeWaitError>,
    ) -> Result<T, ComputeWaitError> {
        let armed = self
            .test_exit_fault
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_if(|(at, _)| *at == exit);
        let Some((_, record)) = armed else {
            return outcome;
        };
        if !record.is_empty() {
            self.ctx.record_test_failure(record);
        }
        Err(match exit {
            FaultedExit::Copy | FaultedExit::SlabMap => ComputeWaitError::NotSubmitted,
            FaultedExit::Map => ComputeWaitError::MapTimeout,
        })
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
        // The failed request's sums are discarded, and its losses with them.
        self.lost = FrameSolveReport::default();
        match error {
            GpuFrameError::DeviceLost(_) => self.abandon_in_flight(),
            GpuFrameError::Declined(detail) => {
                self.staging.fill_with(|| None);
                self.ns_per_tuple_ema = None;
                self.measured_chunk_tuples = None;
                self.timing_inherited = false;
                self.timing_owner = None;
                self.last_scene_key = None;
                // An out-of-memory decline keeps its pipelines (the engine that grew is retired
                // below); any other rejection may have come from a pipeline the device refused,
                // which cannot be told from the valid ones, so all are built again.
                if !is_out_of_memory(detail) {
                    self.forget_pipelines_after_decline();
                }
                #[cfg(not(target_arch = "wasm32"))]
                self.retire_growing_engine(detail);
            }
            _ => {}
        }
    }

    /// Releases the buffers of the engine that grew them when `detail` is an out-of-memory
    /// decline, and records the engine as failed.
    #[cfg(not(target_arch = "wasm32"))]
    fn retire_growing_engine(&mut self, detail: &str) {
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
}

#[cfg(test)]
mod tests {
    use super::{
        EngineMemory, GpuFrameError, GrowingEngine, is_out_of_memory, merge_frame_sums,
        scope_decline,
    };
    use glam::Vec3;

    /// An error an error scope caught on a chunk of the browser path declines the frame
    /// (the device is kept); out of memory carries its tag and wins over a validation error, and
    /// no caught error is `Ok`, so a rejected dispatch is never summed and reported well.
    #[test]
    fn a_caught_chunk_error_declines_the_frame_and_out_of_memory_wins() {
        assert!(scope_decline(None, None).is_ok());
        assert!(matches!(
            scope_decline(None, Some("bad bind group".to_owned())),
            Err(GpuFrameError::Declined(text)) if text == "bad bind group"
        ));
        let both = scope_decline(Some("no memory".to_owned()), Some("bad".to_owned()));
        assert!(matches!(
            both,
            Err(GpuFrameError::Declined(ref text)) if is_out_of_memory(text) && text.contains("no memory")
        ));
    }

    /// A frame that ends in an error leaves the caller's `accum` as it was, so a retry of
    /// the same sample range elsewhere cannot count the drained chunks twice; a frame that ends
    /// well adds its sums.
    #[test]
    fn a_failed_frame_leaves_accum_untouched_and_a_finished_one_adds_its_sums() {
        let start = vec![Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO];
        let sums = [Vec3::new(0.5, 0.5, 0.5), Vec3::new(4.0, 0.0, 1.0)];

        let mut failed = start.clone();
        let lost: Result<(), GpuFrameError> = Err(GpuFrameError::DeviceLost("lost".to_owned()));
        assert!(merge_frame_sums(&mut failed, &sums, lost).is_err());
        assert_eq!(
            failed, start,
            "the chunks drained before the error must not stay in accum"
        );

        let mut done = start;
        assert!(merge_frame_sums(&mut done, &sums, Ok(())).is_ok());
        assert_eq!(
            done,
            vec![Vec3::new(1.5, 2.5, 3.5), Vec3::new(4.0, 0.0, 1.0)]
        );
    }

    /// What marks the text of an out-of-memory error, as `declined_failure` hands it on (the
    /// prefix stripped): the tag `declined_message` puts first, not wgpu's wording.
    const OOM: &str = crate::renderer::gpu::context::OUT_OF_MEMORY_TAG;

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
