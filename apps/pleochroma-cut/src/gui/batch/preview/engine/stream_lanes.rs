//! The Stream pipeline's local side: producers, one outcome router, an encode pool and the CPU
//! fallback workers, all inside one scope.
//!
//! ```text
//! producers (claim a design, resolve, prepare each view) --submit--> GPU stream
//!     GPU stream --outcomes--> router --Done--------> encode pool --> save
//!                                     --Declined----> CPU workers --> save
//!                                     --DeviceLost---> retry pile (the producers continue on the CPU)
//! ```
//!
//! Until the GPU is acquired (and after it is lost) a producer renders the designs it claims on
//! the CPU itself, as the local lanes do. The router opens the stream as soon as the backend is
//! ready and publishes its submit handle; the producers pick it up per design.
//!
//! A producer leaves only when the queue is empty, the remote lane is done and no item is open
//! (submitted, queued for the CPU or being encoded): an item handed back after a device loss
//! lands in the retry pile before it stops being open, so it is never stranded.

use super::{
    LOCAL_IDLE_POLL, LaneShared, LocalGpu, Origin, PreviewItem, RecordRevision, ResolvedDesign,
    catch_local_render, finish_from, job_for, panic_message,
    pipeline::{PUSH_INTERVAL, busy_percent},
    push_progress, resolve_design,
};
use crate::{
    MainWindow,
    bridge::preview_render::{self, PreparedView, ViewScene, finish_view},
};
use glam::Vec3;
use pleochroma::renderer::gpu_backend::{
    GpuBackend, GpuStream, StreamConfig, StreamItem, StreamOutcome, StreamStats, StreamSubmitter,
};
use slint::Weak;
use std::{
    collections::{HashMap, VecDeque},
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::RecvTimeoutError,
    },
    thread,
    time::{Duration, Instant},
};

/// Threads that encode finished pictures to PNG and save designs.
const ENCODE_WORKERS: usize = 2;
/// Threads that trace the pictures the GPU declined on the CPU (the CPU permits bound the
/// tracer threads they start).
const CPU_WORKERS: usize = 2;
/// How often the router logs the stream's counters.
const LOG_INTERVAL: Duration = Duration::from_secs(5);

/// One view in flight: what to record when it finishes, and its scene for the CPU tracer.
struct Pending {
    item: PreviewItem,
    revision: RecordRevision,
    scene: ViewScene,
}

/// Work waiting for the encode pool and for the CPU workers.
#[derive(Default)]
struct PostState {
    encode: VecDeque<(Pending, Vec<Vec3>)>,
    cpu: VecDeque<Pending>,
    closed: bool,
}

/// The two hand-off queues behind one lock.
#[derive(Default)]
struct PostQueue {
    state: Mutex<PostState>,
    ready: Condvar,
}

