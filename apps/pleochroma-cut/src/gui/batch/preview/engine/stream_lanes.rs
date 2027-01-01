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
//! A producer leaves only when the queue is empty and nothing can come back: every view in the
//! stream (submitted, queued for the CPU or being encoded) holds a guard of the queue until it
//! is finished, as every remote dispatcher does. A view handed back after a device loss lands
//! in the retry pile before its guard drops, so it is never stranded.

use super::{
    LaneShared, PreviewItem, RecordRevision, ResolvedDesign,
    local_lane::{LocalGpu, catch_local_render, cut_off},
    pipeline::{PUSH_INTERVAL, busy_percent},
    progress::{BusyLane, LiveProgress, LocalLoad, Origin, push_progress},
    resolve_design,
    save::finish_from,
};
use crate::{
    MainWindow,
    bridge::preview_render::{self, PreparedView, ViewScene, finish_view},
    gui::{
        background::{guarded, panic_text},
        batch::{
            batch_queue::MayReturn,
            lanes::{run_lane, start_up_to},
        },
        thread_start::start_scoped,
    },
};
use pleochroma::renderer::gpu_backend::{
    GpuStream, StreamConfig, StreamItem, StreamOutcome, StreamStats, StreamSubmitter,
};
use slint::Weak;
use std::{
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
        mpsc::RecvTimeoutError,
    },
    thread::{self, Scope},
    time::{Duration, Instant},
};

mod book;
mod post_queue;
#[cfg(test)]
mod tests;

use book::StreamBook;
use post_queue::{CloseOnDrop, Consumer, ConsumerGuard, PostQueue};

/// Threads that encode finished pictures to PNG and save designs.
const ENCODE_WORKERS: u32 = 2;
/// Threads that trace the pictures the GPU declined on the CPU (the CPU permits bound the
/// tracer threads they start).
const CPU_WORKERS: u32 = 2;
/// What a thread of this pipeline is called in the log.
const STREAM_THREAD: &str = "a preview stream thread";
/// How often the router logs the stream's counters.
const LOG_INTERVAL: Duration = Duration::from_secs(5);
/// How often the router looks whether the graphics card is there.
const ACQUIRE_POLL: Duration = Duration::from_millis(15);

/// One view in flight: what to record when it finishes, and its scene for the CPU tracer.
struct Pending<'q> {
    item: PreviewItem,
    revision: RecordRevision,
    scene: ViewScene,
    /// The producers wait while this view may still come back to the retry pile.
    back: MayReturn<'q, PreviewItem>,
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
struct Hub<'q> {
    link: Mutex<Link>,
    next_id: AtomicU64,
    /// Views submitted to the stream and not answered yet, by stream id; its size is the
    /// count of views in the stream.
    book: StreamBook<Pending<'q>>,
    producers_alive: AtomicUsize,
    /// The one cancel flag of every stream item, raised by the router when the batch cancels.
    item_cancel: Arc<AtomicBool>,
    post: PostQueue<Pending<'q>>,
    /// Set with the first sign of a lost device, so that it is logged once.
    card_lost: AtomicBool,
}

impl Hub<'_> {
    fn new() -> Self {
        Self {
            link: Mutex::new(Link::Opening),
            next_id: AtomicU64::new(0),
            book: StreamBook::default(),
            producers_alive: AtomicUsize::new(0),
            item_cancel: Arc::new(AtomicBool::new(false)),
            post: PostQueue::default(),
            card_lost: AtomicBool::new(false),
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
}

/// Counts a producer out when it ends, whatever ended it.
struct AliveGuard<'a>(&'a AtomicUsize);

impl<'a> AliveGuard<'a> {
    /// Counts a producer in. Take it before the producer's thread starts: a refused start
    /// drops it, which counts the producer out again.
    #[must_use = "the producer is counted out when the guard drops"]
    fn enter(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(count)
    }
}

