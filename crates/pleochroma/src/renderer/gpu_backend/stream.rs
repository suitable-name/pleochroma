//! The streaming GPU pipeline: [`GpuBackend::open_stream`] and [`GpuStream`].
//!
//! A stream is one feeder thread that traces owned [`StreamItem`]s on the shared renderer.
//! It overlaps GPU work across picture boundaries and delivers outcomes in submission order.
//! [`StreamConfig::capacity`] limits all outstanding pictures, including unread outcomes.
//! Each stream reserves up to 512 MiB of accumulation storage before admitting pictures.
//! Zero-sample outcomes materialize their sums only when delivered.
//!
//! # Results
//!
//! A picture's sum is bit-identical to [`GpuBackend::try_accumulate_cancellable`] on that scene
//! alone: the samples go into a zeroed scratch sum owned by the picture, a chunk's ring slot and
//! size change only wall-clock behaviour, and the sum is handed over whole in
//! [`StreamOutcome::Done`].
//!
//! # The ring
//!
//! The renderer's output, readback and params buffers form a ring of `R` slots (three on a
//! discrete adapter, two on an integrated one, 2 to 4 through `StreamConfig::ring` or the
//! `PLEOCHROMA_STREAM_RING` environment variable read once). The ring belongs to the renderer, so
//! streams that share a backend should share their ring depth and timing mode; each stream
//! applies its own whenever it takes the renderer's turn. A stream cannot know its largest picture
//! up front: [`StreamConfig::size_hint`] sizes the ring at the start, and a picture that needs
//! more makes the feeder read every queued chunk back, grow the ring and go on (the ring barrier,
//! counted in [`StreamStats::ring_barriers`]). The ring never shrinks during a stream.
//!
//! # Fairness
//!
//! The feeder takes the same FIFO turns as every other caller of the backend. It keeps its turn
//! while nobody else waits, and after every `CHUNKS_PER_TURN` chunks it reads everything back and
//! rejoins the queue when a request is waiting; an idle stream holds no turn. A single-picture
//! request on the same backend therefore completes during a stream.
//!
//! # Loss, cancel, close
//!
//! A device loss, a timed-out chunk wait or a panic of the feeder fails every picture in flight
//! and queued with [`StreamOutcome::DeviceLost`] and closes the stream; the backend is lost until
//! its recovery succeeds, and [`GpuBackend::open_stream`] answers [`StreamUnavailable::Retired`]
//! meanwhile. A device that rejects the work ([`StreamOutcome::Declined`]) fails the pictures in
//! flight and the stream goes on. Each picture polls its own cancel flag before every chunk; a
//! cancelled picture's queued chunks are waited on and dropped. [`GpuStream::close`] aborts: the
//! picture being traced and its queued chunks finish, pictures not started are cancelled, and
//! outcomes not yet received are dropped, so receive every outcome first when they matter.

use std::{
    io,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::JoinHandle,
    time::Instant,
};

use glam::Vec3;

use super::GpuBackend;
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::gpu::frame::{PreparedPicture, TimingKeyMode},
};

mod engine;
mod feeder;
mod outcomes;
mod reservations;
use super::MAX_PICTURE_ACCUM_BYTES;
pub use outcomes::StreamReceiver;
use outcomes::{Completion, OutcomeSender, ReservedOutcome};
use reservations::{Admitted, Budget};
#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod tests;

/// The shallowest ring.
const RING_MIN: u8 = 2;
/// The deepest ring.
const RING_MAX: u8 = 4;

/// One picture for the stream. Owns everything; `Send` and `'static`.
pub struct StreamItem {
    /// The caller's key, echoed back in the picture's [`StreamOutcome`].
    pub id: u64,
    /// The CPU-prepared scene.
    pub picture: PreparedPicture,
    /// Absolute index of the first sample (see the parent module's "Sample-range additivity").
    pub first_sample: u32,
    /// Number of samples to trace.
    pub samples: u32,
    /// The picture's own cancel flag, polled before every chunk.
    pub cancel: Option<Arc<AtomicBool>>,
}

