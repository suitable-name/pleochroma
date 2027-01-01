//! The gemological-metrics worker: evaluates the optical metrics of the pose on screen off
//! the render thread, so a light, cut or material change never stalls tracing.
//!
//! One evaluation rates one pose with the full set of figures, which follows the light of
//! every cell of the view and of the four turned views of its rock (see
//! `pleochroma::color::metrics`). Run inline, that would hold the render loop. The loop only
//! *requests* an evaluation when its inputs differ from the last request, and keeps using the
//! last published result until a newer one lands.
//!
//! A request is one snapshot of everything its figures depend on, and the published
//! [`ViewFigures`] says what they were scored under, so the window never pairs a result with
//! the lighting of a later moment. A view within half a degree of table-up is rated at the
//! pose of the ratings ([`is_table_up`]).
//!
//! # Scheduling
//!
//! Requests are debounced: the worker starts once [`DEBOUNCE`] has passed without a newer
//! request, so an orbit or a slider drag costs one evaluation after the gesture settles,
//! not one per intermediate pose. [`MAX_DEFER`] bounds that wait, so a gesture that never
//! settles still refreshes the numbers about twice a second. The very first request runs
//! immediately. The thread is an ordinary OS thread, not a rayon task, and does not touch
//! the trace thread pool. It starts with the first request.
//!
//! Every request is answered: an evaluation that panics, and a refused thread, publish a
//! result without figures that carries the sentence the card shows in their place.

use super::{context::wake::LoopWake, frame_helpers::push_metrics_to_ui};
use crate::gui::{
    background::guarded,
    thread_start::{refusal_sentence, start_view_worker},
};
use pleochroma::{
    color::metrics::finishes_hash,
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, FacetFinish, LightingPreset,
            camera::{FACE_UP_PITCH, is_table_up},
        },
    },
    render_setup::hash_geometry,
    renderer::env_map::{EnvRotation, EnvironmentMap},
};
use slint::{ComponentHandle, Weak};
use std::{
    borrow::Cow,
    path::Path,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod figures;

use figures::Evaluator;
pub(super) use figures::NOT_YET_EVALUATED;
#[cfg(any(test, feature = "ui-harness"))]
pub use figures::{ViewScoredUnder, held_stone_key};
pub use figures::{ViewFigures, newest_only, stone_key_of};

/// Quiet time after the latest request before the worker starts evaluating it.
pub(super) const DEBOUNCE: Duration = Duration::from_millis(100);

/// Longest a pending request may wait while newer requests keep replacing it.
pub(super) const MAX_DEFER: Duration = Duration::from_millis(500);

/// What the card says when an evaluation panicked.
const NOT_COMPUTED: &str = "The figures of this view could not be computed.";

/// What the card says while the system refuses the worker its thread.
const WAITING: &str = "The figures wait for a free worker thread.";

/// The loaded HDR map of a frame, which replaces the preset's rig as the lighting.
#[derive(Clone, Copy)]
pub(super) struct ViewMap<'a> {
    /// The loaded map.
    pub(super) map: &'a Arc<EnvironmentMap>,
    /// The turn of the map as the frame draws it, at the camera's own yaw.
    ///
    /// A map that follows the camera keeps this turn when a table-up view is rated at yaw 0:
    /// the turn is taken from the real camera yaw before the pose snaps, once. A turn about
    /// the line of sight moves no light on the stone, so the snapped rating is that of the
    /// light of the frame on the unturned stone.
    pub(super) rotation: EnvRotation,
    /// The file the map was decoded from.
    pub(super) source: Option<&'a str>,
}

impl<'a> ViewMap<'a> {
    /// What a caption calls the map: its file name.
    fn name(self) -> Cow<'a, str> {
        self.source
            .and_then(|source| Path::new(source).file_name())
            .map_or(Cow::Borrowed("the HDR map"), |name| name.to_string_lossy())
    }
}

