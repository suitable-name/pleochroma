//! The streaming batch pipeline of one connection: per-item preparation, the hub, a CPU
//! thread and per-item delivery.
//!
//! ```text
//!   prep thread                     stream hub                  collector thread
//!   -----------                     ----------                  ----------------
//!   per item: check, pose, tray,    GPU items: one process-     outcome per item:
//!   scene -> PreparedPicture  ----> wide GpuStream, fair  ----> Done      -> encoder
//!   CPU items ----------------+     across connections          Declined  -> CPU thread
//!                             |                                 Cancelled -> nothing
//!                             +--> CPU thread (ctx.threads) ---> encoder
//! ```
//!
//! Every item is answered exactly once, by whichever thread ends up holding it: a picture, a
//! failure or (cancelled) nothing. Each answer is counted by [`Tracker::answered`] (an item
//! dropped without one by [`Tracker::dropped`]); the count of the last item of a batch is
//! followed by the batch's `BATCH_DONE`, which is therefore always the last event of its batch,
//! and is `cancelled` only when an item went unanswered.

use super::{
    Arc, AssertUnwindSafe, AtomicBool, BatchItem, Instant, Ordering, QueuedBatch, StageJob,
    TraceEnv, catch_unwind, check_item, pipeline_impl::start_thread, render_core, trace_cpu_item,
    tray_cache,
};
use crate::{assets, blocks::thread_start::ThreadStarter, serve::stream_hub::BatchSetup};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, mpsc},
    thread::JoinHandle,
};

#[cfg(any(test, feature = "gpu"))]
use crate::serve::stream_hub::HubWaker;
#[cfg(feature = "gpu")]
use crate::serve::stream_hub::{HubDelivery, HubHandle, HubItem, HubSubmit, HubTag};
#[cfg(feature = "gpu")]
use pleochroma::{
    optics::raytracer::Camera,
    renderer::{
        gpu::frame::{DeclineReason, PreparedPicture},
        gpu_backend::StreamOutcome,
    },
};

/// A batch item that passed its checks, as it is traced.
struct ItemJob {
    request_id: u32,
    /// The item's index in its request (the stream hub's tag; only that path reads it).
    #[cfg(feature = "gpu")]
    index: usize,
    /// The item with its pose applied.
    item: BatchItem,
    tray: assets::Tray,
    cancel: Arc<AtomicBool>,
}

/// What the pipeline remembers about one batch until each of its items is answered.
struct Tracked {
    /// Items not answered yet.
    remaining: usize,
    /// How many items the batch has.
    items: usize,
    /// Items that were dropped without an answer (the batch was cancelled before they ran).
    unanswered: usize,
    /// The batch's cancel flag, as the viewer's `CANCEL` raised it. Only reported in the log: a
    /// batch is reported cancelled by its unanswered items, never by this flag.
    cancel: Arc<AtomicBool>,
    /// The prepared items, for the collector (a GPU item the stream declines goes to the CPU).
    #[cfg(feature = "gpu")]
    jobs: Vec<Option<Arc<ItemJob>>>,
    started: Instant,
    gpu_items: usize,
}

/// Counts the answers of every batch of the connection and ends each batch after its last.
pub(super) struct Tracker {
    stage: mpsc::Sender<StageJob>,
    requests: Mutex<HashMap<u32, Tracked>>,
}