impl Drop for AliveGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Starts the encode pool and the processor workers. A refused worker is not counted in, and
/// with none of a kind left the thread that has a picture finishes it itself.
fn start_workers<'scope>(
    scope: &'scope Scope<'scope, '_>,
    shared: &'scope LaneShared<'_>,
    hub: &'scope Hub<'_>,
    ui_weak: &'scope Weak<MainWindow>,
    lost: &'scope AtomicU32,
) {
    start_up_to(ENCODE_WORKERS, "preview-encoder", || {
        let alive = hub.post.consumer(Consumer::Encode);
        let ui = ui_weak.clone();
        start_scoped("preview-encoder", scope, move || {
            run_lane(lost, STREAM_THREAD, move || {
                run_encoder(shared, hub, &ui, alive);
            });
        })
    });
    start_up_to(CPU_WORKERS, "preview-processor", || {
        let alive = hub.post.consumer(Consumer::Cpu);
        let ui = ui_weak.clone();
        start_scoped("preview-processor", scope, move || {
            run_lane(lost, STREAM_THREAD, move || {
                run_cpu_worker(shared, hub, &ui, alive);
            });
        })
    });
}

/// Runs the whole local side of one batch and returns when every view is finished. The calling
/// thread is one of the `producers`; a thread of the pipeline that ends by a panic is counted in
/// `lost`.
pub(super) fn run_stream_lanes(
    shared: &LaneShared<'_>,
    gpu: &LocalGpu,
    ui_weak: &Weak<MainWindow>,
    producers: usize,
    lost: &AtomicU32,
) {
    let hub = Hub::new();
    let hub = &hub;
    thread::scope(|scope| {
        // Declared first, so it drops last. The body does not unwind (every thread's work runs
        // in `run_lane`), so the queue closes only after the producers and the router were
        // joined, and the workers then leave.
        let _close = CloseOnDrop(&hub.post);
        start_workers(scope, shared, hub, ui_weak, lost);
        // Counted in before the router starts, so it cannot see zero too early.
        let alive = AliveGuard::enter(&hub.producers_alive);
        let end = RouterEnd {
            shared,
            hub,
            ui_weak,
        };
        let router = start_scoped("preview-router", scope, move || {
            run_lane(lost, STREAM_THREAD, move || run_router(end, gpu));
        })
        .inspect_err(|error| {
            tracing::warn!("The preview stream router did not start: {error}");
        })
        .ok();
        let others = u32::try_from(producers.saturating_sub(1)).unwrap_or(u32::MAX);
        let lanes = start_up_to(others, "preview-producer", || {
            let alive = AliveGuard::enter(&hub.producers_alive);
            let ui = ui_weak.clone();
            start_scoped("preview-producer", scope, move || {
                run_lane(lost, STREAM_THREAD, move || {
                    run_producer(shared, hub, &ui, alive);
                });
            })
        });
        run_lane(lost, STREAM_THREAD, move || {
            run_producer(shared, hub, ui_weak, alive);
        });
        for lane in lanes.into_iter().chain(router) {
            // `run_lane` has caught a panic already.
            let _ = lane.join();
        }
    });
}

/// One producer: claims designs and prepares or renders them until nothing is left.
fn run_producer<'q>(
    shared: &LaneShared<'q>,
    hub: &Hub<'q>,
    ui_weak: &Weak<MainWindow>,
    alive: AliveGuard<'_>,
) {
    let _alive = alive;
    while let Some(items) = shared
        .queue
        .next_local_design(shared.cancel, |a: &PreviewItem, b: &PreviewItem| {
            a.entry_id == b.entry_id
        })
    {
        produce_design(shared, hub, ui_weak, &items);
    }
}

