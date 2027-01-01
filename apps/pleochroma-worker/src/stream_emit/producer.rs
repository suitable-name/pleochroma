//! The producer side of [`super::run_stream_with`]: whatever fills a streamed request's
//! samples on its own thread while the emitter owns the socket.
//!
//! [`super::run_stream`] (a plain worker, or a coordinator's own lane served directly)
//! produces with the local tracer (`super::tracer::run_tracer`). A coordinator job
//! produces with a lane pool over joined workers and its own lane, handing each finished
//! chunk to [`ProducerSink::add_chunk`] -- chunks that are NOT contiguous with each other,
//! which is why a coordinator `FRAME` carries a set of samples (`first_sample =
//! request.first_sample`, `samples` exact), see `pleochroma_net`'s `FrameHeader` docs.

use super::tracer::{SharedState, TracerJob, run_tracer};
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::gpu_backend::GpuBackend};
use pleochroma_net::messages::{ErrorMsg, LostLight, error_codes};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

/// What a streamed request turns into at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Radiance: `FRAME`/`PREVIEW` per the request's `TransferMode`, or `DISPLAY_FRAME`s
    /// for `TransferMode::DisplayOnly`; then `DONE`.
    Radiance,
    /// A `FinalImageRequest`: `PROGRESS` heartbeats, then one `FINAL_IMAGE` (always a PNG
    /// tone-mapped into this color space by
    /// `pleochroma::renderer::tonemap::tonemap_accumulation`), then `DONE`.
    FinalImage(pleochroma::color::ColorSpace),
}

/// How a producer ended, for [`ProducerSink::finish`].
#[derive(Debug)]
pub enum ProducerOutcome {
    /// Every requested sample was added. `final_total`, when given, is the producer's own
    /// sum of the whole request (merged in chunk order; each chunk's own sum comes from
    /// timing-adaptive sub-batches, so it is deterministic in the merge order, not bit for bit
    /// between runs) and replaces the emitter's arrival-order running total for the final
    /// output.
    Complete {
        /// The whole request's summed radiance, `width * height` long.
        final_total: Option<Vec<Vec3>>,
        /// Samples of a `FinalImageRequest`'s viewer-reserved range this producer rendered
        /// itself because the viewer's contribution was late or invalid. `0` for every
        /// `RENDER` and for a `FinalImageRequest` with no reserved share.
        reclaimed_samples: u32,
    },
    /// Stopped because the cancel flag was raised (the emitter then answers
    /// `DONE { cancelled: true }`). Reported as an internal failure if the flag was NOT
    /// raised -- a producer must never stop short silently.
    Cancelled,
    /// The coordinator ended the request itself (a newer live-view request of the same viewer
    /// replaced it): the emitter answers exactly as for a viewer `CANCEL`,
    /// `DONE { cancelled: true }` with nothing further, though the cancel flag was not raised.
    Replaced,
    /// The request cannot complete: the emitter sends this as a stream `ERROR` and no
    /// `DONE`.
    Failed(ErrorMsg),
}

/// A producer's handle on one streamed request: add chunks, watch for cancellation,
/// finish. Dropping it without [`Self::finish`] (a panic on the producer thread) ends
/// the stream as a trace panic, so the emitter never waits forever.
pub struct ProducerSink {
    state: Arc<Mutex<SharedState>>,
    cancel: Arc<AtomicBool>,
    progress: mpsc::Sender<()>,
    /// The request's `first_sample`: the anchor every coordinator `FRAME` names.
    anchor: u32,
    pixels: usize,
}

impl ProducerSink {
    pub(super) const fn new(
        state: Arc<Mutex<SharedState>>,
        cancel: Arc<AtomicBool>,
        progress: mpsc::Sender<()>,
        anchor: u32,
        pixels: usize,
    ) -> Self {
        Self {
            state,
            cancel,
            progress,
            anchor,
            pixels,
        }
    }

    /// Whether the emitter has asked the producer to stop (a viewer `CANCEL`, a
    /// pipelined request, a closed connection, or a transport error).
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Registers `hook` to be called, on the emitter's thread, whenever the cancel flag is
    /// raised (a viewer `CANCEL`, a pipelined request, a closed connection, a transport error,
    /// a stalled producer), so a producer that sleeps on something of its own wakes without
    /// polling [`Self::is_cancelled`]. A flag that is already raised calls it at once. The hook
    /// must be quick and must not take the sink's own locks. One hook per sink: a later call
    /// replaces it.
    pub fn on_cancel(&self, hook: impl Fn() + Send + Sync + 'static) {
        let hook: Arc<dyn Fn() + Send + Sync> = Arc::new(hook);
        crate::blocks::lock::lock(&self.state).cancel_hook = Some(Arc::clone(&hook));
        if self.is_cancelled() {
            hook();
        }
    }

    /// Keeps `hold` until this request's stream is over, not merely until the producer
    /// returns: the emitter still holds frame buffers then, so what pays for them (a
    /// coordinator job's memory reservation) must not go back with the producer.
    pub fn hold_until_emitted(&self, hold: impl Send + 'static) {
        crate::blocks::lock::lock(&self.state).held_until_emitted = Some(Box::new(hold));
    }