impl PostQueue {
    fn lock(&self) -> MutexGuard<'_, PostState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push_encode(&self, pending: Pending, accum: Vec<Vec3>) {
        self.lock().encode.push_back((pending, accum));
        self.ready.notify_all();
    }

    fn push_cpu(&self, pending: Pending) {
        self.lock().cpu.push_back(pending);
        self.ready.notify_all();
    }

    /// No more work comes: the workers leave once their queue is empty.
    fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }

    /// Pictures waiting for a worker.
    fn waiting(&self) -> usize {
        let state = self.lock();
        state.encode.len() + state.cpu.len()
    }

    /// The next result to encode, blocking; `None` once the queue is closed and empty.
    fn next_encode(&self) -> Option<(Pending, Vec<Vec3>)> {
        let mut state = self.lock();
        loop {
            if let Some(job) = state.encode.pop_front() {
                return Some(job);
            }
            if state.closed {
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The next declined picture for the CPU, blocking; `None` once closed and empty.
    fn next_cpu(&self) -> Option<Pending> {
        let mut state = self.lock();
        loop {
            if let Some(job) = state.cpu.pop_front() {
                return Some(job);
            }
            if state.closed {
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Whether producers can submit to a GPU stream.
enum Link {
    /// The GPU is not ready yet: producers render on the CPU.
    Opening,
    /// The stream is open.
    Open(StreamSubmitter),
    /// No stream and none coming: producers render on the CPU.
    Unavailable,
}

/// What the producers, the router and the workers share.
struct Hub {
    link: Mutex<Link>,
    next_id: AtomicU64,
    /// Views submitted to the stream and not answered yet, by stream id.
    pending: Mutex<HashMap<u64, Pending>>,
    /// Views submitted to the stream and not answered yet.
    in_stream: AtomicUsize,
    /// Views submitted, queued for the CPU or being encoded: the producers' exit gate.
    open_items: AtomicUsize,
    producers_alive: AtomicUsize,
    /// The one cancel flag of every stream item, raised by the router when the batch cancels.
    item_cancel: Arc<AtomicBool>,
    post: PostQueue,
}

impl Hub {
    fn new(producers: usize) -> Self {
        Self {
            link: Mutex::new(Link::Opening),
            next_id: AtomicU64::new(0),
            pending: Mutex::new(HashMap::new()),
            in_stream: AtomicUsize::new(0),
            open_items: AtomicUsize::new(0),
            producers_alive: AtomicUsize::new(producers),
            item_cancel: Arc::new(AtomicBool::new(false)),
            post: PostQueue::default(),
        }
    }

    /// A submit handle while the stream is open.
    fn submitter(&self) -> Option<StreamSubmitter> {
        match &*self.link.lock().unwrap_or_else(PoisonError::into_inner) {
            Link::Open(submitter) => Some(submitter.clone()),
            Link::Opening | Link::Unavailable => None,
        }
    }

    fn set_link(&self, link: Link) {
        *self.link.lock().unwrap_or_else(PoisonError::into_inner) = link;
    }

    fn take_pending(&self, id: u64) -> Option<Pending> {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id)
    }

    /// An item is finished, or handed back to the retry pile.
    fn release_item(&self) {
        self.open_items.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Counts a producer out when it ends, whatever ended it.
struct AliveGuard<'a>(&'a AtomicUsize);

impl Drop for AliveGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Runs the whole local side of one batch and returns when every view is finished.
pub(super) fn run_stream_lanes(
    shared: &LaneShared<'_>,
    gpu: &LocalGpu,
    ui_weak: &Weak<MainWindow>,
    remote_lane_done: &AtomicBool,
    producers: usize,
) {
    let hub = Hub::new(producers);
    let hub = &hub;
    thread::scope(|scope| {
        for _ in 0..ENCODE_WORKERS {
            let ui = ui_weak.clone();
            scope.spawn(move || run_encoder(shared, hub, &ui));
        }
        for _ in 0..CPU_WORKERS {
            let ui = ui_weak.clone();
            scope.spawn(move || run_cpu_worker(shared, hub, &ui));
        }
        let router_ui = ui_weak.clone();
        let router = scope.spawn(move || run_router(shared, gpu, hub, &router_ui));
        let lanes: Vec<_> = (0..producers)
            .map(|_| {
                let ui = ui_weak.clone();
                scope.spawn(move || run_producer(shared, hub, &ui, remote_lane_done))
            })
            .collect();
        for lane in lanes {
            let _ = lane.join();
        }
        let _ = router.join();
        hub.post.close();
    });
}

/// One producer: claims designs and prepares or renders them until nothing is left.
fn run_producer(
    shared: &LaneShared<'_>,
    hub: &Hub,
    ui_weak: &Weak<MainWindow>,
    remote_lane_done: &AtomicBool,
) {
    let _alive = AliveGuard(&hub.producers_alive);
    loop {
        if shared.cancel.load(Ordering::Relaxed) {
            break;
        }
        // Both read BEFORE the claim, so an empty claim that follows them is final: a requeue
        // lands in the retry pile before its item stops being open.
        let remote_finished = remote_lane_done.load(Ordering::Acquire);
        let busy = hub.open_items.load(Ordering::Acquire);
        let items = shared
            .queue
            .claim_local_design(|a: &PreviewItem, b: &PreviewItem| a.entry_id == b.entry_id);
        if items.is_empty() {
            if remote_finished && busy == 0 {
                break;
            }
            thread::sleep(LOCAL_IDLE_POLL);
            continue;
        }
        produce_design(shared, hub, ui_weak, &items);
    }
}

/// Resolves one design once, then sends each of its views to the stream (or the CPU).
fn produce_design(
    shared: &LaneShared<'_>,
    hub: &Hub,
    ui_weak: &Weak<MainWindow>,
    items: &[PreviewItem],
) {
    let Some(first) = items.first() else {
        return;
    };
    let Some(resolved) = resolve_design(shared.ctx, first.entry_id) else {
        for item in items {
            finish_from(
                shared,
                ui_weak,
                item.entry_id,
                item.view,
                None,
                RecordRevision::Unknown,
                Origin::Local,
            );
        }
        return;
    };
    let submitter = hub.submitter();
    for item in items {
        if shared.cancel.load(Ordering::Relaxed) {
            break;
        }
        match &submitter {
            Some(submitter) => submit_view(shared, hub, ui_weak, submitter, *item, &resolved),
            None => render_on_cpu(shared, ui_weak, *item, &resolved),
        }
    }
}

/// Renders one view on the CPU in the producer itself: before the GPU is ready, and after the
/// stream is gone.
fn render_on_cpu(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    item: PreviewItem,
    resolved: &ResolvedDesign,
) {
    let job = job_for(shared.ctx, resolved);
    let bytes = catch_local_render(item.view, shared.ctx.gpu_retired, || {
        preview_render::render_view(&job, item.view, &GpuBackend::disabled())
    });
    finish_from(
        shared,
        ui_weak,
        item.entry_id,
        item.view,
        bytes,
        resolved.revision,
        Origin::Local,
    );
}

/// Prepares one view and submits it to the stream; a view the GPU cannot take goes to the CPU
/// workers.
fn submit_view(
    shared: &LaneShared<'_>,
    hub: &Hub,
    ui_weak: &Weak<MainWindow>,
    submitter: &StreamSubmitter,
    item: PreviewItem,
    resolved: &ResolvedDesign,
) {
    let job = job_for(shared.ctx, resolved);
    let prepared = panic::catch_unwind(AssertUnwindSafe(|| {
        preview_render::prepare_view(&job, item.view)
    }));
    let PreparedView { scene, picture } = match prepared {
        Ok(prepared) => prepared,
        Err(payload) => {
            tracing::warn!(
                "Preparing a {:?} view panicked: {}",
                item.view,
                panic_message(&*payload)
            );
            finish_from(
                shared,
                ui_weak,
                item.entry_id,
                item.view,
                None,
                resolved.revision,
                Origin::Local,
            );
            return;
        }
    };
    let pending = Pending {
        item,
        revision: resolved.revision,
        scene,
    };
    hub.open_items.fetch_add(1, Ordering::AcqRel);
    let picture = match picture {
        Ok(picture) => picture,
        Err(decline) => {
            tracing::debug!("The GPU declines a {:?} view: {decline}", item.view);
            hub.post.push_cpu(pending);
            return;
        }
    };
    let id = hub.next_id.fetch_add(1, Ordering::Relaxed);
    let stream_item =
        StreamItem::new(id, picture, 0, job.spp).with_cancel(Arc::clone(&hub.item_cancel));
    hub.in_stream.fetch_add(1, Ordering::AcqRel);
    hub.pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(id, pending);
    if submitter.submit(stream_item).is_err() {
        // The stream closed under us; the item has no outcome, so the CPU takes it.
        hub.in_stream.fetch_sub(1, Ordering::AcqRel);
        if let Some(pending) = hub.take_pending(id) {
            hub.post.push_cpu(pending);
        }
    }
}

/// Records a finished view and closes its open item.
fn finish_pending(
    shared: &LaneShared<'_>,
    hub: &Hub,
    ui_weak: &Weak<MainWindow>,
    pending: &Pending,
    bytes: Option<Vec<u8>>,
) {
    finish_from(
        shared,
        ui_weak,
        pending.item.entry_id,
        pending.item.view,
        bytes,
        pending.revision,
        Origin::Local,
    );
    hub.release_item();
}

/// Runs `f` under `catch_unwind`: a panic makes the view fail instead of the batch.
fn guarded(f: impl FnOnce() -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| {
        tracing::warn!("A preview view panicked: {}", panic_message(&*payload));
        None
    })
}

/// One encode worker: PNG-encodes the stream's results and saves finished designs.
fn run_encoder(shared: &LaneShared<'_>, hub: &Hub, ui_weak: &Weak<MainWindow>) {
    while let Some((pending, accum)) = hub.post.next_encode() {
        let (size, spp) = (pending.scene.size(), pending.scene.spp());
        let bytes = guarded(|| finish_view(size, &accum, spp));
        finish_pending(shared, hub, ui_weak, &pending, bytes);
    }
}

/// One CPU worker: traces the pictures the GPU declined.
fn run_cpu_worker(shared: &LaneShared<'_>, hub: &Hub, ui_weak: &Weak<MainWindow>) {
    while let Some(pending) = hub.post.next_cpu() {
        if shared.cancel.load(Ordering::Relaxed) {
            hub.release_item();
            continue;
        }
        let (size, spp) = (pending.scene.size(), pending.scene.spp());
        let bytes = guarded(|| finish_view(size, &pending.scene.trace_on_cpu(), spp));
        finish_pending(shared, hub, ui_weak, &pending, bytes);
    }
}

/// Opens the stream once the GPU is acquired; `None` when it cannot be opened, or the batch has
/// no producer left.
fn open_stream(shared: &LaneShared<'_>, gpu: &LocalGpu, hub: &Hub) -> Option<GpuStream> {
    let config = StreamConfig {
        size_hint: Some((
            shared.ctx.preview_size,
            shared.ctx.preview_size,
            shared.ctx.preview_spp,
        )),
        ..StreamConfig::default()
    };
    loop {
        if hub.producers_alive.load(Ordering::Acquire) == 0 || shared.cancel.load(Ordering::Relaxed)
        {
            return None;
        }
        if let Some(backend) = gpu.current_arc() {
            return match backend.open_stream(config) {
                Ok(stream) => Some(stream),
                Err(error) => {
                    tracing::warn!("The preview batch renders on the CPU: {error}");
                    None
                }
            };
        }
        thread::sleep(LOCAL_IDLE_POLL);
    }
}

/// The router: opens the stream, sends every outcome where it belongs and closes the stream.
fn run_router(shared: &LaneShared<'_>, gpu: &LocalGpu, hub: &Hub, ui_weak: &Weak<MainWindow>) {
    let Some(stream) = open_stream(shared, gpu, hub) else {
        hub.set_link(Link::Unavailable);
        return;
    };
    hub.set_link(Link::Open(stream.submitter()));
    route_outcomes(shared, hub, ui_weak, &stream);
    hub.set_link(Link::Unavailable);
    requeue_leftovers(shared, hub);
    let stats = stream.close();
    tracing::info!(
        target: "pleochroma_cut::render_bench",
        pictures = stats.pictures,
        chunks = stats.chunks,
        busy_ms = stats.busy_ns / 1_000_000,
        wait_ms = stats.wait_ns / 1_000_000,
        ring_barriers = stats.ring_barriers,
        "preview stream closed"
    );
}

/// Receives outcomes until every producer is gone and the stream holds nothing, or the stream
/// ends (a device loss).
fn route_outcomes(
    shared: &LaneShared<'_>,
    hub: &Hub,
    ui_weak: &Weak<MainWindow>,
    stream: &GpuStream,
) {
    let mut tick = Tick::new();
    loop {
        match stream.outcomes().recv_timeout(PUSH_INTERVAL) {
            Ok(outcome) => route_one(shared, hub, outcome),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                mark_lost(shared, hub);
                break;
            }
        }
        if shared.cancel.load(Ordering::Relaxed) {
            hub.item_cancel.store(true, Ordering::Relaxed);
        }
        tick.run(shared, hub, ui_weak, stream);
        if hub.producers_alive.load(Ordering::Acquire) == 0
            && hub.in_stream.load(Ordering::Acquire) == 0
        {
            break;
        }
    }
}

/// Sends one outcome where it belongs.
fn route_one(shared: &LaneShared<'_>, hub: &Hub, outcome: StreamOutcome) {
    hub.in_stream.fetch_sub(1, Ordering::AcqRel);
    let Some(pending) = hub.take_pending(outcome.id()) else {
        return;
    };
    match outcome {
        StreamOutcome::Done { accum, .. } => hub.post.push_encode(pending, accum),
        StreamOutcome::Declined { reason, .. } => {
            tracing::debug!("The GPU declined a {:?} view: {reason}", pending.item.view);
            hub.post.push_cpu(pending);
        }
        StreamOutcome::Cancelled { .. } => hub.release_item(),
        StreamOutcome::DeviceLost { .. } => {
            mark_lost(shared, hub);
            shared.queue.return_to_local(pending.item);
            hub.release_item();
        }
    }
}

/// The device is lost: retire the backend for this batch (as the local lanes do) and send the
/// producers to the CPU.
fn mark_lost(shared: &LaneShared<'_>, hub: &Hub) {
    hub.set_link(Link::Unavailable);
    if !shared.ctx.gpu_retired.swap(true, Ordering::Relaxed) {
        tracing::error!("The GPU stream ended; the rest of this preview batch renders on the CPU");
    }
}

/// Hands every view the stream never answered back to the retry pile, in id order.
fn requeue_leftovers(shared: &LaneShared<'_>, hub: &Hub) {
    let mut left: Vec<(u64, Pending)> = hub
        .pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain()
        .collect();
    left.sort_by_key(|(id, _)| *id);
    for (_, pending) in left {
        hub.in_stream.fetch_sub(1, Ordering::AcqRel);
        shared.queue.return_to_local(pending.item);
        hub.release_item();
    }
}

/// The router's progress clock: samples the stream's counters and pushes them at 10 Hz.
struct Tick {
    last: Instant,
    last_log: Instant,
    previous: StreamStats,
    busy_percent: u32,
}

impl Tick {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            last: now,
            last_log: now,
            previous: StreamStats::default(),
            busy_percent: 0,
        }
    }

    fn run(
        &mut self,
        shared: &LaneShared<'_>,
        hub: &Hub,
        ui_weak: &Weak<MainWindow>,
        stream: &GpuStream,
    ) {
        let now = Instant::now();
        if now.duration_since(self.last) < PUSH_INTERVAL {
            return;
        }
        self.last = now;
        let stats = stream.stats();
        if let Some(percent) = busy_percent(
            stats.busy_ns.saturating_sub(self.previous.busy_ns),
            stats.wait_ns.saturating_sub(self.previous.wait_ns),
        ) {
            self.busy_percent = percent;
        }
        self.previous = stats;
        let in_flight = u32::try_from(hub.in_stream.load(Ordering::Relaxed)).unwrap_or(u32::MAX);
        let waiting = u32::try_from(hub.post.waiting()).unwrap_or(u32::MAX);
        {
            let mut progress = shared
                .progress
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            progress.local_active = in_flight;
            progress.gpu_busy_percent = self.busy_percent;
            progress.prepared_waiting = waiting;
        }
        push_progress(
            ui_weak,
            shared.design_total,
            shared.local_lane_total,
            shared.progress,
        );
        if now.duration_since(self.last_log) >= LOG_INTERVAL {
            self.last_log = now;
            tracing::debug!(
                target: "pleochroma_cut::render_bench",
                in_flight,
                waiting,
                busy_percent = self.busy_percent,
                pictures = stats.pictures,
                chunks = stats.chunks,
                ring_barriers = stats.ring_barriers,
                "preview stream"
            );
        }
    }
}