/// Resolves one design once, then sends each of its views to the stream (or the CPU).
fn produce_design<'q>(
    shared: &LaneShared<'q>,
    hub: &Hub<'q>,
    ui_weak: &Weak<MainWindow>,
    items: &[PreviewItem],
) {
    let Some(first) = items.first() else {
        return;
    };
    let Some(resolved) = resolve_design(shared.ctx, first.entry_id, shared.cancel) else {
        // A material pick the cancel cut off leaves the views alone.
        if cut_off(shared, None) {
            return;
        }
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
    let job = resolved.job(shared.ctx);
    let drawn = {
        let _busy = BusyLane::enter(shared, ui_weak);
        catch_local_render(item.view, || {
            #[cfg(test)]
            super::local_lane::note_trace(shared.ctx);
            preview_render::render_view(&job, item.view, shared.cancel)
        })
    };
    let bytes = drawn.map(|drawn| shared.tally.traced_picture(drawn));
    if cut_off(shared, bytes.as_ref()) {
        return;
    }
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
fn submit_view<'q>(
    shared: &LaneShared<'q>,
    hub: &Hub<'q>,
    ui_weak: &Weak<MainWindow>,
    submitter: &StreamSubmitter,
    item: PreviewItem,
    resolved: &ResolvedDesign,
) {
    let job = resolved.job(shared.ctx);
    let prepared = panic::catch_unwind(AssertUnwindSafe(|| {
        preview_render::prepare_view(&job, item.view)
    }));
    let PreparedView { scene, picture } = match prepared {
        Ok(Ok(prepared)) => prepared,
        Ok(Err(error)) => {
            tracing::warn!("A {:?} view has no valid camera: {error}", item.view);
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
        Err(payload) => {
            tracing::warn!(
                "Preparing a {:?} view panicked: {}",
                item.view,
                panic_text(&*payload)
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
        back: shared.queue.may_return(),
    };
    let picture = match picture {
        Ok(picture) => picture,
        Err(decline) => {
            tracing::debug!("The GPU declines a {:?} view: {decline}", item.view);
            post_cpu(shared, hub, ui_weak, pending);
            return;
        }
    };
    let id = hub.next_id.fetch_add(1, Ordering::Relaxed);
    let stream_item =
        StreamItem::new(id, picture, 0, job.spp).with_cancel(Arc::clone(&hub.item_cancel));
    hub.book.register(id, pending);
    if submitter.submit_blocking(stream_item).is_err() {
        // Admission failed, so the CPU takes the picture and completes its pending view. Only the
        // side that removes the pending entry retires it: the router's cleanup after a lost
        // device may have taken it already, and then it has counted it out itself.
        if let Some(pending) = hub.book.retire(id) {
            post_cpu(shared, hub, ui_weak, pending);
        }
    }
}

/// Queues a declined picture for the CPU workers; with no CPU worker left the caller does the
/// work itself.
fn post_cpu<'q>(
    shared: &LaneShared<'_>,
    hub: &Hub<'q>,
    ui_weak: &Weak<MainWindow>,
    pending: Pending<'q>,
) {
    if let Some(pending) = hub.post.push_cpu(pending, shared.cancel) {
        trace_pending(shared, ui_weak, pending);
    }
}

/// Queues a finished GPU result for the encode pool; with no encode worker left the caller does
/// the work itself.
fn post_encode<'q>(
    shared: &LaneShared<'_>,
    hub: &Hub<'q>,
    ui_weak: &Weak<MainWindow>,
    pending: Pending<'q>,
    accum: Vec<glam::Vec3>,
) {
    if let Some((pending, accum)) = hub.post.push_encode(pending, accum, shared.cancel) {
        encode_pending(shared, ui_weak, pending, &accum);
    }
}

/// Encodes a traced view and records it.
fn encode_pending(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    pending: Pending<'_>,
    accum: &[glam::Vec3],
) {
    let (size, spp) = (pending.scene.size(), pending.scene.spp());
    let bytes = guarded("encoding a preview view", || finish_view(size, accum, spp))
        .ok()
        .flatten();
    finish_pending(shared, ui_weak, pending, bytes);
}

/// Traces a view on the processor and records it; a view the cancel cut off leaves no trace.
fn trace_pending(shared: &LaneShared<'_>, ui_weak: &Weak<MainWindow>, pending: Pending<'_>) {
    if shared.cancel.load(Ordering::Relaxed) {
        return;
    }
    let (size, spp) = (pending.scene.size(), pending.scene.spp());
    let drawn = {
        let _busy = BusyLane::enter(shared, ui_weak);
        guarded("tracing a preview view", || {
            #[cfg(test)]
            super::local_lane::note_trace(shared.ctx);
            let (accum, lost) = pending.scene.trace_on_cpu(shared.cancel)?;
            finish_view(size, &accum, spp).map(|png| (png, lost))
        })
        .ok()
        .flatten()
    };
    let bytes = drawn.map(|drawn| shared.tally.traced_picture(drawn));
    if cut_off(shared, bytes.as_ref()) {
        return;
    }
    finish_pending(shared, ui_weak, pending, bytes);
}

/// Records a finished view and then counts it out. A panic while it is recorded (a failed
/// save) is logged, the view is counted out all the same, and the worker lives on.
fn finish_pending(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    pending: Pending<'_>,
    bytes: Option<Vec<u8>>,
) {
    let Pending {
        item,
        revision,
        back,
        ..
    } = pending;
    finish_open_item(|| {
        finish_from(
            shared,
            ui_weak,
            item.entry_id,
            item.view,
            bytes,
            revision,
            Origin::Local,
        );
    });
    drop(back);
}

/// Runs `record` (the save of a finished view); a panic in it is logged instead of unwinding
/// the worker.
fn finish_open_item(record: impl FnOnce()) {
    // `guarded` has logged a panic.
    let _ = guarded("saving a preview view", record);
}

/// One encode worker: PNG-encodes the stream's results and saves finished designs.
fn run_encoder<'q>(
    shared: &LaneShared<'_>,
    hub: &Hub<'q>,
    ui_weak: &Weak<MainWindow>,
    alive: ConsumerGuard<'_, Pending<'q>>,
) {
    // Counts this worker out of the pool when it ends, so a push never waits for a dead one.
    let _alive = alive;
    while let Some((pending, accum)) = hub.post.next_encode() {
        encode_pending(shared, ui_weak, pending, &accum);
    }
}

/// One CPU worker: traces the pictures the GPU declined.
fn run_cpu_worker<'q>(
    shared: &LaneShared<'_>,
    hub: &Hub<'q>,
    ui_weak: &Weak<MainWindow>,
    alive: ConsumerGuard<'_, Pending<'q>>,
) {
    let _alive = alive;
    while let Some(pending) = hub.post.next_cpu() {
        trace_pending(shared, ui_weak, pending);
    }
}