impl Tracker {
    /// A tracker that sends each batch's `End` to `stage`.
    pub(super) fn new(stage: mpsc::Sender<StageJob>) -> Self {
        Self {
            stage,
            requests: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<u32, Tracked>> {
        crate::blocks::lock::lock(&self.requests)
    }

    /// Opens batch `request_id` of `items` items; `cancel` is the flag its `CANCEL` raises.
    pub(super) fn begin(&self, request_id: u32, items: usize, cancel: Arc<AtomicBool>) {
        self.lock().insert(
            request_id,
            Tracked {
                remaining: items,
                items,
                unanswered: 0,
                cancel,
                #[cfg(feature = "gpu")]
                jobs: vec![None; items],
                started: Instant::now(),
                gpu_items: 0,
            },
        );
    }

    #[cfg(feature = "gpu")]
    fn attach(&self, job: &Arc<ItemJob>) {
        let mut requests = self.lock();
        if let Some(tracked) = requests.get_mut(&job.request_id)
            && let Some(slot) = tracked.jobs.get_mut(job.index)
        {
            *slot = Some(Arc::clone(job));
        }
    }

    #[cfg(feature = "gpu")]
    fn job(&self, request_id: u32, index: usize) -> Option<Arc<ItemJob>> {
        self.lock().get(&request_id)?.jobs.get(index)?.clone()
    }

    #[cfg(feature = "gpu")]
    fn note_gpu(&self, request_id: u32) {
        if let Some(tracked) = self.lock().get_mut(&request_id) {
            tracked.gpu_items += 1;
        }
    }

    /// Counts one item that was answered (a picture or a failure); the last one of a batch ends
    /// it.
    pub(super) fn answered(&self, request_id: u32) {
        self.count(request_id, false);
    }

    /// Counts one item that was dropped without an answer because the batch was cancelled; the
    /// last one of a batch ends it.
    pub(super) fn dropped(&self, request_id: u32) {
        self.count(request_id, true);
    }

    /// Counts one item; the last one of a batch ends it. The batch is reported cancelled when at
    /// least one of its items went unanswered: a `CANCEL` that came after every item was
    /// answered leaves a batch that was delivered whole.
    fn count(&self, request_id: u32, unanswered: bool) {
        let ended = {
            let mut requests = self.lock();
            let Some(tracked) = requests.get_mut(&request_id) else {
                return;
            };
            tracked.remaining = tracked.remaining.saturating_sub(1);
            tracked.unanswered += usize::from(unanswered);
            if tracked.remaining == 0 {
                requests.remove(&request_id)
            } else {
                None
            }
        };
        if let Some(tracked) = ended {
            let cancelled = tracked.unanswered > 0;
            let _ = self.stage.send(StageJob::End {
                request_id,
                cancelled,
            });
            tracing::info!(
                request_id,
                items = tracked.items,
                gpu_items = tracked.gpu_items,
                cancelled,
                cancel_requested = tracked.cancel.load(Ordering::Relaxed),
                traced_in = ?tracked.started.elapsed(),
                "worker: traced a preview batch"
            );
        }
    }
}

impl TraceEnv {
    fn begin(&self, request_id: u32, items: usize, cancel: Arc<AtomicBool>) {
        self.tracker.begin(request_id, items, cancel);
    }

    #[cfg(feature = "gpu")]
    fn attach(&self, job: &Arc<ItemJob>) {
        self.tracker.attach(job);
    }

    #[cfg(feature = "gpu")]
    fn job(&self, request_id: u32, index: usize) -> Option<Arc<ItemJob>> {
        self.tracker.job(request_id, index)
    }

    #[cfg(feature = "gpu")]
    fn note_gpu(&self, request_id: u32) {
        self.tracker.note_gpu(request_id);
    }

    /// Counts an item as dropped without an event (it was cancelled).
    pub(super) fn settle(&self, request_id: u32) {
        self.tracker.dropped(request_id);
    }

    /// Counts an item whose picture or failure was just sent on.
    pub(super) fn answered(&self, request_id: u32) {
        self.tracker.answered(request_id);
    }
}

/// Wakes a prep thread that waits for room at the stream hub, so it sees a cancel flag that was
/// just raised (the wait has no timer). Empty without a GPU stream: nothing waits then.
#[derive(Clone, Default)]
pub(super) struct SubmitWaker {
    #[cfg(any(test, feature = "gpu"))]
    hub: Option<HubWaker>,
}

impl SubmitWaker {
    /// Call after raising a batch's cancel flag.
    #[cfg(any(test, feature = "gpu"))]
    pub(super) fn wake(&self) {
        if let Some(hub) = &self.hub {
            hub.wake();
        }
    }

    /// A waker that calls `hub`: the recording one of a test, in place of the stream hub's.
    #[cfg(test)]
    pub(super) const fn at(hub: HubWaker) -> Self {
        Self { hub: Some(hub) }
    }

    /// Call after raising a batch's cancel flag. Without a GPU stream nothing waits: no-op.
    #[cfg(not(any(test, feature = "gpu")))]
    pub(super) const fn wake(&self) {
        let _ = self;
    }
}

/// What the prep thread owns: where its items go.
struct Lane {
    /// To the CPU thread.
    cpu: mpsc::Sender<Arc<ItemJob>>,
    /// The connection's registration at the stream hub; `None` without a GPU stream.
    #[cfg(feature = "gpu")]
    hub: Option<HubSubmit>,
}

/// Starts the prep, CPU and (with a hub) collector threads of a streaming connection.
///
/// `credits` is what the handshake granted: it bounds the connection's lane at the hub.
///
/// Returns the started threads, whether every one of them started (the system may refuse a
/// thread; the pipeline then traces nothing) and the waker of the prep thread's hub wait.
pub(super) fn spawn_stream<St: ThreadStarter>(
    starter: &St,
    env: TraceEnv,
    work: mpsc::Receiver<QueuedBatch>,
    setup: &BatchSetup,
    credits: u16,
) -> (Vec<JoinHandle<()>>, bool, SubmitWaker) {
    let env = Arc::new(env);
    let (cpu_tx, cpu_rx) = mpsc::channel::<Arc<ItemJob>>();
    let mut threads = Vec::new();
    let cpu_env = Arc::clone(&env);
    #[cfg(test)]
    let observer = crate::test_support::trace::observed::current();
    #[cfg(test)]
    let injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::current();
    let mut complete = start_thread(starter, &mut threads, "batch-cpu", move || {
        #[cfg(test)]
        crate::test_support::trace::observed::install(observer);
        #[cfg(test)]
        let _injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::inherit(injected);
        run_cpu(&cpu_env, &cpu_rx);
    });
    #[cfg(feature = "gpu")]
    let hub = setup.hub().map(|hub| {
        let HubHandle { submit, deliveries } = hub.register(usize::from(credits));
        let collect_env = Arc::clone(&env);
        let collect_cpu = cpu_tx.clone();
        complete &= start_thread(starter, &mut threads, "batch-collect", move || {
            collect(&collect_env, &collect_cpu, &deliveries);
        });
        submit
    });
    #[cfg(not(feature = "gpu"))]
    let _ = (setup, credits);
    let waker = SubmitWaker {
        #[cfg(feature = "gpu")]
        hub: hub.as_ref().map(HubSubmit::waker),
        #[cfg(all(test, not(feature = "gpu")))]
        hub: None,
    };
    let lane = Lane {
        cpu: cpu_tx,
        #[cfg(feature = "gpu")]
        hub,
    };
    complete &= start_thread(starter, &mut threads, "batch-prep", move || {
        for batch in work {
            prep_items(&env, &lane, batch);
        }
    });
    (threads, complete, waker)
}

/// The prep thread's body for one batch: prepares each item and sends it on at once, so the
/// GPU starts on item 1 while item 2 is still being prepared.
///
/// The thread owns the batch, so each item moves into its job: no scene is copied.
fn prep_items(env: &TraceEnv, lane: &Lane, batch: QueuedBatch) {
    let QueuedBatch { request, cancel } = batch;
    let request_id = request.request_id;
    env.begin(request_id, request.items.len(), Arc::clone(&cancel));
    for (index, item) in request.items.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            env.settle(request_id);
            continue;
        }
        let item_id = item.item_id;
        let prepared = catch_unwind(AssertUnwindSafe(|| {
            if let Some(job) = prep_item(env, request_id, index, item, &cancel) {
                #[cfg(feature = "gpu")]
                env.attach(&job);
                submit_item(env, lane, job);
            }
        }));
        if prepared.is_err() {
            env.fail(
                request_id,
                item_id,
                "preparing this item panicked on a scene that passed validation",
            );
        }
    }
}

