//! The GPU side of the stream hub: one [`GpuStream`], a pump thread that feeds it from the
//! connections' lanes and a router thread that hands each outcome back to its connection.
//!
//! The routing and the round-robin live in [`super::mux`]; this file only connects them to
//! `pleochroma`'s stream.
//!
//! ```text
//!   connection A  --HubSubmit-->  lane A --+
//!   connection B  --HubSubmit-->  lane B --+--> pump thread --> GpuStream --> router thread
//!   connection C  --HubSubmit-->  lane C --+    (round-robin)                    |
//!        ^                                                                       |
//!        +------------------- HubDelivery (tag + outcome) <----------------------+
//! ```
//!
//! # A lost device
//!
//! The stream is dead after a `DeviceLost`. The router thread notices the end of its outcome
//! channel, empties the submit slot (so the pump answers every item with `DeviceLost` at once,
//! which the connections trace on the CPU) and tries to open a new stream every few seconds;
//! `GpuBackend::open_stream` answers `Retired` until the backend's own recovery has succeeded.

use super::{
    credits_default, credits_per_connection,
    mux::{Delivery, HubCore, pump},
};
use pleochroma::renderer::{
    gpu::frame::PreparedPicture,
    gpu_backend::{
        GpuBackend, GpuStream, StreamConfig, StreamItem, StreamOutcome, StreamSubmitter,
        StreamUnavailable,
    },
};
use std::{
    io,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::AtomicBool,
        mpsc::{self, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How long the router waits for an outcome before it looks at the stream and the clock.
const ROUTE_WAIT: Duration = Duration::from_millis(100);

/// How often the router tries to open a stream again after the device was lost.
const REOPEN_EVERY: Duration = Duration::from_secs(2);

/// How often the router logs the hub's statistics.
const STATS_EVERY: Duration = Duration::from_secs(5);

/// Which item of which request an outcome belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HubTag {
    /// The batch's `request_id`.
    pub request_id: u32,
    /// The item's index in the request's item list.
    pub item: u32,
}

/// One prepared picture on its way to the stream.
pub struct HubItem {
    /// The CPU-prepared scene.
    pub picture: PreparedPicture,
    /// Absolute index of the first sample.
    pub first_sample: u32,
    /// The number of samples to trace.
    pub samples: u32,
    /// The request's cancel flag, polled by the stream before every chunk.
    pub cancel: Arc<AtomicBool>,
}

type Core = HubCore<HubTag, HubItem, StreamOutcome>;

/// What a connection receives for one of its items.
pub type HubDelivery = Delivery<HubTag, StreamOutcome>;

/// The submit slot the pump reads; empty while no stream is open.
type SubmitSlot = Mutex<Option<StreamSubmitter>>;

fn lock_slot(slot: &SubmitSlot) -> MutexGuard<'_, Option<StreamSubmitter>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The process-wide stream and its fair multiplexer.
pub struct StreamHub {
    core: Arc<Core>,
    threads: Vec<JoinHandle<()>>,
    /// The ring depth the stream uses (`GpuBackend::stream_ring`).
    ring: usize,
}

/// A connection's submit side. Dropping it unregisters the connection.
pub struct HubSubmit {
    core: Arc<Core>,
    conn: u64,
}

/// A connection's registration: where it submits and where its outcomes arrive.
pub struct HubHandle {
    /// The submit side.
    pub submit: HubSubmit,
    /// Every outcome of this connection's items, in the order the stream finished them.
    pub deliveries: mpsc::Receiver<HubDelivery>,
}

impl HubSubmit {
    /// Queues one picture, waiting while the connection's lane is full.
    ///
    /// Returns `false` (the picture is dropped, no outcome will come) when the hub is closed
    /// or `give_up` returned true while the lane was full.
    pub fn submit(&self, tag: HubTag, item: HubItem, give_up: &dyn Fn() -> bool) -> bool {
        self.core.submit(self.conn, tag, item, give_up).is_ok()
    }
}

impl Drop for HubSubmit {
    fn drop(&mut self) {
        self.core.unregister(self.conn);
    }
}

fn stream_config(ring: usize) -> StreamConfig {
    StreamConfig {
        capacity: credits_default(ring),
        ..StreamConfig::default()
    }
}

impl StreamHub {
    /// Opens the process's stream on `gpu` and starts the hub's two threads.
    ///
    /// `None` when `gpu` cannot stream at all (no adapter, work limits) or a thread cannot
    /// start. A device that is lost right now is retried by the router thread.
    #[must_use]
    pub fn open(gpu: &Arc<GpuBackend>) -> Option<Self> {
        let ring = usize::from(gpu.stream_ring());
        let stream = match gpu.open_stream(stream_config(ring)) {
            Ok(stream) => Some(stream),
            Err(StreamUnavailable::Retired) => None,
            Err(reason) => {
                tracing::info!(%reason, "stream hub: batch items are traced without a GPU stream");
                return None;
            }
        };
        let core = Arc::new(Core::new());
        let slot: Arc<SubmitSlot> = Arc::new(Mutex::new(stream.as_ref().map(GpuStream::submitter)));
        let spawned = Self::spawn_threads(&core, &slot, gpu, stream, ring);
        match spawned {
            Ok(threads) => Some(Self {
                core,
                threads,
                ring,
            }),
            Err(error) => {
                tracing::warn!("stream hub: its threads could not start ({error})");
                core.close();
                None
            }
        }
    }

    fn spawn_threads(
        core: &Arc<Core>,
        slot: &Arc<SubmitSlot>,
        gpu: &Arc<GpuBackend>,
        stream: Option<GpuStream>,
        ring: usize,
    ) -> io::Result<Vec<JoinHandle<()>>> {
        let pump_core = Arc::clone(core);
        let pump_slot = Arc::clone(slot);
        let pump_thread = thread::Builder::new()
            .name("stream-hub-pump".to_owned())
            .spawn(move || {
                pump(pump_core.as_ref(), |id, item: HubItem| {
                    let submitter = lock_slot(&pump_slot).clone();
                    let Some(submitter) = submitter else {
                        return Err(StreamOutcome::DeviceLost { id });
                    };
                    let item = StreamItem::new(id, item.picture, item.first_sample, item.samples)
                        .with_cancel(item.cancel);
                    submitter
                        .submit(item)
                        .map_err(|_| StreamOutcome::DeviceLost { id })
                });
            })?;
        let route_core = Arc::clone(core);
        let route_slot = Arc::clone(slot);
        let route_gpu = Arc::clone(gpu);
        let route_thread = thread::Builder::new()
            .name("stream-hub-router".to_owned())
            .spawn(move || route(&route_core, &route_slot, &route_gpu, stream, ring))
            .inspect_err(|_| core.close())?;
        Ok(vec![pump_thread, route_thread])
    }

    /// The credits a connection that registers now is granted: its share of the hub's total.
    #[must_use]
    pub fn credits_for_new_connection(&self) -> usize {
        credits_per_connection(self.ring, self.core.active() + 1)
    }

    /// Registers a connection with a lane of `credits` items.
    #[must_use]
    pub fn register(&self, credits: usize) -> HubHandle {
        let (conn, deliveries) = self.core.register(credits);
        HubHandle {
            submit: HubSubmit {
                core: Arc::clone(&self.core),
                conn,
            },
            deliveries,
        }
    }
}

impl Drop for StreamHub {
    fn drop(&mut self) {
        self.core.close();
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

/// The router thread: hands every outcome of the stream to its connection, reopens the stream
/// after a loss and logs the statistics.
fn route(
    core: &Core,
    slot: &SubmitSlot,
    gpu: &Arc<GpuBackend>,
    mut stream: Option<GpuStream>,
    ring: usize,
) {
    let mut last_open = Instant::now();
    let mut last_stats = Instant::now();
    while !core.is_closed() {
        let received = stream
            .as_ref()
            .map(|open| open.outcomes().recv_timeout(ROUTE_WAIT));
        match received {
            Some(Ok(outcome)) => core.deliver(outcome.id(), outcome),
            Some(Err(RecvTimeoutError::Timeout)) => {}
            Some(Err(RecvTimeoutError::Disconnected)) => {
                tracing::warn!("stream hub: the GPU stream ended; batch items go to the CPU");
                *lock_slot(slot) = None;
                stream = None;
                last_open = Instant::now();
            }
            None => {
                thread::sleep(ROUTE_WAIT);
                if last_open.elapsed() >= REOPEN_EVERY {
                    last_open = Instant::now();
                    stream = reopen(gpu, slot, ring);
                }
            }
        }
        if last_stats.elapsed() >= STATS_EVERY {
            last_stats = Instant::now();
            if let Some(open) = &stream {
                log_stats(core, open);
            }
        }
    }
    if let Some(open) = stream {
        *lock_slot(slot) = None;
        let stats = open.close();
        tracing::info!(?stats, "stream hub: closed");
    }
}

/// Tries to open a new stream after a loss and puts its submit handle in `slot`.
fn reopen(gpu: &Arc<GpuBackend>, slot: &SubmitSlot, ring: usize) -> Option<GpuStream> {
    let stream = gpu.open_stream(stream_config(ring)).ok()?;
    *lock_slot(slot) = Some(stream.submitter());
    tracing::info!("stream hub: the GPU stream is open again");
    Some(stream)
}

/// The hub's statistics line, every few seconds while a stream is open.
fn log_stats(core: &Core, stream: &GpuStream) {
    let stats = stream.stats();
    let total = stats.busy_ns.saturating_add(stats.wait_ns);
    let busy_ratio = if total == 0 {
        0.0
    } else {
        stats.busy_ns as f64 / total as f64
    };
    tracing::debug!(
        pictures = stats.pictures,
        chunks = stats.chunks,
        queued = core.queued(),
        connections = core.active(),
        busy_ratio,
        ring_barriers = stats.ring_barriers,
        "stream hub"
    );
}
