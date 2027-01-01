//! Latest-request-wins background precomputation for the live tray.
//!
//! One named builder thread (`tray-shadow`) serves the newest request only: a newer request
//! cancels the running build through its token and replaces any pending one, and a result is
//! published only while its exact key is still the wanted one, so a stale completion is dropped.
//!
//! **Reuse.** The previous map keeps lighting the picture after a change of the light alone: the
//! reuse key ([`Planned::stone`]) is the stone, its material and the bounce depth with the
//! lighting reset, so a new cut, material or `max_bounces` never shows the old map.
//! [`ReadyMap::exact`] tells the loop whether the map is the one of this light; where remote
//! samples are involved, it waits for the exact one.
//!
//! **Cancellation.** Every job owns a token; replacing the request, turning the shadow off, an
//! unsupported light and dropping the worker all set it, and the build polls it.
//!
//! **Panics.** A panic inside a build is caught and published as [`Refusal::Failed`], so the view
//! carries on without the shadow (and shows the note) instead of waiting on a dead thread, and the
//! worker keeps serving later requests. The failed key is not retried until the request changes.
//!
//! **Wake.** A published build wakes the render loop, which may be parked with no other reason
//! to look for it.
use super::context::wake::LoopWake;
use crate::gui::{background::guarded, thread_start::start_view_worker};
use pleochroma::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            LightingPreset,
            environment::tray_shadow::{
                TrayShadowInput, TrayShadowKey, TrayShadowMap, TrayShadowOff, TrayShadowQuality,
                tray_shadow_key,
            },
        },
    },
    render_setup::{StoneShadowRequest, stone_shadow_for_with_threads},
    renderer::tonemap::live_cpu_budget,
};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Why the live view has no stone shadow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The lighting or geometry cannot carry a shadow.
    Off(TrayShadowOff),
    /// The background build panicked; the view proceeds without the shadow.
    Failed,
    /// The system refused the builder's thread; the view proceeds without the shadow.
    NoThread,
}
impl Refusal {
    /// Sentence for the viewport note.
    pub(super) const fn message(self) -> &'static str {
        match self {
            Self::Off(reason) => reason.message(),
            Self::Failed => "Stone shadow could not be computed; the picture is drawn without it.",
            Self::NoThread => {
                "Stone shadow: the worker thread could not be created; the picture is drawn \
                 without it."
            }
        }
    }
}

/// Owned inputs for a background preview; camera and exposure do not affect its key.
#[derive(Clone)]
pub(super) struct Request {
    /// Shared facet planes.
    pub planes: Arc<Vec<GpuFacetPlane>>,
    /// Shared subtractive tools.
    pub tools: Arc<Vec<ToolPrimitive>>,
    /// Resolved optical material.
    pub material: GemMaterial,
    /// Analytic studio lighting.
    pub preset: LightingPreset,
    /// Light azimuth in radians.
    pub yaw: f32,
    /// Light elevation in radians.
    pub pitch: f32,
    /// Resolved tray radiance; zero declines the request.
    pub backdrop: f32,
    /// Maximum photon transport depth.
    pub max_bounces: u32,
}
impl Request {
    fn input(&self) -> TrayShadowInput<'_> {
        TrayShadowInput {
            geom: StoneGeometry {
                planes: &self.planes,
                tools: &self.tools,
            },
            material: &self.material,
            preset: self.preset,
            yaw: self.yaw,
            pitch: self.pitch,
            max_bounces: self.max_bounces,
        }
    }
    fn key(&self) -> TrayShadowKey {
        tray_shadow_key(&self.input(), TrayShadowQuality::Preview)
    }
    /// The key with the lighting reset: the same stone, material and bounce depth.
    fn stone_key(&self) -> TrayShadowKey {
        let mut input = self.input();
        input.preset = LightingPreset::IsoHemisphere;
        input.yaw = 0.0;
        input.pitch = 0.0;
        tray_shadow_key(&input, TrayShadowQuality::Preview)
    }
}

/// A [`Request`] with its two keys hashed once, so the render loop can keep one per scene
/// generation instead of hashing the geometry every frame.
pub(super) struct Planned {
    request: Request,
    key: TrayShadowKey,
    stone: TrayShadowKey,
}
impl Planned {
    /// Hashes `request`'s exact key and its reuse (stone) key.
    pub(super) fn new(request: Request) -> Self {
        let key = request.key();
        let stone = request.stone_key();
        Self {
            request,
            key,
            stone,
        }
    }
}