/// Checks and poses one item and resolves its tray; reports the failure (or the cancel) and
/// returns `None` when the item cannot be traced.
fn prep_item(
    env: &TraceEnv,
    request_id: u32,
    index: usize,
    item: BatchItem,
    cancel: &Arc<AtomicBool>,
) -> Option<Arc<ItemJob>> {
    if let Err(reason) = check_item(&item) {
        env.fail(request_id, item.item_id, reason);
        return None;
    }
    let item_id = item.item_id;
    let mut posed = item;
    render_core::pose::apply_pose(&mut posed.scene);
    let tray = match tray_cache::resolve_cached(&posed.scene, cancel) {
        Ok(tray) => tray,
        // `cancel` was raised: the batch ends as cancelled.
        Err(assets::TrayStop::Cancelled) => {
            env.settle(request_id);
            return None;
        }
        Err(assets::TrayStop::Refused(message)) => {
            env.fail(request_id, item_id, message);
            return None;
        }
    };
    #[cfg(not(feature = "gpu"))]
    let _ = index;
    Some(Arc::new(ItemJob {
        request_id,
        #[cfg(feature = "gpu")]
        index,
        item: posed,
        tray,
        cancel: Arc::clone(cancel),
    }))
}

/// Sends a prepared item to the stream hub when it is GPU-eligible and the hub takes it, else
/// to the CPU thread.
fn submit_item(env: &TraceEnv, lane: &Lane, job: Arc<ItemJob>) {
    render_core::note_tray_route(&job.item.scene, &env.gpu);
    if hub_takes(env, lane, &job) {
        return;
    }
    let _ = lane.cpu.send(job);
}