impl StreamItem {
    /// An item without a cancel flag.
    #[must_use]
    pub const fn new(id: u64, picture: PreparedPicture, first_sample: u32, samples: u32) -> Self {
        Self {
            id,
            picture,
            first_sample,
            samples,
            cancel: None,
        }
    }

    /// This item with its own cancel flag.
    #[must_use]
    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = Some(cancel);
        self
    }
}

impl std::fmt::Debug for StreamItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamItem")
            .field("id", &self.id)
            .field("first_sample", &self.first_sample)
            .field("samples", &self.samples)
            .finish_non_exhaustive()
    }
}

/// What became of one picture. Every submitted picture produces exactly one.
#[derive(Debug)]
pub enum StreamOutcome {
    /// Traced: `accum` holds the picture's `width * height` pixel sums, the same sums
    /// [`GpuBackend::try_accumulate_cancellable`] would have added into a zeroed buffer.
    Done {
        /// The item's `id`.
        id: u64,
        /// The summed XYZ of every pixel.
        accum: Vec<Vec3>,
        /// What this picture, and no other, lost to crystal boundary solves.
        lost: FrameSolveReport,
    },
    /// The GPU did not trace this picture; trace it on the CPU. `reason` is a `DECLINE_*` text.
    Declined {
        /// The item's `id`.
        id: u64,
        /// Why the GPU declined it.
        reason: &'static str,
    },
    /// The item's cancel flag was set (or the stream was closed) before it was done.
    Cancelled {
        /// The item's `id`.
        id: u64,
    },
    /// The device was lost before the picture was done; it may be traced on the CPU.
    DeviceLost {
        /// The item's `id`.
        id: u64,
    },
}

impl StreamOutcome {
    /// The `id` of the item this outcome answers.
    #[must_use]
    pub const fn id(&self) -> u64 {
        match self {
            Self::Done { id, .. }
            | Self::Declined { id, .. }
            | Self::Cancelled { id }
            | Self::DeviceLost { id } => *id,
        }
    }
}

/// How to open a stream. `StreamConfig::default()` is what a desktop preview wants.
#[derive(Clone, Copy, Debug)]
pub struct StreamConfig {
    /// Maximum outstanding pictures, including queued outcomes. `0` uses `2 * ring + 4`.
    pub capacity: usize,
    /// The ring depth, 2 to 4; `None` for the automatic choice (the environment override, else
    /// three on a discrete adapter and two on an integrated one).
    pub ring: Option<u8>,
    /// How the chunk timing is keyed; the stream default is [`TimingKeyMode::Coarse`].
    pub timing: TimingKeyMode,
    /// `(width, height, spp)` of the largest picture expected: sizes the ring at the start so
    /// the ring barrier never fires in a run of uniform pictures.
    pub size_hint: Option<(u32, u32, u32)>,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            capacity: 0,
            ring: None,
            timing: TimingKeyMode::Coarse,
            size_hint: None,
        }
    }
}

/// Why [`GpuBackend::open_stream`] cannot give a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamUnavailable {
    /// No GPU: a build without the feature, a disabled backend, or no adapter.
    NoGpu,
    /// The backend has work limits configured, which a stream does not honour.
    Limited,
    /// The device is lost and has not recovered yet.
    Retired,
}

impl std::fmt::Display for StreamUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoGpu => "no GPU is available for a stream",
            Self::Limited => "a GPU backend with work limits does not run streams",
            Self::Retired => "the GPU device is lost and has not recovered yet",
        })
    }
}

impl std::error::Error for StreamUnavailable {}

/// Why [`GpuStream::try_submit`] returned the item.
#[derive(Debug)]
pub enum TrySubmitError {
    /// The stream has no picture slot or remaining accumulation bytes.
    Full(Box<StreamItem>),
    /// A single picture exceeds the stream's accumulation byte budget.
    TooLarge(Box<StreamItem>),
    /// The stream is closed.
    Closed(Box<StreamItem>),
}