/// What a build publishes: the exact key, the stone key and the map or the reason for none.
type Built = (
    TrayShadowKey,
    TrayShadowKey,
    Result<Option<Arc<TrayShadowMap>>, Refusal>,
);
struct Job {
    request: Request,
    key: TrayShadowKey,
    stone: TrayShadowKey,
    cancel: Arc<AtomicBool>,
}
#[derive(Default)]
struct Slot {
    pending: Option<Job>,
    result: Option<Built>,
    stop: bool,
}

/// The threads a background build may use: half of the tracer's share, so the live passes keep
/// their cores.
fn build_threads() -> NonZeroUsize {
    NonZeroUsize::new((live_cpu_budget::partition().0 / 2).max(1)).unwrap_or(NonZeroUsize::MIN)
}

/// Builds one job's map.
fn build(job: &Job) -> Result<Option<Arc<TrayShadowMap>>, Refusal> {
    let r = &job.request;
    let env = r
        .preset
        .studio(1.0, r.yaw, r.pitch)
        .with_backdrop(r.backdrop);
    stone_shadow_for_with_threads(
        StoneShadowRequest {
            enabled: true,
            environment: env,
            geom: r.input().geom,
            material: &r.material,
            max_bounces: r.max_bounces,
            quality: TrayShadowQuality::Preview,
        },
        &job.cancel,
        &mut |_| {},
        build_threads(),
    )
    .map_err(Refusal::Off)
}

/// The builder's life: serves the newest request until the worker is dropped. A build that
/// panics is answered with [`Refusal::Failed`], and the next request is served.
fn serve(delivery: &Delivery, build: impl Fn(&Job) -> Result<Option<Arc<TrayShadowMap>>, Refusal>) {
    loop {
        let (lock, requested) = &*delivery.shared;
        let mut slot = lock.lock().unwrap_or_else(PoisonError::into_inner);
        while slot.pending.is_none() && !slot.stop {
            slot = requested.wait(slot).unwrap_or_else(PoisonError::into_inner);
        }
        if slot.stop {
            return;
        }
        // The wait ends only with a request or a stop.
        let Some(job) = slot.pending.take() else {
            continue;
        };
        drop(slot);
        let result =
            guarded("The Stone Shadow", || build(&job)).unwrap_or(Err(Refusal::Failed));
        delivery.deliver((job.key, job.stone, result), &job.cancel);
    }
}

/// The builder's end of the slot: publishes a finished build and wakes the render loop.
pub(super) struct Delivery {
    shared: Arc<(Mutex<Slot>, Condvar)>,
    wake: Arc<LoopWake>,
}

impl Delivery {
    /// Publishes `built` unless its request was replaced (`cancel`), then wakes the loop.
    fn deliver(&self, built: Built, cancel: &AtomicBool) {
        let mut slot = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        if cancel.load(Ordering::Acquire) {
            return;
        }
        slot.result = Some(built);
        drop(slot);
        self.wake.notify();
    }

    /// Takes the pending request and publishes `result` for it, as the builder would; whether
    /// one was pending.
    #[cfg(test)]
    fn answer_pending(&self, result: Result<Option<Arc<TrayShadowMap>>, Refusal>) -> bool {
        let job = self
            .shared
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending
            .take();
        let Some(job) = job else {
            return false;
        };
        self.deliver((job.key, job.stone, result), &job.cancel);
        true
    }

    /// Publishes `map` as the finished build of the pending request.
    #[cfg(test)]
    pub(super) fn deliver_pending(&self, map: Arc<TrayShadowMap>) -> bool {
        self.answer_pending(Ok(Some(map)))
    }

    /// Takes the pending request and publishes it as failed, as a builder whose build
    /// panicked would; whether one was pending.
    #[cfg(test)]
    pub(super) fn fail_pending(&self) -> bool {
        self.answer_pending(Err(Refusal::Failed))
    }
}

/// A map that may light the picture.
pub(super) struct ReadyMap {
    /// The shadow map.
    pub(super) map: Arc<TrayShadowMap>,
    /// Built for exactly this light.
    pub(super) exact: bool,
}