/// Everything one evaluation reads.
struct Request {
    /// The identity of the request, counted from 1 by [`Shared::submit`].
    id: u64,
    planes: Arc<Vec<GpuFacetPlane>>,
    /// The concave tools cut out of `planes`; empty for a planar stone.
    tools: Arc<Vec<ToolPrimitive>>,
    /// The finish of each facet, as the viewport renders it (authored frosting and the frosted
    /// girdle); empty for a polished stone.
    finishes: Arc<Vec<FacetFinish>>,
    /// `hash_geometry` of the planes and tools.
    planes_hash: u64,
    /// `finishes_hash` of the finish list.
    finishes_hash: u64,
    material: GemMaterial,
    /// The shown library design's own material, see [`SharedGeometry::own_material`]. No
    /// figure reads it.
    own_material: Option<Arc<str>>,
    /// `[yaw, pitch, light_yaw, light_pitch]`, the camera angles as rated: those of the
    /// ratings for a table-up view, else the camera's.
    pose: [f32; 4],
    /// Whether the view is table-up.
    table_up: bool,
    /// The selected lighting preset: the metrics are scored under the radiance the viewport
    /// is lit with.
    lighting_preset: LightingPreset,
    /// The loaded HDR panorama, which replaces the preset's rig as the lighting.
    env_map: Option<Arc<EnvironmentMap>>,
    /// The file name of [`Self::env_map`]; empty without a map. No figure reads it.
    env_name: Arc<str>,
    /// The turn of [`Self::env_map`] at the real camera yaw; the identity without a map.
    env_rotation: EnvRotation,
    head_shadow_deg: f32,
}

impl Request {
    /// The environment this request is scored under: the loaded panorama if any, else the
    /// preset's rig at the request's light pose.
    fn environment(&self) -> EnvironmentSource<'_> {
        let [_, _, light_yaw, light_pitch] = self.pose;
        self.env_map.as_deref().map_or_else(
            || {
                self.lighting_preset
                    .studio(1.0, light_yaw, light_pitch)
                    .with_head_shadow(self.head_shadow_deg)
            },
            |map| EnvironmentSource::hdr(map).with_hdr_rotation(self.env_rotation),
        )
    }
}

/// Whether two optional panoramas are the same loaded map (or both absent).
fn same_env_map(a: Option<&Arc<EnvironmentMap>>, b: Option<&Arc<EnvironmentMap>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// The shared facet planes and concave tools of one stone, as the render loop holds them:
/// a queued request clones the `Arc`s instead of copying the data. `finishes` is the frame's
/// finish list (empty when nothing is frosted); only a changed stone copies it.
#[derive(Clone, Copy)]
pub(super) struct SharedGeometry<'a> {
    pub(super) planes: &'a Arc<Vec<GpuFacetPlane>>,
    pub(super) tools: &'a Arc<Vec<ToolPrimitive>>,
    pub(super) finishes: &'a [FacetFinish],
    /// The own material of the library design on the viewport, `None` for any other stone:
    /// the published result says it, so the caption never pairs a result with another row's.
    pub(super) own_material: Option<&'a Arc<str>>,
}

/// A request waiting out its debounce.
struct Pending {
    request: Request,
    first_queued: Instant,
    last_changed: Instant,
}

impl Pending {
    /// When the worker may start: [`DEBOUNCE`] after the last change, but never later
    /// than [`MAX_DEFER`] after the request first queued, and at once while nothing has
    /// been published yet.
    fn due_at(&self, have_result: bool) -> Instant {
        if have_result {
            (self.last_changed + DEBOUNCE).min(self.first_queued + MAX_DEFER)
        } else {
            self.first_queued
        }
    }
}

#[derive(Default)]
struct State {
    pending: Option<Pending>,
    published: Option<ViewFigures>,
    /// How many requests were submitted: the identity of the last one.
    requests: u64,
    /// Bumped by every publication; `0` until the first.
    version: u64,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    closed: AtomicBool,
    view_closed: Arc<AtomicBool>,
}