/// What a stream did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    /// Pictures traced (reported [`StreamOutcome::Done`]).
    pub pictures: u64,
    /// Chunks queued.
    pub chunks: u64,
    /// Nanoseconds the feeder waited on an empty input queue with nothing queued: GPU starvation.
    pub wait_ns: u64,
    /// Nanoseconds since the stream opened that were not that wait.
    pub busy_ns: u64,
    /// Times a bigger picture made the feeder read the queue back and grow the ring.
    pub ring_barriers: u64,
    /// Outcome transfers that failed because the receiver disconnected or the sink panicked.
    pub undelivered: u64,
}

/// The counters and flags a stream's handles and its feeder share.
struct StreamShared {
    /// Pictures counted by a submitter, taken out of the queue by the feeder.
    submitted: AtomicU64,
    taken: AtomicU64,
    budget: Arc<Budget>,
    pictures: AtomicU64,
    chunks: AtomicU64,
    wait_ns: AtomicU64,
    ring_barriers: AtomicU64,
    undelivered: AtomicU64,
    started: Instant,
}

impl StreamShared {
    fn new(capacity: usize, bytes: usize) -> Self {
        Self {
            submitted: AtomicU64::new(0),
            taken: AtomicU64::new(0),
            budget: Arc::new(Budget::new(capacity, bytes)),
            pictures: AtomicU64::new(0),
            chunks: AtomicU64::new(0),
            wait_ns: AtomicU64::new(0),
            ring_barriers: AtomicU64::new(0),
            undelivered: AtomicU64::new(0),
            started: Instant::now(),
        }
    }

    fn snapshot(&self) -> StreamStats {
        let wait_ns = self.wait_ns.load(Ordering::Relaxed);
        let total = u64::try_from(self.started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        StreamStats {
            pictures: self.pictures.load(Ordering::Relaxed),
            chunks: self.chunks.load(Ordering::Relaxed),
            wait_ns,
            busy_ns: total.saturating_sub(wait_ns),
            ring_barriers: self.ring_barriers.load(Ordering::Relaxed),
            undelivered: self.undelivered.load(Ordering::Relaxed),
        }
    }

    /// Pictures submitted and not yet taken by the feeder.
    fn queue_len(&self) -> u64 {
        let submitted = self.submitted.load(Ordering::Relaxed);
        submitted.saturating_sub(self.taken.load(Ordering::Relaxed))
    }

    fn submit(
        &self,
        tx: &Sender<Admitted>,
        item: StreamItem,
        blocking: bool,
    ) -> Result<(), TrySubmitError> {
        self.budget.submit(tx, item, blocking, || {
            self.submitted.fetch_add(1, Ordering::Relaxed);
        })
    }
}

/// A cloneable handle that submits to one stream from any thread.
#[derive(Clone)]
pub struct StreamSubmitter {
    tx: Sender<Admitted>,
    shared: Arc<StreamShared>,
}

impl StreamSubmitter {
    /// Queues a picture without waiting for capacity.
    ///
    /// # Errors
    ///
    /// Returns the item in [`TrySubmitError`] when admission fails.
    pub fn submit(&self, item: StreamItem) -> Result<(), TrySubmitError> {
        self.shared.submit(&self.tx, item, false)
    }

    /// Queues a picture without waiting for capacity.
    ///
    /// # Errors
    ///
    /// Returns the item in [`TrySubmitError`] when admission fails.
    pub fn try_submit(&self, item: StreamItem) -> Result<(), TrySubmitError> {
        self.submit(item)
    }