/// Manages one background builder and publishes only the latest requested result.
pub(super) struct TrayShadowWorker {
    shared: Arc<(Mutex<Slot>, Condvar)>,
    cancel: Option<Arc<AtomicBool>>,
    wanted: Option<TrayShadowKey>,
    ready: Option<(TrayShadowKey, TrayShadowKey, Arc<TrayShadowMap>)>,
    /// Current lighting or geometry restriction, if any.
    pub(super) refusal: Option<Refusal>,
    /// Whether the builder's thread was refused, so that nothing would answer a request.
    no_builder: bool,
}
impl TrayShadowWorker {
    /// Starts the background builder, which notifies `wake` with each published build. If the
    /// system refuses the thread, every request is answered with [`Refusal::NoThread`].
    pub(super) fn spawn(wake: Arc<LoopWake>) -> Self {
        let (mut this, delivery) = Self::without_builder(wake);
        let spawned = start_view_worker("tray-shadow", move || serve(&delivery, build));
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the stone shadow builder");
            this.no_builder = true;
        }
        this
    }

    /// The worker and the builder's end of its slot, with no builder thread yet.
    pub(super) fn without_builder(wake: Arc<LoopWake>) -> (Self, Delivery) {
        let shared = Arc::new((Mutex::new(Slot::default()), Condvar::new()));
        let delivery = Delivery {
            shared: Arc::clone(&shared),
            wake,
        };
        let this = Self {
            shared,
            cancel: None,
            wanted: None,
            ready: None,
            refusal: None,
            no_builder: false,
        };
        (this, delivery)
    }
    /// The map this frame is lit with, if there is a compatible one. Why there is none is in
    /// `refusal`.
    ///
    /// `allow_new` is false while tracing is suspended: a changed request then starts no build
    /// (the ready map stays, and a build already running still lands).
    pub(super) fn update(
        &mut self,
        request: Option<&Planned>,
        allow_new: bool,
    ) -> Option<ReadyMap> {
        let Some(planned) = request else {
            if self.wanted.is_some() {
                self.cancel();
            }
            self.ready = None;
            self.refusal = None;
            return None;
        };
        let request = &planned.request;
        let decline = if !request.preset.tray_options_apply() {
            Some(if request.preset.is_uv_lamp() {
                TrayShadowOff::UvLamp
            } else {
                TrayShadowOff::StaysWithViewer
            })
        } else if request.backdrop <= 0.0 {
            Some(TrayShadowOff::AsLit)
        } else {
            None
        };
        if let Some(reason) = decline {
            if self.wanted.is_some() {
                self.cancel();
            }
            self.refusal = Some(Refusal::Off(reason));
            return None;
        }
        if self.no_builder {
            self.refusal = Some(Refusal::NoThread);
            return None;
        }
        let (key, stone) = (planned.key, planned.stone);
        if allow_new && self.wanted != Some(key) {
            self.cancel();
            self.wanted = Some(key);
            self.refusal = None;
            let cancel = Arc::new(AtomicBool::new(false));
            self.cancel = Some(Arc::clone(&cancel));
            let (lock, wake) = &*self.shared;
            lock.lock().unwrap_or_else(PoisonError::into_inner).pending = Some(Job {
                request: request.clone(),
                key,
                stone,
                cancel,
            });
            wake.notify_one();
        }
        let result = self
            .shared
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .result
            .take();
        if let Some((result_key, result_stone, result)) = result
            && self.wanted == Some(result_key)
        {
            match result {
                Ok(Some(map)) => {
                    self.ready = Some((result_key, result_stone, map));
                    self.refusal = None;
                }
                Ok(None) => {}
                Err(reason) => {
                    self.ready = None;
                    self.refusal = Some(reason);
                }
            }
        }
        compatible(self.ready.as_ref(), key, stone).map(|(map, exact)| ReadyMap {
            map: Arc::clone(map),
            exact,
        })
    }
    fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        self.wanted = None;
        let mut slot = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.pending = None;
        slot.result = None;
    }
}

/// A map of another light may be shown only for the same stone; the flag says whether it is the
/// map of this light.
fn compatible<T>(
    ready: Option<&(TrayShadowKey, TrayShadowKey, T)>,
    key: TrayShadowKey,
    stone: TrayShadowKey,
) -> Option<(&T, bool)> {
    ready
        .filter(|(_, s, _)| *s == stone)
        .map(|(k, _, map)| (map, *k == key))
}
impl Drop for TrayShadowWorker {
    fn drop(&mut self) {
        self.cancel();
        let (lock, wake) = &*self.shared;
        lock.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Waits for `wake` to move past `seen`, at most two minutes.
    fn wait_for_wake(wake: &Arc<LoopWake>, seen: u64) {
        let wake = Arc::clone(wake);
        let (woken, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            wake.wait_after(seen);
            let _ = woken.send(());
        });
        wait.recv_timeout(std::time::Duration::from_secs(120))
            .expect("the build wakes the loop");
    }