/// Opens the stream once the GPU is acquired; `None` when it cannot be opened, or the batch has
/// no producer left.
fn open_stream(shared: &LaneShared<'_>, gpu: &LocalGpu, hub: &Hub<'_>) -> Option<GpuStream> {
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
        thread::sleep(ACQUIRE_POLL);
    }
}

/// Writes the open card's figures, or closes them with `None`.
fn set_card(progress: &Mutex<LiveProgress>, card: Option<LocalLoad>) {
    progress
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .card = card;
}

/// The clock's write: the queue length always, the figures only while the card is open, so a
/// lost card never comes back.
fn note_card(progress: &Mutex<LiveProgress>, load: LocalLoad, waiting: u32) {
    let mut progress = progress.lock().unwrap_or_else(PoisonError::into_inner);
    progress.prepared_waiting = waiting;
    if progress.card.is_some() {
        progress.card = Some(load);
    }
}

/// The router's end, whatever it is: the producers trace on the processor from now on, the
/// views the stream never answered go back to the retry pile, and the card's figures leave the
/// dialog.
///
/// It is a parameter of [`run_router`], which drops after every local: it settles after the
/// stream was closed or dropped. At that moment no submit can succeed any more, and a view that
/// is registered later is retired by its own producer (`submit_view`).
struct RouterEnd<'a, 's, 'q> {
    shared: &'a LaneShared<'s>,
    hub: &'a Hub<'q>,
    ui_weak: &'a Weak<MainWindow>,
}

