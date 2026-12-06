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
//! failure or (cancelled) nothing. Each answer is followed by [`Tracker::finish`]; the answer
//! of the last item of a batch is followed by the batch's `BATCH_DONE`, which is therefore
//! always the last event of its batch.

use super::{
    Arc, AssertUnwindSafe, AtomicBool, BatchItem, Instant, Ordering, QueuedBatch, StageJob,
    TraceEnv, assets, catch_unwind, check_item, render_core, trace_cpu_item, tray_cache,
};
use crate::serve::stream_hub::BatchSetup;
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread::{self, JoinHandle},
};

#[cfg(feature = "gpu")]
use crate::serve::stream_hub::{HubDelivery, HubHandle, HubItem, HubSubmit, HubTag};
#[cfg(feature = "gpu")]
use pleochroma::{
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
    renderer::{
        gpu::frame::{DeclineReason, PreparedPicture},
        gpu_backend::{GpuSceneRef, StreamOutcome},
    },
};

/// A batch item that passed its checks, as it is traced.
struct ItemJob {
    request_id: u32,
    /// The item's index in its request.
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
    cancel: Arc<AtomicBool>,
    /// The prepared items, for the collector (a GPU item the stream declines goes to the CPU).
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
        self.requests.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, request_id: u32, items: usize, cancel: &Arc<AtomicBool>) {
        self.lock().insert(
            request_id,
            Tracked {
                remaining: items,
                cancel: Arc::clone(cancel),
                jobs: vec![None; items],
                started: Instant::now(),
                gpu_items: 0,
            },
        );
    }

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

    /// Counts one answered item; the last one of a batch ends it.
    pub(super) fn finish(&self, request_id: u32) {
        let ended = {
            let mut requests = self.lock();
            let Some(tracked) = requests.get_mut(&request_id) else {
                return;
            };
            tracked.remaining = tracked.remaining.saturating_sub(1);
            if tracked.remaining == 0 {
                requests.remove(&request_id)
            } else {
                None
            }
        };
        if let Some(tracked) = ended {
            let cancelled = tracked.cancel.load(Ordering::Relaxed);
            let _ = self.stage.send(StageJob::End {
                request_id,
                cancelled,
            });
            tracing::info!(
                request_id,
                items = tracked.jobs.len(),
                gpu_items = tracked.gpu_items,
                cancelled,
                traced_in = ?tracked.started.elapsed(),
                "worker: traced a preview batch"
            );
        }
    }
}

impl TraceEnv {
    fn begin(&self, request_id: u32, items: usize, cancel: &Arc<AtomicBool>) {
        self.tracker.begin(request_id, items, cancel);
    }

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

    /// Counts an item as answered without an event (it was cancelled).
    pub(super) fn settle(&self, request_id: u32) {
        self.tracker.finish(request_id);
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
pub(super) fn spawn_stream(
    env: TraceEnv,
    work: mpsc::Receiver<QueuedBatch>,
    setup: &BatchSetup,
    credits: u16,
) -> Vec<JoinHandle<()>> {
    let env = Arc::new(env);
    let (cpu_tx, cpu_rx) = mpsc::channel::<Arc<ItemJob>>();
    let mut threads = Vec::new();
    let cpu_env = Arc::clone(&env);
    threads.push(thread::spawn(move || run_cpu(&cpu_env, &cpu_rx)));
    #[cfg(feature = "gpu")]
    let hub = setup.hub.as_ref().map(|hub| {
        let HubHandle { submit, deliveries } = hub.register(usize::from(credits));
        let collect_env = Arc::clone(&env);
        let collect_cpu = cpu_tx.clone();
        threads.push(thread::spawn(move || {
            collect(&collect_env, &collect_cpu, &deliveries);
        }));
        submit
    });
    #[cfg(not(feature = "gpu"))]
    let _ = (setup, credits);
    let lane = Lane {
        cpu: cpu_tx,
        #[cfg(feature = "gpu")]
        hub,
    };
    threads.push(thread::spawn(move || {
        for batch in work {
            prep_items(&env, &lane, &batch);
        }
    }));
    threads
}

/// The prep thread's body for one batch: prepares each item and sends it on at once, so the
/// GPU starts on item 1 while item 2 is still being prepared.
fn prep_items(env: &TraceEnv, lane: &Lane, batch: &QueuedBatch) {
    let request_id = batch.request.request_id;
    let cancel = &batch.cancel;
    env.begin(request_id, batch.request.items.len(), cancel);
    for (index, item) in batch.request.items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            env.settle(request_id);
            continue;
        }
        let prepared = catch_unwind(AssertUnwindSafe(|| {
            if let Some(job) = prep_item(env, request_id, index, item, cancel) {
                env.attach(&job);
                submit_item(env, lane, job);
            }
        }));
        if prepared.is_err() {
            env.fail(
                request_id,
                item.item_id,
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
    item: &BatchItem,
    cancel: &Arc<AtomicBool>,
) -> Option<Arc<ItemJob>> {
    if let Err(reason) = check_item(item) {
        env.fail(request_id, item.item_id, reason);
        return None;
    }
    let mut posed = item.clone();
    render_core::pose::apply_pose(&mut posed.scene);
    let tray = match tray_cache::resolve_cached(&posed.scene, cancel) {
        Ok(tray) => tray,
        // `cancel` was raised: the batch ends as cancelled.
        Err(assets::TrayStop::Cancelled) => {
            env.settle(request_id);
            return None;
        }
        Err(assets::TrayStop::Refused(message)) => {
            env.fail(request_id, item.item_id, message);
            return None;
        }
    };
    Some(Arc::new(ItemJob {
        request_id,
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
    let picture = match gpu_picture(job) {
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
fn gpu_picture(job: &ItemJob) -> Result<PreparedPicture, DeclineReason> {
    let scene = &job.item.scene;
    let camera = Camera::new(scene.yaw, scene.pitch, scene.distance, DEFAULT_FOV_DEG)
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan);
    let finishes = render_core::resolve_facet_finishes(scene);
    let material = scene.traced_material();
    let surfaces = scene.effects.surfaces();
    let reference = GpuSceneRef {
        camera: &camera,
        width: scene.width,
        height: scene.height,
        planes: &scene.planes,
        facet_finishes: &finishes,
        material: &material,
        max_bounces: scene.max_bounces,
        environment: assets::environment_for(scene, None, job.tray.view()),
        estimator: Some(scene.estimator),
    };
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
            StreamOutcome::Done { accum, .. } => {
                env.traced(request_id, &job.item);
                env.picture(request_id, &job.item, accum);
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
        let finished = !job.cancel.load(Ordering::Relaxed)
            && trace_cpu_item(env, job.request_id, &job.item, job.tray.view(), &job.cancel);
        if !finished {
            env.settle(job.request_id);
        }
    }
}