    fn request(preset: LightingPreset, yaw: f32) -> Request {
        Request {
            planes: Arc::new(Vec::new()),
            tools: Arc::new(Vec::new()),
            material: GemMaterial::diamond(),
            preset,
            yaw,
            pitch: 0.5,
            backdrop: 0.5,
            max_bounces: 8,
        }
    }

    fn planned(preset: LightingPreset, yaw: f32) -> Planned {
        Planned::new(request(preset, yaw))
    }

    // A worker without a thread allows deterministic injected completions without building a map.
    fn synthetic_worker() -> TrayShadowWorker {
        TrayShadowWorker {
            shared: Arc::new((Mutex::new(Slot::default()), Condvar::new())),
            cancel: None,
            wanted: None,
            ready: None,
            refusal: None,
            no_builder: false,
        }
    }

    /// A refused builder thread leaves the view without a shadow and says why, and queues
    /// nothing that would never be answered.
    #[test]
    fn a_refused_builder_answers_every_request_with_the_reason() {
        let mut worker = synthetic_worker();
        worker.no_builder = true;
        let request = planned(LightingPreset::LightTent, 0.0);
        for call in ["first", "second"] {
            let map = worker.update(Some(&request), true);
            assert!(map.is_none(), "{call}");
            assert_eq!(worker.refusal, Some(Refusal::NoThread), "{call}");
        }
        assert!(worker.shared.0.lock().unwrap().pending.is_none());
        assert!(
            Refusal::NoThread
                .message()
                .contains("thread could not be created")
        );
    }

    /// A prior light shows only for the same stone, and the map of this light is named so.
    #[test]
    fn compatible_map_keeps_only_the_same_stone_and_names_the_exact_one() {
        let ready = (TrayShadowKey(1), TrayShadowKey(2), 42);
        assert_eq!(
            compatible(Some(&ready), TrayShadowKey(3), TrayShadowKey(2)),
            Some((&42, false))
        );
        assert_eq!(
            compatible(Some(&ready), TrayShadowKey(1), TrayShadowKey(2)),
            Some((&42, true))
        );
        assert_eq!(
            compatible(Some(&ready), TrayShadowKey(1), TrayShadowKey(4)),
            None
        );
        assert_eq!(
            compatible::<i32>(None, TrayShadowKey(1), TrayShadowKey(2)),
            None
        );
    }

    /// A newer request cancels the older job, and the older job's completion is dropped.
    #[test]
    fn newest_request_cancels_the_previous_and_rejects_stale_completion() {
        let mut worker = synthetic_worker();
        let old = planned(LightingPreset::LightTent, 0.0);
        let (old_key, stone) = (old.key, old.stone);
        worker.update(Some(&old), true);
        let old_cancel = Arc::clone(worker.cancel.as_ref().expect("old job"));
        let new = planned(LightingPreset::LightTent, 0.3);
        let new_key = new.key;
        worker.update(Some(&new), true);
        assert!(old_cancel.load(Ordering::Acquire));
        let failed = Refusal::Off(TrayShadowOff::DegenerateStone);
        worker.shared.0.lock().unwrap().result = Some((old_key, stone, Err(failed)));
        assert!(worker.update(Some(&new), true).is_none());
        assert!(worker.refusal.is_none());
        assert!(worker.shared.0.lock().unwrap().result.is_none());
        worker.shared.0.lock().unwrap().result = Some((new_key, stone, Err(failed)));
        assert!(worker.update(Some(&new), true).is_none());
        assert_eq!(worker.refusal, Some(failed));
    }

    /// An unsupported light or turning the shadow off cancels the job and starts no retry.
    #[test]
    fn unsupported_lighting_and_disable_cancel_without_retrying() {
        let mut worker = synthetic_worker();
        worker.update(Some(&planned(LightingPreset::LightTent, 0.0)), true);
        let token = Arc::clone(worker.cancel.as_ref().unwrap());
        worker.update(Some(&planned(LightingPreset::Aset, 0.0)), true);
        assert!(token.load(Ordering::Acquire));
        assert_eq!(
            worker.refusal,
            Some(Refusal::Off(TrayShadowOff::StaysWithViewer))
        );
        assert!(worker.shared.0.lock().unwrap().pending.is_none());
        worker.update(None, true);
        assert!(worker.refusal.is_none());
        assert!(worker.wanted.is_none());
    }