/// Whether the stream hub now owns `job` (queued for the GPU, or cancelled while waiting for
/// room, which settles it); `false` sends the item to the CPU.
#[cfg(feature = "gpu")]
fn hub_takes(env: &TraceEnv, lane: &Lane, job: &Arc<ItemJob>) -> bool {
    let Some(hub) = &lane.hub else {
        return false;
    };
    if !render_core::scene_uses_gpu(&job.item.scene, &env.gpu) {
        return false;
    }
    // A scene without a valid camera is not the GPU's: the CPU thread answers it with the
    // refusal.
    let Ok(camera) = render_core::scene_camera(&job.item.scene) else {
        return false;
    };
    let picture = match gpu_picture(job, &camera) {
        Ok(picture) => picture,
        Err(reason) => {
            tracing::debug!(
                request_id = job.request_id,
                item_id = job.item.item_id,
                %reason,
                "the GPU declined a preview item; tracing it on the CPU"
            );
            return false;
        }
    };
    let tag = HubTag {
        request_id: job.request_id,
        item: u32::try_from(job.index).unwrap_or(u32::MAX),
    };
    let queued = HubItem {
        picture,
        first_sample: job.item.first_sample,
        samples: job.item.samples,
        cancel: Arc::clone(&job.cancel),
    };
    let gave_up = || job.cancel.load(Ordering::Relaxed);
    if hub.submit(tag, queued, &gave_up) {
        env.note_gpu(job.request_id);
        return true;
    }
    // Not queued: cancelled while waiting for room (nothing is owed), or the hub is closing
    // (the CPU takes the item).
    if gave_up() {
        env.settle(job.request_id);
        return true;
    }
    false
}

/// Without a GPU stream every item goes to the CPU thread.
#[cfg(not(feature = "gpu"))]
const fn hub_takes(_env: &TraceEnv, _lane: &Lane, _job: &Arc<ItemJob>) -> bool {
    false
}

/// The owned, prepared picture of `job` for the stream.
#[cfg(feature = "gpu")]
fn gpu_picture(job: &ItemJob, camera: &Camera) -> Result<PreparedPicture, DeclineReason> {
    let scene = &job.item.scene;
    let finishes = render_core::resolve_facet_finishes(scene);
    let material = scene.traced_material();
    let surfaces = scene.effects.surfaces();
    let reference = render_core::prepared::gpu_scene_ref(
        scene,
        camera,
        assets::environment_for(scene, None, job.tray.view(), camera),
        (&finishes, &material),
        None,
    );
    PreparedPicture::build(
        &reference,
        &scene.tools,
        scene.effects.surface_scene(&surfaces),
    )
}