    /// Folds one finished chunk into the pending delta and the progress count, and wakes
    /// the emitter.
    ///
    /// `sum` is `width * height` long and covers `done` samples, which lost `lost` to failed
    /// field solves. A wrongly sized `sum` or an empty chunk is ignored.
    pub fn add_chunk(&self, done: u32, sum: &[Vec3], lost: LostLight) {
        if done == 0 || sum.len() != self.pixels {
            return;
        }
        let mut report = FrameSolveReport::default();
        lost.add_to(&mut report);
        let mut guard = crate::blocks::lock::lock(&self.state);
        guard.pending_delta.add_set(self.anchor, done, sum);
        guard.pending_delta.add_lost(report);
        guard.samples_done += done;
        drop(guard);
        let _ = self.progress.send(());
    }

    /// Ends production with `outcome` (see [`ProducerOutcome`]) and wakes the emitter.
    pub fn finish(self, outcome: ProducerOutcome) {
        let cancelled = self.is_cancelled();
        let mut guard = crate::blocks::lock::lock(&self.state);
        match outcome {
            ProducerOutcome::Complete {
                final_total,
                reclaimed_samples,
            } => {
                guard.final_total = final_total.filter(|t| t.len() == self.pixels);
                guard.reclaimed_samples = reclaimed_samples;
            }
            ProducerOutcome::Cancelled if cancelled => {}
            ProducerOutcome::Cancelled => {
                guard.failed = Some(ErrorMsg {
                    code: error_codes::TRACE_PANIC,
                    message: "internal error: the request stopped before it completed".to_string(),
                    // Stamped with the request id by `emitter::finished_outcome`.
                    request_id: None,
                });
            }
            ProducerOutcome::Replaced => guard.replaced = true,
            ProducerOutcome::Failed(error) => guard.failed = Some(error),
        }
        guard.finished = true;
        drop(guard);
        let _ = self.progress.send(());
    }

    /// The local tracer as the producer (a plain worker's request, or a coordinator's
    /// own lane served directly): see [`run_tracer`].
    pub(super) fn run_tracer(self, job: &TracerJob, gpu: &GpuBackend) {
        run_tracer(job, gpu, &self.state, &self.cancel, &self.progress);
    }
}

/// Calls the hook the producer registered with [`ProducerSink::on_cancel`], if any. The
/// emitter calls it right after it raises the cancel flag.
pub(super) fn fire_cancel_hook(state: &Mutex<SharedState>) {
    let hook = crate::blocks::lock::lock(state).cancel_hook.clone();
    if let Some(hook) = hook {
        hook();
    }
}

/// A watched request keeps the split it starts on for the whole job; see
/// [`TracerJob::hold_split`].
#[cfg(test)]
fn holds_split_for_test() -> bool {
    crate::test_support::trace::observed::probe().is_some()
}

/// Production never holds a split.
#[cfg(not(test))]
const fn holds_split_for_test() -> bool {
    false
}

/// The local tracer as a [`super::run_stream_with`] producer for `request`: what
/// [`super::run_stream`] streams, usable with any [`Output`].
pub fn local_tracer(
    request: &pleochroma_net::messages::RenderRequest,
    threads: usize,
    gpu: &Arc<GpuBackend>,
    compute_mode: crate::cli::ComputeMode,
) -> impl FnOnce(ProducerSink) + Send + 'static {
    let job = TracerJob {
        // The pose is applied here, once per request, after validation.
        scene: crate::render_core::pose::posed_scene(&request.scene).into_owned(),
        first_sample: request.first_sample,
        samples: request.samples,
        threads,
        compute_mode,
        // The map is built once for this request, at the quality its intent picks: the live
        // viewport (`Interactive`) sums this worker's samples with its own local half, which
        // uses the Preview map, so both must; a batch/final request takes the Final map.
        pin: Arc::new(crate::assets::TrayPin::new(Some(request.intent))),
        subbatch: super::sizing::subbatch_target(request.stream.transfer_mode),
        seeds: super::sizing::SubbatchSeeds::process(),
        hold_split: holds_split_for_test(),
    };
    let gpu = Arc::clone(gpu);
    #[cfg(test)]
    let (observer, probe) = {
        use crate::test_support::trace::observed;
        (observed::current(), observed::probe())
    };
    #[cfg(test)]
    let injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::current();
    move |sink| {
        #[cfg(test)]
        {
            use crate::test_support::trace::observed;
            crate::blocks::lock::lock(&sink.state).probe = probe;
            observed::install(observer);
            observed::note(observed::Event::Request(job.first_sample, job.samples));
        }
        #[cfg(test)]
        let _injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::inherit(injected);
        sink.run_tracer(&job, &gpu);
    }
}

impl Drop for ProducerSink {
    fn drop(&mut self) {
        let mut guard = crate::blocks::lock::lock(&self.state);
        if !guard.finished {
            guard.finished = true;
            guard.panicked = true;
            drop(guard);
            let _ = self.progress.send(());
        }
    }
}