    /// A switch to the grading tray cancels the light tent's pending build, gives no map
    /// and names the reason; a result that arrives late is not applied, also after the switch
    /// back. Fails if the worker declines only the contrast view.
    #[test]
    fn the_shadow_worker_declines_the_grading_tray() {
        let mut worker = synthetic_worker();
        let tent = planned(LightingPreset::LightTent, 0.0);
        let (key, stone) = (tent.key, tent.stone);
        worker.update(Some(&tent), true);
        let token = Arc::clone(worker.cancel.as_ref().expect("a pending build"));
        for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
            worker.shared.0.lock().unwrap().result = Some((key, stone, Err(Refusal::Failed)));
            let map = worker.update(Some(&planned(preset, 0.0)), true);
            assert!(map.is_none(), "{preset:?}");
            assert_eq!(
                worker.refusal,
                Some(Refusal::Off(TrayShadowOff::StaysWithViewer)),
                "{preset:?}"
            );
        }
        assert!(token.load(Ordering::Acquire));
        assert!(worker.shared.0.lock().unwrap().pending.is_none());
        // Back to the light tent: a new build is asked for and the late answer is gone.
        worker.update(Some(&tent), true);
        assert!(worker.refusal.is_none());
        assert!(worker.shared.0.lock().unwrap().pending.is_some());
        assert!(worker.shared.0.lock().unwrap().result.is_none());
    }

    /// The real builder thread wakes the render loop with the build it publishes. Fails
    /// without the wake: the wait never ends.
    #[test]
    fn a_published_build_wakes_the_render_loop() {
        let wake: Arc<LoopWake> = Arc::default();
        let mut worker = TrayShadowWorker::spawn(Arc::clone(&wake));
        let seen = wake.epoch();
        let request = planned(LightingPreset::LightTent, 0.0);
        worker.update(Some(&request), true);
        wait_for_wake(&wake, seen);
        // A stone without planes is declined by the renderer.
        worker.update(Some(&request), true);
        assert!(matches!(worker.refusal, Some(Refusal::Off(_))));
    }

    /// Dropping the worker cancels its job and releases the shared slot.
    #[test]
    fn drop_releases_the_worker_slot_and_cancels_pending_work() {
        let mut worker = synthetic_worker();
        worker.update(Some(&planned(LightingPreset::LightTent, 0.0)), true);
        let token = Arc::clone(worker.cancel.as_ref().unwrap());
        let shared = Arc::downgrade(&worker.shared);
        drop(worker);
        assert!(token.load(Ordering::Acquire));
        assert!(shared.upgrade().is_none());
    }

    /// While tracing is suspended, a changed request starts no build.
    #[test]
    fn a_suspended_view_starts_no_new_build() {
        let mut worker = synthetic_worker();
        worker.update(Some(&planned(LightingPreset::LightTent, 0.0)), false);
        assert!(worker.wanted.is_none());
        assert!(worker.shared.0.lock().unwrap().pending.is_none());
        worker.update(Some(&planned(LightingPreset::LightTent, 0.0)), true);
        assert!(worker.wanted.is_some());
    }

    /// The reuse key follows the bounce depth but not the light.
    #[test]
    fn the_stone_key_follows_the_bounce_depth_and_not_the_light() {
        let base = planned(LightingPreset::LightTent, 0.0);
        let moved = planned(LightingPreset::LightTent, 0.4);
        assert_ne!(base.key, moved.key);
        assert_eq!(base.stone, moved.stone);
        let mut deeper = request(LightingPreset::LightTent, 0.0);
        deeper.max_bounces = 16;
        assert_ne!(base.stone, Planned::new(deeper).stone);
    }

    /// A panicking build is answered as failed, and the builder serves the next request.
    #[test]
    fn a_panicking_build_is_told_and_the_builder_serves_the_next_request() {
        let wake: Arc<LoopWake> = Arc::default();
        let (mut worker, delivery) = TrayShadowWorker::without_builder(Arc::clone(&wake));
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let builder = std::thread::spawn(move || {
            serve(&delivery, |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                assert!(counted.load(Ordering::SeqCst) > 1, "injected build failure");
                Ok(None)
            });
        });

        let first = planned(LightingPreset::LightTent, 0.0);
        let seen = wake.epoch();
        worker.update(Some(&first), true);
        wait_for_wake(&wake, seen);
        worker.update(Some(&first), true);
        assert_eq!(worker.refusal, Some(Refusal::Failed));

        let second = planned(LightingPreset::LightTent, 0.3);
        let seen = wake.epoch();
        worker.update(Some(&second), true);
        wait_for_wake(&wake, seen);
        worker.update(Some(&second), true);
        assert_eq!(worker.refusal, None);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        drop(worker);
        assert!(builder.join().is_ok());
    }
}