impl Drop for RouterEnd<'_, '_, '_> {
    fn drop(&mut self) {
        self.hub.set_link(Link::Unavailable);
        requeue_leftovers(self.shared, self.hub);
        set_card(self.shared.progress, None);
        push_progress(
            self.ui_weak,
            self.shared.design_total,
            self.shared.local_lane_total,
            self.shared.progress,
        );
    }
}

/// The router: opens the stream, sends every outcome where it belongs and closes the stream.
fn run_router(end: RouterEnd<'_, '_, '_>, gpu: &LocalGpu) {
    let (shared, hub, ui_weak) = (end.shared, end.hub, end.ui_weak);
    let Some(stream) = open_stream(shared, gpu, hub) else {
        return;
    };
    set_card(shared.progress, Some(LocalLoad::default()));
    hub.set_link(Link::Open(stream.submitter()));
    route_outcomes(shared, hub, ui_weak, &stream);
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
    drop(end);
}

/// Receives outcomes until every producer is gone and the stream holds nothing, or the stream
/// ends (a device loss).
fn route_outcomes(
    shared: &LaneShared<'_>,
    hub: &Hub<'_>,
    ui_weak: &Weak<MainWindow>,
    stream: &GpuStream,
) {
    let mut tick = Tick::new();
    loop {
        match stream.outcomes().recv_timeout(PUSH_INTERVAL) {
            Ok(outcome) => route_one(shared, hub, ui_weak, outcome),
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
        if hub.producers_alive.load(Ordering::Acquire) == 0 && hub.book.in_stream() == 0 {
            break;
        }
    }
}

/// Sends one outcome where it belongs.
fn route_one(
    shared: &LaneShared<'_>,
    hub: &Hub<'_>,
    ui_weak: &Weak<MainWindow>,
    outcome: StreamOutcome,
) {
    // Only the side that removes the pending entry retires it (see `submit_view`).
    let Some(pending) = hub.book.retire(outcome.id()) else {
        return;
    };
    match outcome {
        StreamOutcome::Done { accum, lost, .. } => {
            // Kept and counted for the summary line, as a picture of the CPU workers is.
            shared.tally.count_losses(&lost);
            post_encode(shared, hub, ui_weak, pending, accum);
        }
        StreamOutcome::Declined { reason, .. } => {
            tracing::debug!("The GPU declined a {:?} view: {reason}", pending.item.view);
            post_cpu(shared, hub, ui_weak, pending);
        }
        StreamOutcome::Cancelled { .. } => drop(pending),
        StreamOutcome::DeviceLost { .. } => {
            mark_lost(shared, hub);
            // The view is in the retry pile before its guard drops, so a producer sees it.
            shared.queue.return_to_local(pending.item);
            drop(pending.back);
        }
    }
}

/// The device is lost: end the link to the stream and send the producers to the CPU.
fn mark_lost(shared: &LaneShared<'_>, hub: &Hub<'_>) {
    hub.set_link(Link::Unavailable);
    // At once: outcomes of a lost device may still arrive for a while.
    set_card(shared.progress, None);
    if !hub.card_lost.swap(true, Ordering::Relaxed) {
        tracing::error!("The GPU stream ended; the rest of this preview batch renders on the CPU");
    }
}

/// Hands every view the stream never answered back to the retry pile, in id order.
fn requeue_leftovers(shared: &LaneShared<'_>, hub: &Hub<'_>) {
    for (_, pending) in hub.book.drain_in_id_order() {
        // The view is in the retry pile before its guard drops, so a producer sees it.
        shared.queue.return_to_local(pending.item);
        drop(pending.back);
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
        hub: &Hub<'_>,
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
        let in_flight = u32::try_from(hub.book.in_stream()).unwrap_or(u32::MAX);
        let waiting = u32::try_from(hub.post.waiting()).unwrap_or(u32::MAX);
        note_card(
            shared.progress,
            LocalLoad {
                active: in_flight,
                busy_percent: self.busy_percent,
            },
            waiting,
        );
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