    /// Waits for admission while another thread receives outcomes or a sink handles them.
    /// A sink submitting to its own stream receives backpressure without waiting.
    ///
    /// # Errors
    ///
    /// Returns the item in [`TrySubmitError`] if it cannot be admitted.
    pub fn submit_blocking(&self, item: StreamItem) -> Result<(), TrySubmitError> {
        self.shared.submit(&self.tx, item, true)
    }
}

/// An open stream: submit pictures, receive their outcomes.
///
/// Dropping it closes it like [`Self::close`].
pub struct GpuStream {
    tx: Sender<Admitted>,
    outcomes: StreamReceiver,
    shared: Arc<StreamShared>,
    handle: Option<JoinHandle<()>>,
}

/// Where a stream posts its outcomes instead of its own channel (see
/// [`GpuBackend::open_stream_with_sink`]).
///
/// The sink is called on the feeder thread in submission order after releasing the renderer
/// lock and turn. The feeder releases each picture's reservation at transfer. If a call panics,
/// the feeder closes admission and attempts to deliver the remaining dispositions in order.
/// The feeder drops the sink when the stream ends.
pub trait OutcomeSink: Send + Sync {
    /// Takes one outcome.
    fn post(&self, outcome: StreamOutcome);
}

impl GpuStream {
    /// Starts a feeder thread running `run` over a queue of `capacity` pictures.
    ///
    /// The outcomes are posted to `sink` when there is one. A stream with a sink has no outcome
    /// channel: [`Self::outcomes`] is closed from the start.
    fn launch_with<F>(
        capacity: usize,
        sink: Option<Arc<dyn OutcomeSink>>,
        run: F,
    ) -> io::Result<Self>
    where
        F: FnOnce(Receiver<Admitted>, OutcomeSender, Arc<StreamShared>) + Send + 'static,
    {
        Self::launch_with_budget(capacity, MAX_PICTURE_ACCUM_BYTES, sink, run)
    }

    fn launch_with_budget<F>(
        capacity: usize,
        bytes: usize,
        sink: Option<Arc<dyn OutcomeSink>>,
        run: F,
    ) -> io::Result<Self>
    where
        F: FnOnce(Receiver<Admitted>, OutcomeSender, Arc<StreamShared>) + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(StreamShared::new(capacity, bytes));
        let (outcome_tx, outcomes) = OutcomeSender::new(sink, &shared);
        let feeder_shared = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name("pleochroma-gpu-stream".to_string())
            .spawn(move || {
                feeder_shared.budget.set_feeder();
                run(rx, outcome_tx, feeder_shared);
            })?;
        Ok(Self {
            tx,
            outcomes,
            shared,
            handle: Some(handle),
        })
    }

    /// Queues a picture without waiting, so the caller can continue receiving outcomes.
    ///
    /// # Errors
    ///
    /// Returns the item in [`TrySubmitError`] when admission fails.
    pub fn submit(&self, item: StreamItem) -> Result<(), TrySubmitError> {
        self.shared.submit(&self.tx, item, false)
    }

    /// Queues a picture without waiting for capacity.
    ///
    /// # Errors
    ///
    /// Returns the item in [`TrySubmitError`] when admission fails.
    pub fn try_submit(&self, item: StreamItem) -> Result<(), TrySubmitError> {
        self.submit(item)
    }

    /// A handle that submits to this stream from other threads.
    #[must_use]
    pub fn submitter(&self) -> StreamSubmitter {
        StreamSubmitter {
            tx: self.tx.clone(),
            shared: Arc::clone(&self.shared),
        }
    }

    /// The outcomes, one per submitted picture, in submission order. A stream opened with
    /// [`GpuBackend::open_stream_with_sink`] posts them to its sink instead: this receiver is
    /// closed from the start.
    #[must_use]
    pub const fn outcomes(&self) -> &StreamReceiver {
        &self.outcomes
    }

    /// Transfers the outcome receiver to another owner. Dropping it closes admission.
    #[must_use]
    pub fn take_outcomes(&mut self) -> StreamReceiver {
        std::mem::take(&mut self.outcomes)
    }

