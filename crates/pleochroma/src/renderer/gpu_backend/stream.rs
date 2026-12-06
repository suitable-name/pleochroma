//! The streaming GPU pipeline: [`GpuBackend::open_stream`] and [`GpuStream`].
//!
//! A stream is one long-lived feeder thread that takes owned pictures
//! ([`StreamItem`], prepared on any thread with
//! [`PreparedPicture::build`](crate::renderer::gpu::frame::PreparedPicture::build)) from a bounded
//! queue and traces them back to back on the shared renderer, keeping `R` chunks queued across
//! picture boundaries. Each picture comes out as a [`StreamOutcome`] the moment it completes, in
//! submission order; there is no waiting for a batch to end.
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
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::JoinHandle,
    time::Instant,
};

use glam::Vec3;

use super::GpuBackend;
use crate::renderer::gpu::frame::{PreparedPicture, TimingKeyMode};

mod engine;
mod feeder;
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
    /// Length of the bounded input queue; `0` for the default of `2 * ring + 4`.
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

/// The stream is closed: nothing more can be submitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamClosed;

impl std::fmt::Display for StreamClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the GPU stream is closed")
    }
}

impl std::error::Error for StreamClosed {}

/// Why [`GpuStream::try_submit`] returned the item.
#[derive(Debug)]
pub enum TrySubmitError {
    /// The input queue is full.
    Full(Box<StreamItem>),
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
}

/// The counters and flags a stream's handles and its feeder share.
struct StreamShared {
    /// Pictures counted by a submitter, taken out of the queue by the feeder: see `submit_on`.
    submitted: AtomicU64,
    taken: AtomicU64,
    /// The feeder ended: nothing is accepted any more.
    dead: AtomicBool,
    /// `close` was called: the feeder cancels what it has not started.
    shutdown: AtomicBool,
    pictures: AtomicU64,
    chunks: AtomicU64,
    wait_ns: AtomicU64,
    ring_barriers: AtomicU64,
    started: Instant,
}

impl StreamShared {
    fn new() -> Self {
        Self {
            submitted: AtomicU64::new(0),
            taken: AtomicU64::new(0),
            dead: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            pictures: AtomicU64::new(0),
            chunks: AtomicU64::new(0),
            wait_ns: AtomicU64::new(0),
            ring_barriers: AtomicU64::new(0),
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
        }
    }

    /// Pictures submitted and not yet taken by the feeder.
    fn queue_len(&self) -> u64 {
        let submitted = self.submitted.load(Ordering::Relaxed);
        submitted.saturating_sub(self.taken.load(Ordering::Relaxed))
    }

    /// Whether the stream takes no more pictures.
    fn is_closed(&self) -> bool {
        self.dead.load(Ordering::SeqCst) || self.shutdown.load(Ordering::SeqCst)
    }
}

/// Queues `item`, blocking while the queue is full.
///
/// The picture is counted before it is sent and the counter is rolled back when it is not queued,
/// so a feeder that ends waits for exactly the pictures that are on their way and answers each.
fn submit_on(
    tx: &SyncSender<StreamItem>,
    shared: &StreamShared,
    item: StreamItem,
) -> Result<(), StreamClosed> {
    shared.submitted.fetch_add(1, Ordering::SeqCst);
    if shared.is_closed() || tx.send(item).is_err() {
        shared.submitted.fetch_sub(1, Ordering::SeqCst);
        return Err(StreamClosed);
    }
    Ok(())
}

/// [`submit_on`] without blocking: a full or closed queue hands the item back.
fn try_submit_on(
    tx: &SyncSender<StreamItem>,
    shared: &StreamShared,
    item: StreamItem,
) -> Result<(), TrySubmitError> {
    shared.submitted.fetch_add(1, Ordering::SeqCst);
    if shared.is_closed() {
        shared.submitted.fetch_sub(1, Ordering::SeqCst);
        return Err(TrySubmitError::Closed(Box::new(item)));
    }
    tx.try_send(item).map_err(|error| {
        shared.submitted.fetch_sub(1, Ordering::SeqCst);
        match error {
            TrySendError::Full(item) => TrySubmitError::Full(Box::new(item)),
            TrySendError::Disconnected(item) => TrySubmitError::Closed(Box::new(item)),
        }
    })
}