/// The collector thread's body: turns each outcome of the hub into the item's answer.
#[cfg(feature = "gpu")]
fn collect(
    env: &TraceEnv,
    cpu: &mpsc::Sender<Arc<ItemJob>>,
    deliveries: &mpsc::Receiver<HubDelivery>,
) {
    for delivery in deliveries {
        let HubTag { request_id, item } = delivery.tag;
        let Some(job) = env.job(request_id, item as usize) else {
            tracing::warn!(request_id, item, "an outcome arrived for an unknown item");
            env.settle(request_id);
            continue;
        };
        match delivery.outcome {
            StreamOutcome::Done { accum, lost, .. } => {
                env.traced(request_id, &job.item);
                env.picture(request_id, &job.item, accum, lost);
            }
            StreamOutcome::Declined { reason, .. } => {
                tracing::debug!(
                    request_id,
                    item,
                    reason,
                    "the stream declined a preview item"
                );
                let _ = cpu.send(job);
            }
            StreamOutcome::DeviceLost { .. } => {
                tracing::debug!(
                    request_id,
                    item,
                    "the GPU was lost; tracing the item on the CPU"
                );
                let _ = cpu.send(job);
            }
            StreamOutcome::Cancelled { .. } => env.settle(request_id),
        }
    }
}

/// The CPU thread's body: traces each item it is given, one at a time, with the connection's
/// CPU thread count.
fn run_cpu(env: &TraceEnv, jobs: &mpsc::Receiver<Arc<ItemJob>>) {
    for job in jobs {
        #[cfg(test)]
        crate::test_support::trace::observed::hold_item(&job.cancel);
        let finished = !job.cancel.load(Ordering::Relaxed)
            && trace_cpu_item(env, job.request_id, &job.item, job.tray.view(), &job.cancel);
        if !finished {
            env.settle(job.request_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{serve::connection::batch::Tracker, test_support::tiny_scene};
    use pleochroma::renderer::gpu_backend::GpuBackend;
    use pleochroma_net::messages::{BatchRenderRequest, BatchReply};
    use std::sync::atomic::{AtomicU32, AtomicU64};

    /// The list of each batch's prepared items is read by the GPU collector only, so a build
    /// without `gpu` keeps none. Fails when the field loses its gate.
    #[test]
    fn the_job_list_of_a_batch_is_kept_only_in_gpu_builds() {
        let source = include_str!("stream_impl.rs").replace('\r', "");
        assert!(
            source
                .contains("    #[cfg(feature = \"gpu\")]\n    jobs: Vec<Option<Arc<ItemJob>>>,\n"),
            "the job list of a batch is not gated on gpu"
        );
    }

    /// The prep thread owns the batch, so each item's scene moves into its job: the
    /// plane list of the job is the very allocation the request carried (a pose that changes
    /// nothing leaves it in place). Fails when `prep_items` or `prep_item` takes the item by
    /// reference and clones it, which gives the job a new allocation.
    #[test]
    fn the_prep_thread_moves_each_scene_into_its_job_without_copying_it() {
        let (out, _events) = mpsc::channel();
        let (stage, _staged) = mpsc::channel();
        let tracker = Arc::new(Tracker::new(stage.clone()));
        let env = TraceEnv {
            gpu: Arc::new(GpuBackend::disabled()),
            cpu: GpuBackend::disabled(),
            prefer_ray_gpu: false,
            threads: 1,
            traced_total: Arc::new(AtomicU32::new(0)),
            traced_rows: Arc::new(AtomicU64::new(0)),
            out: out.into(),
            stage,
            tracker,
        };
        let (cpu, jobs) = mpsc::channel();
        let lane = Lane {
            cpu,
            #[cfg(feature = "gpu")]
            hub: None,
        };
        let item = BatchItem {
            item_id: 4,
            scene: tiny_scene(),
            first_sample: 0,
            samples: 2,
            width: 4,
            height: 4,
        };
        assert!(
            !item.scene.planes.is_empty(),
            "the scene has planes to compare"
        );
        let planes_at = item.scene.planes.as_ptr();
        let request = BatchRenderRequest {
            request_id: 5,
            reply: BatchReply::FinalPng,
            items: vec![item],
        };

        prep_items(
            &env,
            &lane,
            QueuedBatch {
                request,
                cancel: Arc::new(AtomicBool::new(false)),
            },
        );

        let job = jobs.try_recv().expect("the item reached the CPU lane");
        assert_eq!(
            job.item.scene.planes.as_ptr(),
            planes_at,
            "the scene was moved, not copied"
        );
    }
}