    /// What the stream did so far.
    #[must_use]
    pub fn stats(&self) -> StreamStats {
        self.shared.snapshot()
    }

    /// Closes the stream and returns its statistics; see the module's "Loss, cancel, close".
    #[must_use]
    pub fn close(mut self) -> StreamStats {
        self.shut_down()
    }

    fn shut_down(&mut self) -> StreamStats {
        self.shared.budget.close(true);
        if let Some(handle) = self.handle.take()
            && handle.thread().id() != std::thread::current().id()
        {
            // The feeder catches its own panics, so a join error has nothing more to tell.
            let _ = handle.join();
        }
        self.shared.snapshot()
    }
}

impl Drop for GpuStream {
    fn drop(&mut self) {
        if self.handle.is_some() {
            let _ = self.shut_down();
        }
    }
}

/// The ring depth from `PLEOCHROMA_STREAM_RING`, 2 to 4, read once.
pub(super) fn env_ring() -> Option<u8> {
    static RING: OnceLock<Option<u8>> = OnceLock::new();
    *RING.get_or_init(|| {
        std::env::var("PLEOCHROMA_STREAM_RING")
            .ok()
            .and_then(|text| text.trim().parse::<u8>().ok())
            .filter(|ring| (RING_MIN..=RING_MAX).contains(ring))
    })
}

impl GpuBackend {
    /// Opens a stream over this backend's renderer: see the module documentation. The stream
    /// allocates its own picture buffers, so there is no caller length to check.
    ///
    /// # Errors
    ///
    /// [`StreamUnavailable::NoGpu`] without a renderer (or when the feeder thread cannot start),
    /// [`StreamUnavailable::Limited`] when work limits are configured,
    /// [`StreamUnavailable::Retired`] while the device is lost and recovery has not succeeded.
    pub fn open_stream(
        self: &Arc<Self>,
        cfg: StreamConfig,
    ) -> Result<GpuStream, StreamUnavailable> {
        self.open_stream_inner(cfg, None)
    }

    /// [`Self::open_stream`] with every outcome posted to `sink` (on the feeder thread) instead
    /// of the stream's own channel, so one blocking wait of the caller can end on an outcome or
    /// on anything else the caller posts into the same place. The sink is dropped when the
    /// feeder ends.
    ///
    /// # Errors
    ///
    /// As [`Self::open_stream`].
    pub fn open_stream_with_sink(
        self: &Arc<Self>,
        cfg: StreamConfig,
        sink: Arc<dyn OutcomeSink>,
    ) -> Result<GpuStream, StreamUnavailable> {
        self.open_stream_inner(cfg, Some(sink))
    }

    fn open_stream_inner(
        self: &Arc<Self>,
        cfg: StreamConfig,
        sink: Option<Arc<dyn OutcomeSink>>,
    ) -> Result<GpuStream, StreamUnavailable> {
        if self.renderer.is_none() {
            return Err(StreamUnavailable::NoGpu);
        }
        if self.configured_limits().is_some() {
            return Err(StreamUnavailable::Limited);
        }
        if self.lost.load(Ordering::Acquire) && !self.try_recover() {
            return Err(StreamUnavailable::Retired);
        }
        let ring = cfg
            .ring
            .map(|ring| ring.clamp(RING_MIN, RING_MAX))
            .or_else(env_ring)
            .unwrap_or_else(|| self.stream_ring_default());
        let capacity = if cfg.capacity == 0 {
            2 * usize::from(ring) + 4
        } else {
            cfg.capacity
        };
        let backend = Arc::clone(self);
        let params = engine::StreamParams {
            ring,
            timing: cfg.timing,
            hint: cfg.size_hint,
        };
        GpuStream::launch_with(capacity, sink, move |rx, tx, shared| {
            engine::run(&backend, params, rx, tx, shared);
        })
        .map_err(|error| {
            tracing::error!("the GPU stream feeder thread could not start: {error}");
            StreamUnavailable::NoGpu
        })
    }
}
