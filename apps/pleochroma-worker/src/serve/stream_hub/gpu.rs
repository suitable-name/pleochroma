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
    HubWaker, credits_default, credits_per_connection,
    mux::{Delivery, HubCore, RouterEvent, WakeSubmitters, pump, wait_event},
};
use pleochroma::renderer::{
    gpu::frame::PreparedPicture,
    gpu_backend::{
        GpuBackend, GpuStream, OutcomeSink, StreamConfig, StreamItem, StreamOutcome,
        StreamSubmitter, StreamUnavailable, TrySubmitError,
    },
};
use std::{
    io,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::AtomicBool,
        mpsc::{self, Sender},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::blocks::thread_start::spawn_named;

/// What the stream posts into the router's inbox: each outcome, and its own end (when the
/// feeder drops the sink), tagged with the stream's generation.
struct HubSink {
    generation: u64,
    events: Sender<RouterEvent<StreamOutcome>>,
}

impl OutcomeSink for HubSink {
    fn post(&self, outcome: StreamOutcome) {
        // The router may have ended; nobody is left to take it.
        let _ = self.events.send(RouterEvent::Outcome(outcome));
    }
}

impl Drop for HubSink {
    fn drop(&mut self) {
        let _ = self.events.send(RouterEvent::StreamEnded(self.generation));
    }
}

/// Opens a stream on `gpu` whose outcomes go to the hub's router inbox.
fn open_for_hub(
    gpu: &Arc<GpuBackend>,
    core: &Core,
    ring: usize,
    generation: u64,
) -> Result<GpuStream, StreamUnavailable> {
    let sink = Arc::new(HubSink {
        generation,
        events: core.events(),
    });
    gpu.open_stream_with_sink(stream_config(ring), sink)
}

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
    crate::blocks::lock::lock(slot)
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

impl HubSubmit {
    /// A handle that can wake this connection's blocked submits from another thread: call
    /// [`HubWaker::wake`] after raising the cancel flag that `give_up` reads.
    #[must_use]
    pub fn waker(&self) -> HubWaker {
        HubWaker::new(Arc::clone(&self.core) as Arc<dyn WakeSubmitters>)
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
        let core = Arc::new(Core::new());
        let stream = match open_for_hub(gpu, &core, ring, 0) {
            Ok(stream) => Some(stream),
            Err(StreamUnavailable::Retired) => None,
            Err(reason) => {
                tracing::info!(%reason, "stream hub: batch items are traced without a GPU stream");
                return None;
            }
        };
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
        let pump_thread = spawn_named("stream-hub-pump", move || {
            pump(pump_core.as_ref(), |id, item: HubItem| {
                let submitter = lock_slot(&pump_slot).clone();
                let Some(submitter) = submitter else {
                    return Err(StreamOutcome::DeviceLost { id });
                };
                let item = StreamItem::new(id, item.picture, item.first_sample, item.samples)
                    .with_cancel(item.cancel);
                submitter
                    .submit_blocking(item)
                    .map_err(|error| match error {
                        TrySubmitError::Closed(_) => StreamOutcome::DeviceLost { id },
                        TrySubmitError::TooLarge(_) => StreamOutcome::Declined {
                            id,
                            reason: "The picture exceeds the GPU stream accumulation budget",
                        },
                        TrySubmitError::Full(_) => StreamOutcome::Declined {
                            id,
                            reason: "The GPU stream accumulation budget is full",
                        },
                    })
            });
        })?;
        let route_core = Arc::clone(core);
        let route_slot = Arc::clone(slot);
        let route_gpu = Arc::clone(gpu);
        let Some(inbox) = core.take_router_inbox() else {
            core.close();
            return Err(io::Error::other("the router inbox was taken already"));
        };
        let route_thread = spawn_named("stream-hub-router", move || {
            route(&route_core, &route_slot, &route_gpu, stream, ring, &inbox);
        })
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
///
/// While a stream is open the router blocks on ONE wait, the hub's inbox (no timeout): it ends
/// on an outcome, on the end of the stream or on the close, whichever is posted first. The
/// statistics line is written when an event arrives and the interval has passed.
fn route(
    core: &Core,
    slot: &SubmitSlot,
    gpu: &Arc<GpuBackend>,
    mut stream: Option<GpuStream>,
    ring: usize,
    inbox: &mpsc::Receiver<RouterEvent<StreamOutcome>>,
) {
    let mut generation = 0_u64;
    let mut last_open = Instant::now();
    let mut last_stats = Instant::now();
    while !core.is_closed() {
        if stream.is_some() {
            match wait_event(inbox) {
                RouterEvent::Outcome(outcome) => core.deliver(outcome.id(), outcome),
                RouterEvent::StreamEnded(ended) if ended == generation => {
                    tracing::warn!("stream hub: the GPU stream ended; batch items go to the CPU");
                    *lock_slot(slot) = None;
                    stream = None;
                    last_open = Instant::now();
                }
                // An older stream's end, or the close (the loop condition sees it).
                RouterEvent::StreamEnded(_) | RouterEvent::Closed => {}
            }
        } else {
            // No stream: hand out what the last one still posted, then sleep until the next
            // reopen is due, ending at once on close.
            while let Ok(event) = inbox.try_recv() {
                if let RouterEvent::Outcome(outcome) = event {
                    core.deliver(outcome.id(), outcome);
                }
            }
            core.wait_closed(REOPEN_EVERY.saturating_sub(last_open.elapsed()));
            if !core.is_closed() && last_open.elapsed() >= REOPEN_EVERY {
                last_open = Instant::now();
                generation += 1;
                stream = reopen(gpu, core, slot, (ring, generation));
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
fn reopen(
    gpu: &Arc<GpuBackend>,
    core: &Core,
    slot: &SubmitSlot,
    (ring, generation): (usize, u64),
) -> Option<GpuStream> {
    let stream = open_for_hub(gpu, core, ring, generation).ok()?;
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
