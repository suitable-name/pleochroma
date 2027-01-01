//! The pipeline behind a batch session.
//!
//! [`BatchPipeline`] is everything a session needs from the machinery that traces its batches,
//! so one session (admission, heartbeat, write timeout, linger, cancels, zones) serves a plain
//! worker's own lane and a coordinator's router alike. [`Pipeline`] is the local implementation:
//! the prep, CPU, collector and encoder threads of one connection.

use super::{
    Outgoing, Picture, QueuedBatch, StageJob, TraceEnv, Tracker,
    stream_impl::{SubmitWaker, spawn_stream},
};
use crate::{
    blocks::{
        thread_start::{SystemThreads, ThreadStarter},
        wake::{Wake, WakingSender},
    },
    cli::ComputeMode,
    serve::stream_hub::BatchSetup,
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::messages::{
    BatchDone, BatchItemDoneHeader, BatchItemFailed, LostLight, StreamEvent,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread::JoinHandle,
    time::Duration,
};

/// The encoder thread's body: turns each [`StageJob`] into its wire event, in order.
fn encode_stage(stage: &mpsc::Receiver<StageJob>, out: &WakingSender<Outgoing>) {
    while let Ok(job) = stage.recv() {
        let event = match job {
            StageJob::Picture(picture) => encode_picture(picture),
            StageJob::Failed {
                request_id,
                item_id,
                reason,
            } => (
                StreamEvent::BatchItemFailed(BatchItemFailed {
                    request_id,
                    item_id,
                    reason,
                }),
                None,
            ),
            StageJob::End {
                request_id,
                cancelled,
            } => (
                StreamEvent::BatchDone(BatchDone {
                    request_id,
                    cancelled,
                }),
                None,
            ),
        };
        if out.send(event).is_err() {
            return;
        }
    }
}

/// Tone-maps and PNG-encodes one traced picture with the function the viewer's own
/// preview path uses (`pleochroma::render_setup::encode_preview_png`).
pub(super) fn encode_picture(picture: Picture) -> Outgoing {
    let Picture {
        request_id,
        item_id,
        samples,
        width,
        height,
        accum,
        lost,
    } = picture;
    let png = catch_unwind(AssertUnwindSafe(|| {
        pleochroma::render_setup::encode_preview_png(width, height, &accum, samples)
    }))
    .ok()
    .flatten();
    png.map_or_else(
        || {
            (
                StreamEvent::BatchItemFailed(BatchItemFailed {
                    request_id,
                    item_id,
                    reason: "the picture could not be tone-mapped and encoded".to_owned(),
                }),
                None,
            )
        },
        |bytes| {
            (
                StreamEvent::BatchItemDone(BatchItemDoneHeader {
                    request_id,
                    item_id,
                    samples_done: samples,
                    payload_len: u32::try_from(bytes.len())
                        .expect("a PNG of a pixel-capped picture is far below 4 GiB"),
                    lost: LostLight::of_report(&lost, u64::from(width) * u64::from(height)),
                }),
                Some(bytes),
            )
        },
    )
}

/// What a batch session drives: the machinery that traces its batches and hands back the wire
/// events.
///
/// Every batch is [submitted](Self::submit) once, already validated and admitted; each of its
/// items is answered exactly once, and a batch's `BATCH_DONE` is the last event of that batch.
pub trait BatchPipeline: Send {
    /// Queues one admitted batch for tracing.
    fn submit(&mut self, batch: QueuedBatch);

    /// A `CANCEL` for `request_id` reached the session, which has already raised the batch's
    /// cancel flag. The local pipeline watches that flag itself, so it does nothing here.
    fn cancel(&mut self, request_id: u32);

    /// The session raised the cancel flag of one or every unfinished batch: wake whatever waits
    /// without a timer for a reason a raised flag ends (the local pipeline's prep thread waits
    /// for room at the stream hub). Called after each raise, by `cancel` and by the session's
    /// cancel of every batch. A pipeline that polls its flags needs nothing here.
    fn flags_raised(&self) {}

    /// Waits up to `wait` for the next event for the wire.
    ///
    /// # Errors
    ///
    /// [`RecvTimeoutError::Timeout`] when nothing arrived in time, and
    /// [`RecvTimeoutError::Disconnected`] when the pipeline ended with batches unfinished.
    fn recv_timeout(&self, wait: Duration) -> Result<Outgoing, RecvTimeoutError>;

    /// The next event for the wire if one is ready, without waiting.
    fn try_recv(&self) -> Option<Outgoing>;

    /// The sample total the wire heartbeat carries.
    #[must_use]
    fn heartbeat_total(&self) -> u32;

    /// The image rows the CPU tracer finished so far (monotone), which the wire heartbeat
    /// carries as `rows_done`: an item that runs long still shows progress between its ends.
    /// A pipeline that cannot count rows reports `0`.
    #[must_use]
    fn heartbeat_rows(&self) -> u64 {
        0
    }

    /// The sample total the render registry shows for this connection.
    #[must_use]
    fn status_total(&self) -> u32;

    /// Lets the pipeline end once its queues drain; waits for its threads when `join` (a clean
    /// session -- on an error path they are detached, since a wedged tracer must not keep the
    /// connection thread from returning).
    fn shutdown(self: Box<Self>, join: bool);
}

/// What a session's pipeline slot holds once the real pipeline was shut down: it takes nothing,
/// reports nothing and reads as an ended pipeline.
pub(super) struct ShutDown;

impl BatchPipeline for ShutDown {
    fn submit(&mut self, _batch: QueuedBatch) {}

    fn cancel(&mut self, _request_id: u32) {}

    fn recv_timeout(&self, _wait: Duration) -> Result<Outgoing, RecvTimeoutError> {
        Err(RecvTimeoutError::Disconnected)
    }

    fn try_recv(&self) -> Option<Outgoing> {
        None
    }

    fn heartbeat_total(&self) -> u32 {
        0
    }

    fn status_total(&self) -> u32 {
        0
    }

    fn shutdown(self: Box<Self>, _join: bool) {}
}

/// What a local [`Pipeline`] needs from its host: the machine's tracing resources.
pub struct PipelineEnv {
    /// The process's shared GPU backend.
    pub gpu: Arc<GpuBackend>,
    /// CPU tracer threads (`0` = all cores).
    pub threads: usize,
    /// `--only-gpu`/`--only-cpu`/hybrid for the own lane.
    pub compute_mode: ComputeMode,
}

/// The local pipeline: the stream threads (prep, CPU, collector), the encoder thread and the
/// channels around them.
pub struct Pipeline {
    /// To the stream threads; dropped to let every thread end.
    work: Option<mpsc::Sender<QueuedBatch>>,
    /// Everything for the wire, from the stream threads and the encoder.
    outgoing: mpsc::Receiver<Outgoing>,
    traced_total: Arc<AtomicU32>,
    traced_rows: Arc<AtomicU64>,
    threads: Vec<JoinHandle<()>>,
    /// The system refused one of the threads: the pipeline traces nothing.
    failed: bool,
    /// Wakes the prep thread's wait for room at the stream hub.
    waker: SubmitWaker,
}

/// Starts the thread `name` running `body` and keeps its handle in `threads`. `false` (and a log
/// line) when the system refuses the thread.
pub(super) fn start_thread<St, F>(
    starter: &St,
    threads: &mut Vec<JoinHandle<()>>,
    name: &str,
    body: F,
) -> bool
where
    St: ThreadStarter,
    F: FnOnce() + Send + 'static,
{
    match starter.start(name, body) {
        Ok(handle) => {
            threads.push(handle);
            true
        }
        Err(error) => {
            tracing::error!("could not start the batch thread `{name}`: {error}");
            false
        }
    }
}

impl Pipeline {
    /// Starts the threads of one connection's pipeline: the prep, CPU and collector threads (see
    /// `stream_impl`) and the encoder. `credits` is what the handshake granted.
    #[must_use]
    pub fn start(env: PipelineEnv, setup: &BatchSetup, credits: u16) -> Self {
        Self::start_with(&SystemThreads, env, setup, credits)
    }

    /// [`Self::start`] with the step that starts the threads given, so a test can have the
    /// system refuse one.
    #[must_use]
    pub(super) fn start_with<St: ThreadStarter>(
        starter: &St,
        env: PipelineEnv,
        setup: &BatchSetup,
        credits: u16,
    ) -> Self {
        Self::build(starter, env, setup, credits, None)
    }

    /// [`Self::start`] for a caller that sleeps on `wake` for this pipeline's events: `wake`
    /// is raised after each event and when a sender of events is gone.
    #[must_use]
    pub(crate) fn start_waking(
        env: PipelineEnv,
        setup: &BatchSetup,
        credits: u16,
        wake: &Arc<Wake>,
    ) -> Self {
        Self::build(&SystemThreads, env, setup, credits, Some(Arc::clone(wake)))
    }

    fn build<St: ThreadStarter>(
        starter: &St,
        env: PipelineEnv,
        setup: &BatchSetup,
        credits: u16,
        wake: Option<Arc<Wake>>,
    ) -> Self {
        let (work_tx, work_rx) = mpsc::channel::<QueuedBatch>();
        let (stage_tx, stage_rx) = mpsc::channel::<StageJob>();
        let (out_tx, out_rx) = mpsc::channel::<Outgoing>();
        let out = match wake {
            Some(wake) => WakingSender::waking(out_tx, wake),
            None => WakingSender::from(out_tx),
        };
        let traced_total = Arc::new(AtomicU32::new(0));
        let traced_rows = Arc::new(AtomicU64::new(0));
        let trace_env = TraceEnv {
            gpu: env.gpu,
            cpu: GpuBackend::disabled(),
            prefer_ray_gpu: env.compute_mode != ComputeMode::OnlyCpu,
            threads: env.threads,
            traced_total: Arc::clone(&traced_total),
            traced_rows: Arc::clone(&traced_rows),
            out: out.clone(),
            tracker: Arc::new(Tracker::new(stage_tx.clone())),
            stage: stage_tx,
        };
        let (mut threads, mut complete, waker) =
            spawn_stream(starter, trace_env, work_rx, setup, credits);
        complete &= start_thread(starter, &mut threads, "batch-encode", move || {
            encode_stage(&stage_rx, &out);
        });
        if !complete {
            tracing::error!(
                "the system refused a thread of a batch pipeline; its batches end with an error"
            );
        }
        Self {
            // Without every thread no batch can be traced: nothing is queued, and
            // `recv_timeout` reports the pipeline as ended so the session tells the viewer.
            work: complete.then_some(work_tx),
            outgoing: out_rx,
            traced_total,
            traced_rows,
            threads,
            failed: !complete,
            waker,
        }
    }
}

#[cfg(test)]
impl Pipeline {
    /// This pipeline with `waker` as the one its `flags_raised` calls (a test's recording one: no
    /// hub, no GPU).
    #[must_use]
    pub(super) fn with_hub_waker(mut self, waker: crate::serve::stream_hub::HubWaker) -> Self {
        self.waker = SubmitWaker::at(waker);
        self
    }
}

impl BatchPipeline for Pipeline {
    fn submit(&mut self, batch: QueuedBatch) {
        if let Some(work) = &self.work {
            let _ = work.send(batch);
        }
    }

    fn cancel(&mut self, _request_id: u32) {}

    fn flags_raised(&self) {
        self.waker.wake();
    }

    fn recv_timeout(&self, wait: Duration) -> Result<Outgoing, RecvTimeoutError> {
        if self.failed {
            return Err(RecvTimeoutError::Disconnected);
        }
        self.outgoing.recv_timeout(wait)
    }

    fn try_recv(&self) -> Option<Outgoing> {
        self.outgoing.try_recv().ok()
    }

    fn heartbeat_total(&self) -> u32 {
        self.traced_total.load(Ordering::Relaxed)
    }

    fn heartbeat_rows(&self) -> u64 {
        self.traced_rows.load(Ordering::Relaxed)
    }

    fn status_total(&self) -> u32 {
        self.traced_total.load(Ordering::Relaxed)
    }

    fn shutdown(mut self: Box<Self>, join: bool) {
        drop(self.work.take());
        if join {
            for handle in self.threads.drain(..) {
                let _ = handle.join();
            }
        }
    }
}