impl Shared {
    fn cancelled(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.view_closed.load(Ordering::Acquire)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the pending request, keeping the time the first one queued, and returns
    /// the number it gave the new one.
    fn submit(&self, mut request: Request) -> Option<u64> {
        let now = Instant::now();
        let mut state = self.lock();
        if self.cancelled() {
            return None;
        }
        state.requests += 1;
        let id = state.requests;
        request.id = id;
        let first_queued = state
            .pending
            .as_ref()
            .map_or(now, |pending| pending.first_queued);
        state.pending = Some(Pending {
            request,
            first_queued,
            last_changed: now,
        });
        drop(state);
        self.wake.notify_one();
        Some(id)
    }

    /// Blocks until a request is due and takes it; `None` once the handle is gone.
    fn next_due(&self) -> Option<Request> {
        let mut state = self.lock();
        loop {
            if self.cancelled() {
                return None;
            }
            let have_result = state.published.is_some();
            let due = state
                .pending
                .as_ref()
                .map(|pending| pending.due_at(have_result));
            state = match due {
                None => self
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(due) => {
                    let now = Instant::now();
                    if now >= due {
                        return state.pending.take().map(|pending| pending.request);
                    }
                    self.wake
                        .wait_timeout(state, due - now)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
    }

    fn publish(&self, evaluated: &ViewFigures) -> bool {
        let mut state = self.lock();
        if self.cancelled() {
            return false;
        }
        state.published = Some(evaluated.clone());
        state.version += 1;
        true
    }
}

/// The worker's end: publishes an evaluation and wakes the render loop, which may be parked
/// with no other reason to look for it.
#[derive(Clone)]
pub(super) struct MetricsPublisher {
    shared: Arc<Shared>,
    wake: Arc<LoopWake>,
}

impl MetricsPublisher {
    fn publish(&self, evaluated: &ViewFigures) {
        if self.shared.publish(evaluated) {
            self.wake.notify();
        }
    }

    /// Publishes a result the way the worker thread does.
    #[cfg(test)]
    pub(super) fn publish_one(&self) {
        self.publish(&NOT_YET_EVALUATED);
    }
}

/// The result of `request`. A panic is answered too, or the card would keep older figures.
fn answer(
    evaluator: &mut Evaluator,
    request: &Request,
    evaluate: impl FnOnce(&mut Evaluator, &Request) -> Option<ViewFigures>,
) -> Option<ViewFigures> {
    let Ok(figures) = guarded("The figures of the view", || {
        #[cfg(any(test, feature = "ui-harness"))]
        let _evaluation =
            crate::harness_support::view_workers::ViewWorkers::begin_metrics_evaluation();
        evaluate(&mut *evaluator, request)
    }) else {
        // The kept trace may be half built.
        *evaluator = Evaluator::new();
        return Some(figures::failed((request.id, request.table_up), NOT_COMPUTED));
    };
    figures
}

/// The worker thread's body: evaluate what is due, publish, repeat until closed.
fn run(
    publisher: &MetricsPublisher,
    mut evaluate: impl FnMut(&mut Evaluator, &Request, &(dyn Fn() -> bool + Sync)) -> Option<ViewFigures>,
) {
    let mut evaluator = Evaluator::new();
    let cancelled = || publisher.shared.cancelled();
    while let Some(request) = publisher.shared.next_due() {
        if cancelled() {
            return;
        }
        if let Some(figures) = answer(&mut evaluator, &request, |evaluator, request| {
            evaluate(evaluator, request, &cancelled)
        }) {
            publisher.publish(&figures);
        }
    }
}

/// What the last queued request was built from, to tell whether the next inputs differ.
struct Submitted {
    /// `hash_geometry` of the planes and tools: the planes' own `hash_planes` for a
    /// planar stone, so nothing keyed on it moves.
    planes_hash: u64,
    /// `finishes_hash` of the finish list: `0` for a polished stone.
    finishes_hash: u64,
    material: GemMaterial,
    own_material: Option<Arc<str>>,
    pose: [f32; 4],
    lighting_preset: LightingPreset,
    env_map: Option<Arc<EnvironmentMap>>,
    env_name: Arc<str>,
    env_rotation: EnvRotation,
    head_shadow_deg: f32,
}

/// The stone content the last geometry and finish hashes were computed from: the shared
/// plane and tool buffers by `Arc` identity (kept here, so their addresses cannot be reused
/// and copy-on-write cannot change their bytes in place) and the finish list by value. Equal
/// inputs reuse the hashes, so an idle request hashes nothing.
struct HashedStone {
    planes: Arc<Vec<GpuFacetPlane>>,
    tools: Arc<Vec<ToolPrimitive>>,
    finishes: Vec<FacetFinish>,
    planes_hash: u64,
    finishes_hash: u64,
}

/// The render thread's handle on the metrics worker.
pub(super) struct MetricsWorker {
    shared: Arc<Shared>,
    submitted: Option<Submitted>,
    /// The stone content the last hashes were computed from.
    hashed: Option<HashedStone>,
    /// How many times the stone content was hashed (a test seam, per instance).
    #[cfg(test)]
    hashes: usize,
    /// The end a started thread gets.
    publisher: MetricsPublisher,
    /// Whether a thread, or a test, serves the requests.
    running: bool,
}

impl MetricsWorker {
    /// The worker's thread starts with the first request, and again with the next one after
    /// a refusal.
    pub(super) fn for_view(wake: Arc<LoopWake>, view_closed: Arc<AtomicBool>) -> Self {
        let (mut this, _) = Self::channel(wake, view_closed);
        this.running = false;
        this
    }

    #[cfg(test)]
    fn new(wake: Arc<LoopWake>) -> Self {
        Self::for_view(wake, Arc::default())
    }

    /// Starts the thread if none runs. A refusal answers request `id`; the request stays
    /// queued, and the next one tries again.
    fn ensure_thread(&mut self, id: u64, table_up: bool) {
        if self.running || self.shared.cancelled() {
            return;
        }
        let publisher = self.publisher.clone();
        match start_view_worker("metrics", move || run(&publisher, Evaluator::evaluate_while)) {
            Ok(()) => self.running = true,
            Err(error) => {
                tracing::warn!("{}", refusal_sentence("The figures of the view", &error));
                self.publisher
                    .publish(&figures::failed((id, table_up), WAITING));
            }
        }
    }

    /// The handle and the worker's end of it, with no thread yet.
    #[cfg(test)]
    pub(super) fn without_thread(wake: Arc<LoopWake>) -> (Self, MetricsPublisher) {
        Self::channel(wake, Arc::default())
    }

    fn channel(wake: Arc<LoopWake>, view_closed: Arc<AtomicBool>) -> (Self, MetricsPublisher) {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
            view_closed,
        });
        let publisher = MetricsPublisher {
            shared: Arc::clone(&shared),
            wake,
        };
        let this = Self {
            shared,
            submitted: None,
            hashed: None,
            #[cfg(test)]
            hashes: 0,
            publisher: publisher.clone(),
            running: true,
        };
        (this, publisher)
    }

    /// `(planes_hash, finishes_hash)` of these inputs: the hashes of the last stone content
    /// while the plane and tool buffers are the same `Arc`s and the finish list is equal,
    /// computed otherwise. The `Arc`s are kept until the next change, so their addresses
    /// cannot be reused and their bytes cannot be mutated in place while compared by
    /// identity.
    fn stone_hashes(
        &mut self,
        planes: &Arc<Vec<GpuFacetPlane>>,
        tools: &Arc<Vec<ToolPrimitive>>,
        finishes: &[FacetFinish],
    ) -> (u64, u64) {
        if let Some(last) = &self.hashed
            && Arc::ptr_eq(&last.planes, planes)
            && Arc::ptr_eq(&last.tools, tools)
            && last.finishes.as_slice() == finishes
        {
            return (last.planes_hash, last.finishes_hash);
        }
        #[cfg(test)]
        {
            self.hashes += 1;
        }
        let planes_hash = hash_geometry(StoneGeometry { planes, tools });
        let frosting_hash = finishes_hash(finishes);
        self.hashed = Some(HashedStone {
            planes: Arc::clone(planes),
            tools: Arc::clone(tools),
            finishes: finishes.to_vec(),
            planes_hash,
            finishes_hash: frosting_hash,
        });
        (planes_hash, frosting_hash)
    }

    /// How many times the stone content was hashed (a test seam).
    #[cfg(test)]
    pub(super) const fn hashes(&self) -> usize {
        self.hashes
    }

    /// Queues an evaluation of these inputs unless they equal the last ones queued.
    ///
    /// `lighting_preset` and `env` are the lighting the viewport renders with: a loaded
    /// panorama and its turn at the camera yaw replace the preset's rig (see [`ViewMap`]).
    ///
    /// A table-up `pose` (see [`is_table_up`]) is rated at the pose of the ratings, yaw 0 and
    /// [`FACE_UP_PITCH`], so orbiting about the line of sight asks for nothing new unless a
    /// map follows the camera.
    ///
    /// Frosted facets and girdle (`geometry.finishes`) are part of the stone: changing them
    /// re-queues the evaluation, and the figures are scored on the frosted stone.
    ///
    /// Hashes the planes, tools and finishes on the calling thread only when the stone
    /// content changed since the last request: an unchanged stone reuses its hashes and an
    /// idle request costs nothing. The material is cloned only when
    /// it changed, and the finish list only when a request is queued.
    pub(super) fn request_with_head_shadow(
        &mut self,
        geometry: SharedGeometry<'_>,
        material: &GemMaterial,
        pose: [f32; 4],
        lighting_preset: LightingPreset,
        env: Option<ViewMap<'_>>,
        head_shadow_deg: f32,
    ) {
        let SharedGeometry {
            planes,
            tools,
            finishes,
            own_material,
        } = geometry;
        let env_map = env.map(|view| view.map);
        let env_name = env.map_or(Cow::Borrowed(""), ViewMap::name);
        let env_rotation = env.map_or(EnvRotation::IDENTITY, |view| view.rotation);
        let [_, pitch, light_yaw, light_pitch] = pose;
        let table_up = is_table_up(pitch);
        let pose = if table_up {
            [0.0, FACE_UP_PITCH, light_yaw, light_pitch]
        } else {
            pose
        };
        let (planes_hash, frosting_hash) = self.stone_hashes(planes, tools, finishes);
        if self.submitted.as_ref().is_some_and(|last| {
            last.planes_hash == planes_hash
                && last.finishes_hash == frosting_hash
                // By bits: a pose that is not a number equals itself, or every frame would
                // queue it again and its result would wake the loop for the next one.
                && last.pose.map(f32::to_bits) == pose.map(f32::to_bits)
                && last.material == *material
                && last.own_material.as_ref() == own_material
                && last.lighting_preset == lighting_preset
                && last.head_shadow_deg.to_bits() == head_shadow_deg.to_bits()
                && same_env_map(last.env_map.as_ref(), env_map)
                && *last.env_name == *env_name
                && last.env_rotation == env_rotation
        }) {
            return;
        }
        let env_name: Arc<str> = Arc::from(env_name.as_ref());
        let last = self.submitted.get_or_insert_with(|| Submitted {
            planes_hash,
            finishes_hash: frosting_hash,
            material: material.clone(),
            own_material: own_material.cloned(),
            pose,
            lighting_preset,
            env_map: env_map.cloned(),
            env_name: Arc::clone(&env_name),
            env_rotation,
            head_shadow_deg,
        });
        last.planes_hash = planes_hash;
        last.finishes_hash = frosting_hash;
        last.pose = pose;
        last.own_material = own_material.cloned();
        last.lighting_preset = lighting_preset;
        last.head_shadow_deg = head_shadow_deg;
        last.env_map = env_map.cloned();
        last.env_name = Arc::clone(&env_name);
        last.env_rotation = env_rotation;
        if last.material != *material {
            last.material.clone_from(material);
        }
        let id = self.shared.submit(Request {
            id: 0,
            planes: Arc::clone(planes),
            tools: Arc::clone(tools),
            finishes: Arc::new(finishes.to_vec()),
            planes_hash,
            finishes_hash: frosting_hash,
            material: material.clone(),
            own_material: own_material.cloned(),
            pose,
            table_up,
            lighting_preset,
            env_map: env_map.cloned(),
            env_name,
            env_rotation,
            head_shadow_deg,
        });
        if let Some(id) = id {
            self.ensure_thread(id, table_up);
        }
    }

    #[cfg(test)]
    fn request(
        &mut self,
        planes: &Arc<Vec<GpuFacetPlane>>,
        tools: &Arc<Vec<ToolPrimitive>>,
        material: &GemMaterial,
        pose: [f32; 4],
        preset: LightingPreset,
        hdr: Option<&Arc<EnvironmentMap>>,
    ) {
        self.request_finished(
            SharedGeometry {
                planes,
                tools,
                finishes: &[],
                own_material: None,
            },
            material,
            pose,
            preset,
            hdr,
        );
    }

    #[cfg(test)]
    fn request_finished(
        &mut self,
        geometry: SharedGeometry<'_>,
        material: &GemMaterial,
        pose: [f32; 4],
        preset: LightingPreset,
        hdr: Option<&Arc<EnvironmentMap>>,
    ) {
        self.request_with_head_shadow(
            geometry,
            material,
            pose,
            preset,
            hdr.map(|map| ViewMap {
                map,
                rotation: EnvRotation::IDENTITY,
                source: None,
            }),
            pleochroma::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG,
        );
    }
    /// The newest published values and their version (`0` while still the defaults).
    ///
    /// Possibly for inputs older than the last queued request: the loop keeps showing
    /// these until the debounced evaluation replaces them.
    pub(super) fn latest(&self) -> (u64, ViewFigures) {
        let state = self.shared.lock();
        let published = state.published.clone();
        (state.version, published.unwrap_or(NOT_YET_EVALUATED))
    }

    /// The identity of the request waiting to be evaluated (a test seam).
    #[cfg(test)]
    pub(super) fn queued_request(&self) -> Option<u64> {
        let state = self.shared.lock();
        state.pending.as_ref().map(|pending| pending.request.id)
    }
}

impl Drop for MetricsWorker {
    fn drop(&mut self) {
        {
            let mut state = self.shared.lock();
            self.shared.closed.store(true, Ordering::Release);
            state.pending = None;
        }
        self.shared.wake.notify_all();
    }
}

/// Pushes the newest published metrics to the UI without an image, if `pushed_version` has
/// not seen them yet. This is what updates the HUD once the picture has converged and no
/// display cycle is left to carry them, and while no picture is shown at all.
///
/// `ui_idle` is `false` while a display cycle that carries its own copy of the metrics is
/// still to land: the push then waits for its end. A suspended view passes `true`: a cycle
/// that was in flight when the suspension began either shows its figures or is reported as
/// not shown, and the figures are then sent here.
pub(super) fn push_if_fresh<T, M>(
    worker: &MetricsWorker,
    pushed_version: &mut u64,
    ui_idle: bool,
    ui_weak: &Weak<T>,
    update_metrics: &M,
) where
    T: ComponentHandle + 'static,
    M: Fn(&T, ViewFigures) + Send + 'static + Clone,
{
    push_figures_if_due(worker.latest(), pushed_version, ui_idle, |figures| {
        push_metrics_to_ui(ui_weak, update_metrics, figures);
    });
}

/// Hands the figures of `latest`, a version and its figures, to `push` and records the
/// version, only when it is newer than `pushed_version` and `ui_idle`; returns whether it
/// did. The decision half of [`push_if_fresh`], separate so it can be tested without a UI.
pub(super) fn push_figures_if_due(
    (version, figures): (u64, ViewFigures),
    pushed_version: &mut u64,
    ui_idle: bool,
    push: impl FnOnce(ViewFigures),
) -> bool {
    let due = ui_idle && version > *pushed_version;
    if due {
        *pushed_version = version;
        push(figures);
    }
    due
}

#[cfg(test)]
mod shutdown_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;