/// A cloneable handle that submits to one stream from any thread.
#[derive(Clone)]
pub struct StreamSubmitter {
    tx: SyncSender<StreamItem>,
    shared: Arc<StreamShared>,
}

impl StreamSubmitter {
    /// Queues `item`, blocking while the queue is full (backpressure).
    ///
    /// # Errors
    ///
    /// [`StreamClosed`] when the stream was closed or ended; the item is dropped.
    pub fn submit(&self, item: StreamItem) -> Result<(), StreamClosed> {
        submit_on(&self.tx, &self.shared, item)
    }

    /// Queues `item` unless the queue is full or the stream is closed.
    ///
    /// # Errors
    ///
    /// [`TrySubmitError::Full`] or [`TrySubmitError::Closed`], each returning the item.
    pub fn try_submit(&self, item: StreamItem) -> Result<(), TrySubmitError> {
        try_submit_on(&self.tx, &self.shared, item)
    }
}

/// An open stream: submit pictures, receive their outcomes.
///
/// Dropping it closes it like [`Self::close`].
pub struct GpuStream {
    tx: SyncSender<StreamItem>,
    outcomes: Receiver<StreamOutcome>,
    shared: Arc<StreamShared>,
    handle: Option<JoinHandle<()>>,
}

impl GpuStream {
    /// Starts a feeder thread running `run` over a queue of `capacity` pictures.
    fn launch<F>(capacity: usize, run: F) -> io::Result<Self>
    where
        F: FnOnce(Receiver<StreamItem>, mpsc::Sender<StreamOutcome>, Arc<StreamShared>)
            + Send
            + 'static,
    {
        let (tx, rx) = mpsc::sync_channel(capacity.max(1));
        let (outcome_tx, outcomes) = mpsc::channel();
        let shared = Arc::new(StreamShared::new());
        let feeder_shared = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name("pleochroma-gpu-stream".to_string())
            .spawn(move || run(rx, outcome_tx, feeder_shared))?;
        Ok(Self {
            tx,
            outcomes,
            shared,
            handle: Some(handle),
        })
    }

    /// Queues `item`, blocking while the queue is full (backpressure).
    ///
    /// # Errors
    ///
    /// [`StreamClosed`] when the stream ended (a device loss) or was closed; the item is dropped.
    pub fn submit(&self, item: StreamItem) -> Result<(), StreamClosed> {
        submit_on(&self.tx, &self.shared, item)
    }

    /// Queues `item` unless the queue is full or the stream is closed.
    ///
    /// # Errors
    ///
    /// [`TrySubmitError::Full`] or [`TrySubmitError::Closed`], each returning the item intact.
    pub fn try_submit(&self, item: StreamItem) -> Result<(), TrySubmitError> {
        try_submit_on(&self.tx, &self.shared, item)
    }

    /// A handle that submits to this stream from other threads.
    #[must_use]
    pub fn submitter(&self) -> StreamSubmitter {
        StreamSubmitter {
            tx: self.tx.clone(),
            shared: Arc::clone(&self.shared),
        }
    }

    /// The outcomes, one per submitted picture, in submission order.
    #[must_use]
    pub const fn outcomes(&self) -> &Receiver<StreamOutcome> {
        &self.outcomes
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
        self.shared.shutdown.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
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
    /// Opens a stream over this backend's renderer: see the module documentation.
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
        GpuStream::launch(capacity, move |rx, tx, shared| {
            engine::run(&backend, params, rx, tx, shared);
        })
        .map_err(|error| {
            tracing::error!("the GPU stream feeder thread could not start: {error}");
            StreamUnavailable::NoGpu
        })
    }
}
