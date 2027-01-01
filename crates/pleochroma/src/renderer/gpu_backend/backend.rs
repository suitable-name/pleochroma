//! [`GpuBackend`], the `feature = "gpu"` implementation of the decline-and-fall-back
//! wrapper the parent module's doc comment describes. [`super::stub::GpuBackend`] is the
//! signature-compatible stand-in compiled instead when the feature is off.

use std::sync::{
    Mutex, MutexGuard, PoisonError, TryLockError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use glam::Vec3;

use super::{
    GpuAccumulate, GpuPipelineKind, GpuSceneRef,
    recovery::{Clock, RecoveryPolicy},
    turnstile::Turnstile,
};
use crate::{
    geometry::tool::ToolPrimitive,
    renderer::{
        frame_scene::SampleRange,
        gpu::{GpuFrameError, GpuFrameRenderer},
    },
};

mod batch;
mod batch_output;
mod cached;
mod live;
mod loss;
mod picture;
mod resident;
mod scratch;
#[cfg(any(test, feature = "field-solve-injection"))]
mod seam;
mod turns;
mod warmup;
pub(super) use picture::GeomStone;
pub use resident::GpuResidentRun;
#[cfg(test)]
pub(super) use turns::TurnEnd;

/// Decline reason: no adapter was acquired.
pub(super) const DECLINE_NO_ADAPTER: &str = "No GPU adapter is in use";
/// Decline reason: a batch is not run on a backend with work limits.
pub(super) const DECLINE_BATCH_WITH_LIMITS: &str =
    "A batch is not run on a GPU backend with work limits";
/// Decline reason: the batch ended before this picture was traced.
pub(super) const DECLINE_BATCH_ENDED: &str = "The batch ended before this picture was traced";
/// Decline reason: the live tiles describe another frame size than the scene.
pub(super) const DECLINE_FRAME_SIZE: &str = "The live tiles describe another frame size";
/// Decline reason: the path cache is off for a stone with concave tools.
pub(super) const DECLINE_CACHE_CONCAVE: &str = "The path cache is off for concave stones";
/// Decline reason: the cached live pass has no Stone Shadow phase.
pub(super) const DECLINE_CACHE_NO_SHADOW: &str = "The cached live pass has no Stone Shadow phase";
/// Decline reason: the cached live pass has no Tray Reflection phase.
pub(super) const DECLINE_CACHE_NO_TRAY: &str = "The cached live pass has no Tray Reflection phase";
/// Decline reason: the path cache describes another frame or tile size.
pub(super) const DECLINE_CACHE_FRAME: &str = "The path cache describes another frame or tile size";
/// Decline reason: a slab of the path cache could not be prepared.
pub(super) const DECLINE_SLAB_PREPARE: &str = "A slab of the path cache could not be prepared";
/// Decline reason: the live pixel list does not fit the device.
pub(super) const DECLINE_PIXEL_LIST: &str = "The live pixel list does not fit the device";

pub(super) use crate::renderer::gpu::frame::{DECLINE_DEVICE_LOST, DECLINE_REJECTED, error_reason};

/// The caller's contract of every accumulate entry: a frame-sized buffer holds one entry per
/// pixel of a `width` by `height` frame.
///
/// Checked before the renderer lock, so a wrong buffer never reaches it. A wrong length is the
/// caller's bug, returned as the typed `SceneError::Buffer`: the entry answers
/// [`GpuAccumulate::Refused`] with that reason, `accum` untouched, never a panic. The CPU
/// entries refuse the same buffer with the same error.
///
/// # Errors
///
/// `SceneError::Buffer` if `len` is not `width * height`.
pub(super) fn check_one_entry_per_pixel(
    len: usize,
    width: u32,
    height: u32,
) -> Result<(), crate::renderer::scene_admission::SceneError> {
    // A frame area beyond `usize` (a 32-bit target) can match no buffer length: it fails the
    // contract below like any other wrong length.
    let area = usize::try_from(u64::from(width) * u64::from(height)).ok();
    if area == Some(len) {
        Ok(())
    } else {
        Err(crate::renderer::scene_admission::SceneError::Buffer)
    }
}

/// The GPU render backend: one renderer behind a mutex, with loss tracking and recovery.
pub struct GpuBackend {
    pub(super) limits: Mutex<Option<super::GpuWorkLimits>>,
    /// `pub(super)` so `super::tests` can poison the mutex from a test thread.
    ///
    /// `Some` exactly when an adapter was acquired at construction. After a loss,
    /// [`Self::try_recover`] replaces the renderer inside the mutex; the mutex and this
    /// `Option` never change.
    pub(super) renderer: Option<Mutex<GpuFrameRenderer>>,
    /// FIFO admission for each turn of [`Self::try_accumulate_cancellable`]; see the parent
    /// module's "Concurrency" section. Always present, even with no `renderer`, so the
    /// struct needs no `Option` around it. `pub(super)` so the stream feeder takes the same turns.
    pub(super) turnstile: Turnstile,
    /// Set when a dispatch reports [`GpuFrameError::DeviceLost`] or finds the renderer mutex
    /// poisoned; cleared only by a successful [`Self::try_recover`]. While set, calls decline
    /// without touching the renderer, since every dispatch on the same device would fail the
    /// same way. `AtomicBool` so it can be read without the `renderer` mutex.
    ///
    /// `pub(super)` so `super::tests` can check that a poisoned mutex sets it.
    pub(super) lost: AtomicBool,
    /// How many times the device was acquired anew ([`Self::renderer_epoch`]).
    pub(super) renderer_epoch: AtomicU64,
    /// Why [`Self::lost`] was last set: the `why` text of a [`GpuFrameError::DeviceLost`], or
    /// a fixed message for a poisoned mutex. `None` until the first loss; kept after a
    /// recovery. Read by [`Self::last_lost_reason`]. A `Mutex` because the payload is a
    /// `String`; it is only touched on the loss path.
    last_lost_reason: Mutex<Option<String>>,
    /// The current renderer's adapter label, kept outside the `renderer` mutex so
    /// [`Self::adapter_label`] never waits for a render (a first-time shader compile holds that
    /// mutex for minutes, and status pages ask for the label every second). Set at acquisition
    /// and by [`Self::reacquire`].
    label: Mutex<Option<String>>,
    /// Whether the current renderer can preserve the stone shadow and trace the tray reflection,
    /// as last read from it. Kept outside the `renderer` mutex like `label`, so a capability
    /// question never waits for a render and still has an answer while the device is lost.
    tray_support: AtomicBool,
    /// Whether the current renderer's device keeps compiled pipelines between runs, as last read
    /// from it (see `tray_support`).
    pipelines_persist: AtomicBool,
    /// The largest slab, in bytes, the current renderer's device can bind, as last read from it
    /// (see `tray_support`); `0` before any renderer was read.
    slab_limit: AtomicU64,
    /// Whether the current renderer's adapter takes its video memory from system RAM, as last read
    /// from it (see `tray_support`).
    shared_memory: AtomicBool,
    /// The ring depth a stream uses on the current renderer's adapter when nothing overrides it, as
    /// last read from it (see `tray_support`); `0` before any renderer was read.
    stream_ring: std::sync::atomic::AtomicU8,
    /// Cool-down and attempt budget for [`Self::try_recover`]; see [`RecoveryPolicy`].
    pub(super) recovery: Mutex<RecoveryPolicy>,
    /// The time of losses and attempts. `pub(super)` so tests can move it past a cool-down.
    pub(super) clock: Clock,
    /// Test seam: how often a request asked for the renderer lock ([`Self::lock_renderer`]).
    #[cfg(test)]
    pub(super) lock_attempts: std::sync::atomic::AtomicUsize,
    /// `true` while one thread is inside [`Self::reacquire`], so concurrent callers decline
    /// instead of queueing up behind a slow device acquisition.
    recovering: AtomicBool,
    /// Zeroed scratch buffers reused across requests. A request traces into one and adds it
    /// to the caller's `accum` only when it completes; see [`Self::try_accumulate_cancellable`].
    /// A pool, because concurrent requests interleave their turns and each needs its own
    /// partial sums.
    scratch_pool: Mutex<Vec<Vec<Vec3>>>,
    /// Resident runs that ended while another render held the renderer. The next lock of the
    /// renderer frees their buffers ([`Self::lock_renderer`]), so the end of a run never waits.
    ended_runs: Mutex<Vec<u64>>,
    /// Path caches whose slabs were released while another render held the renderer, freed by the
    /// next lock like `ended_runs` ([`Self::release_path_cache`]).
    ended_caches: Mutex<Vec<u64>>,
    /// The kernel every renderer of this backend runs ([`Self::set_pipeline_kind`]): kept here,
    /// never read back from a renderer, so it reaches a replacement after a loss and a setter
    /// never touches a renderer whose state a panic left unknown.
    pipeline: Mutex<GpuPipelineKind>,
    /// Set by [`Self::set_pipeline_kind`], cleared once the stored kind was given to the renderer.
    pipeline_dirty: AtomicBool,
    pub(super) pipeline_revision: AtomicU64,
    /// Test seam: the 1-based turn number, counted per request, whose outcome is replaced
    /// by an injected [`GpuFrameError::DeviceLost`] (`0` = never). Clears itself when it fires.
    #[cfg(test)]
    pub(super) fail_on_turn: std::sync::atomic::AtomicUsize,
    /// Test seam: `(turns, end)` lets that many turns of any request pass, then ends the next
    /// one this way after its work was done. Clears itself when it fires.
    #[cfg(test)]
    pub(super) end_after_turn: Mutex<Option<(usize, turns::TurnEnd)>>,
    /// Test seam: the next [`Self::reacquire`] fails before it asks for a device, and clears
    /// this flag.
    #[cfg(test)]
    pub(super) fail_next_acquire: AtomicBool,
    /// Test seam: the next [`Self::reacquire`] panics (as a shader back end does on IR it cannot
    /// lower), and clears this flag.
    #[cfg(test)]
    pub(super) panic_next_acquire: AtomicBool,
    /// Test seam: every request of this backend carries timing counters whatever the environment
    /// says, so a test sees each request's own summary without `PLEOCHROMA_GPU_TIMING`.
    #[cfg(test)]
    pub(super) force_timing: AtomicBool,
}

impl GpuBackend {
    /// Whether the kernels are part of this build. Without them no backend ever has a renderer.
    pub const BUILT_IN: bool = true;

    /// Whether an adapter was acquired. A lost device still counts: it may come back.
    #[must_use]
    pub const fn has_renderer(&self) -> bool {
        self.renderer.is_some()
    }

    /// Whether the current renderer can preserve the stone shadow on an ordinary production pass.
    ///
    /// Never waits for a render: while the renderer is busy, and while the device is lost, the
    /// answer is the one last read from it. `false` without a renderer ([`Self::disabled`]).
    #[must_use]
    pub fn supports_tray_shadow(&self) -> bool {
        let Some(mutex) = &self.renderer else {
            return false;
        };
        if !self.is_lost()
            && let Some(renderer) = self.peek_renderer(mutex)
        {
            self.tray_support
                .store(renderer.supports_tray_shadow(), Ordering::Relaxed);
        }
        self.tray_support.load(Ordering::Relaxed)
    }

    /// Whether the current renderer can trace the Tray Reflection on an ordinary production pass.
    ///
    /// Delegates to [`Self::supports_tray_shadow`]: the two features ride the same tray variant of
    /// the megakernel and the same binding 190, and the renderer's admission ignores which tray
    /// bit is set, so the conditions are identical.
    #[must_use]
    pub fn supports_tray_mirror(&self) -> bool {
        self.supports_tray_shadow()
    }

    /// Never acquires an adapter -- every call declines, regardless of what hardware is
    /// present.
    ///
    /// The runtime opt-out (`pleochroma-worker`'s `--only-cpu` flag), and what tests construct
    /// instead of [`Self::acquire`], so a `gpu` build stays as deterministic as a plain one.
    #[must_use]
    pub const fn disabled() -> Self {
        Self::with_renderer(None)
    }

    /// The one place a backend's fields are initialised.
    pub(super) const fn with_renderer(renderer: Option<Mutex<GpuFrameRenderer>>) -> Self {
        Self {
            limits: Mutex::new(None),
            renderer,
            turnstile: Turnstile::new(),
            lost: AtomicBool::new(false),
            renderer_epoch: AtomicU64::new(0),
            last_lost_reason: Mutex::new(None),
            label: Mutex::new(None),
            tray_support: AtomicBool::new(false),
            pipelines_persist: AtomicBool::new(false),
            slab_limit: AtomicU64::new(0),
            shared_memory: AtomicBool::new(false),
            stream_ring: std::sync::atomic::AtomicU8::new(0),
            recovery: Mutex::new(RecoveryPolicy::new()),
            clock: Clock::new(),
            #[cfg(test)]
            lock_attempts: std::sync::atomic::AtomicUsize::new(0),
            recovering: AtomicBool::new(false),
            scratch_pool: Mutex::new(Vec::new()),
            ended_runs: Mutex::new(Vec::new()),
            ended_caches: Mutex::new(Vec::new()),
            pipeline: Mutex::new(GpuPipelineKind::Megakernel),
            pipeline_dirty: AtomicBool::new(false),
            pipeline_revision: AtomicU64::new(0),
            #[cfg(test)]
            fail_on_turn: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            end_after_turn: Mutex::new(None),
            #[cfg(test)]
            fail_next_acquire: AtomicBool::new(false),
            #[cfg(test)]
            panic_next_acquire: AtomicBool::new(false),
            #[cfg(test)]
            force_timing: AtomicBool::new(false),
        }
    }

    /// A backend over a freshly acquired `renderer`, its label and capabilities remembered.
    pub(in crate::renderer) fn from_renderer(renderer: GpuFrameRenderer) -> Self {
        let kind = renderer.pipeline_kind();
        let backend = Self::with_renderer(Some(Mutex::new(renderer)));
        *backend
            .pipeline
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = kind;
        if let Some(mutex) = &backend.renderer
            && let Ok(guard) = mutex.lock()
        {
            backend.remember_renderer(&guard);
        }
        backend
    }

    /// Whether the GPU device was lost and not yet recovered. Set by a
    /// [`GpuFrameError::DeviceLost`] or a poisoned renderer mutex; cleared when
    /// [`Self::try_recover`] acquires a fresh device. Unsupported scenes and
    /// [`Self::disabled`] backends do not set it. A caller that re-acquires after a `false`
    /// from [`Self::try_accumulate`] checks this first.
    #[must_use]
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// The reason for the most recent loss: the `why` text of a [`GpuFrameError::DeviceLost`],
    /// or a fixed message for a poisoned mutex. `None` before any loss and for a
    /// [`Self::disabled`] backend. Still returned after a recovery.
    #[must_use]
    pub fn last_lost_reason(&self) -> Option<String> {
        self.last_lost_reason
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// This backend's adapter label, if an adapter was acquired.
    ///
    /// `None` when the backend is [`Self::disabled`], acquisition failed, or the device is
    /// lost (see [`Self::lost`]). Read-only: it never attempts recovery, so a caller about to
    /// advertise a GPU calls [`Self::try_recover`] first.
    ///
    /// Never waits for a render: the label is kept outside the renderer mutex. A backend built
    /// without it (tests) fills it on the first call that finds the renderer free.
    #[must_use]
    pub fn adapter_label(&self) -> Option<String> {
        if self.lost.load(Ordering::Relaxed) {
            return None;
        }
        let renderer = self.renderer.as_ref()?;
        let mut label = self.label.lock().unwrap_or_else(PoisonError::into_inner);
        if label.is_none()
            && let Ok(guard) = renderer.try_lock()
        {
            *label = Some(guard.adapter_label().to_owned());
        }
        label.clone()
    }

    /// Remembers the current renderer's adapter label and capabilities for
    /// [`Self::adapter_label`], [`Self::supports_tray_shadow`] and [`Self::persists_pipelines`].
    pub(super) fn remember_renderer(&self, renderer: &GpuFrameRenderer) {
        *self.label.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(renderer.adapter_label().to_owned());
        self.tray_support
            .store(renderer.supports_tray_shadow(), Ordering::Relaxed);
        self.pipelines_persist
            .store(renderer.persists_pipelines(), Ordering::Relaxed);
        self.slab_limit
            .store(renderer.storage_binding_limit(), Ordering::Relaxed);
        self.shared_memory
            .store(renderer.shares_system_memory(), Ordering::Relaxed);
        self.stream_ring
            .store(renderer.stream_default_ring(), Ordering::Relaxed);
    }

    /// The ring depth a stream uses when nothing overrides it: the current adapter's choice, three
    /// before any renderer was read.
    pub(super) fn stream_ring_default(&self) -> u8 {
        match self.stream_ring.load(Ordering::Relaxed) {
            0 => 3,
            ring => ring,
        }
    }

    /// The ring depth a stream on this backend uses.
    ///
    /// `PLEOCHROMA_STREAM_RING` (2 to 4) if set, else the adapter's default: 3 on a discrete
    /// adapter, 2 on an integrated one, 3 before any renderer was read.
    #[must_use]
    pub fn stream_ring(&self) -> u8 {
        super::stream::env_ring().unwrap_or_else(|| self.stream_ring_default())
    }

    /// Selects the kernel for pictures prepared after this change. A picture that has begun
    /// rendering retains its selected generation across turns. The choice carries over to a
    /// renderer re-acquired after a device loss.
    ///
    /// Never waits for a render: the kind is stored in the backend, applied at once when the
    /// renderer is free and otherwise at the next lock of it ([`Self::lock_renderer`]). A
    /// poisoned renderer is never touched: the backend is marked lost like everywhere else
    /// ([`Self::peek_renderer`]) and the replacement is built with the stored kind.
    pub fn set_pipeline_kind(&self, kind: GpuPipelineKind) {
        *self.pipeline.lock().unwrap_or_else(PoisonError::into_inner) = kind;
        self.pipeline_dirty.store(true, Ordering::Release);
        self.pipeline_revision.fetch_add(1, Ordering::Release);
        let Some(mutex) = &self.renderer else {
            return;
        };
        if !self.is_lost()
            && let Some(mut renderer) = self.peek_renderer(mutex)
        {
            self.apply_pipeline_kind(&mut renderer);
        }
    }

    /// The kernel kind this backend gives every renderer ([`Self::set_pipeline_kind`]).
    pub(super) fn stored_pipeline_kind(&self) -> GpuPipelineKind {
        *self.pipeline.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives `renderer` the stored kernel kind if a setter has not been applied to it yet, and
    /// refreshes the tray capability the kind decides.
    fn apply_pipeline_kind(&self, renderer: &mut GpuFrameRenderer) {
        if self.pipeline_dirty.swap(false, Ordering::AcqRel) {
            renderer.set_pipeline_kind(self.stored_pipeline_kind());
            self.tray_support
                .store(renderer.supports_tray_shadow(), Ordering::Relaxed);
        }
    }

    /// Traces `spp` samples per pixel starting at `sample_offset` and ADDS each pixel's
    /// summed XYZ into `accum`.
    ///
    /// A wrapper over [`Self::try_accumulate_cancellable`] with a flag that is never set, for
    /// callers without cancellation. Returns `false` and leaves `accum` untouched on a
    /// decline. The parent module's doc comment lists the decline reasons.
    ///
    /// The entries without a solve report ([`Self::try_accumulate_cancellable`],
    /// [`Self::try_accumulate_geom`], [`Self::try_accumulate_geom_cancellable`] and this one)
    /// are for tests and examples: a picture that lost light to failed crystal boundary solves
    /// is logged as a warning with the number of failed solves and pixels, and the caller learns
    /// nothing else. Hosts use the `try_accumulate_geom_surface*` entries, which hand out the
    /// report.
    pub fn try_accumulate(
        &self,
        scene: &GpuSceneRef<'_>,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> bool {
        let never_cancel = AtomicBool::new(false);
        matches!(
            self.try_accumulate_cancellable(scene, sample_offset, spp, accum, &never_cancel),
            GpuAccumulate::Done
        )
    }

    /// Like [`Self::try_accumulate`], but checks `cancel` before every chunk (see
    /// `GpuFrameRenderer::accumulate_turn` for exactly when) and can stop early,
    /// reporting which of three things happened via [`GpuAccumulate`] rather than a
    /// `bool`: [`GpuAccumulate::Done`], [`GpuAccumulate::Declined`] (`accum` untouched,
    /// fall back to the CPU for the full `spp`), or [`GpuAccumulate::Cancelled`] (`accum`
    /// untouched, nothing left to render).
    ///
    /// `accum` is written ONLY on `Done`. Every turn traces into a zeroed scratch buffer
    /// of the same length that this backend owns and reuses; the scratch is added into
    /// `accum` once the last turn reports done, and discarded otherwise. A device loss,
    /// an uncaptured wgpu error or a cancellation on a LATER turn therefore cannot leave
    /// the samples of earlier turns behind for the caller's CPU fallback to double count.
    /// Each pixel belongs to exactly one chunk, so the final add is one `+=` per pixel --
    /// the same sum a direct accumulation would have produced.
    ///
    /// Drives the renderer in turns of [`super::turnstile::CHUNKS_PER_TURN`] chunks, so other
    /// callers sharing this backend can interleave. The parent module's "Concurrency" section gives the
    /// correctness argument (draining before yielding, per-turn scene re-upload, deterministic
    /// sample offsets).
    ///
    /// A device reported as lost ([`GpuFrameError::DeviceLost`]) is logged at `warn` (an
    /// ordinary decline is `debug`) and this backend's [`Self::lost`] flag is set so every
    /// later call short-circuits to `Declined` without touching the renderer -- until
    /// [`Self::try_recover`] (called here, at the top of each request, once the cool-down
    /// has passed) brings a fresh device back.
    ///
    /// An `accum` that is not `scene.width * scene.height` long is declined with the typed
    /// `SceneError::Buffer` reason, untouched.
    pub fn try_accumulate_cancellable(
        &self,
        scene: &GpuSceneRef<'_>,
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        self.try_accumulate_geom_cancellable(scene, &[], sample_offset, spp, accum, cancel)
    }

    /// [`Self::try_accumulate`] for a concave stone: the planes of `scene` minus `tools`.
    ///
    /// `tools` empty is exactly [`Self::try_accumulate`]. Tool `k` has facet id
    /// `scene.planes.len() + k` (`scene.facet_finishes` is indexed by facet id). Declines a
    /// stone with more than `GPU_MAX_TOOL_PRIMITIVES` tools; callers route first with
    /// [`super::scene_routes_to_gpu_with_tools`].
    pub fn try_accumulate_geom(
        &self,
        scene: &GpuSceneRef<'_>,
        tools: &[ToolPrimitive],
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> bool {
        let never_cancel = AtomicBool::new(false);
        matches!(
            self.try_accumulate_geom_cancellable(
                scene,
                tools,
                sample_offset,
                spp,
                accum,
                &never_cancel
            ),
            GpuAccumulate::Done
        )
    }

    /// [`Self::try_accumulate_cancellable`] for a concave stone -- see
    /// [`Self::try_accumulate_geom`]. The tool records are packed after the planes in the
    /// `planes` storage binding for the whole request, across every turn.
    ///
    /// An `accum` that is not `scene.width * scene.height` long is declined with the typed
    /// `SceneError::Buffer` reason, untouched.
    pub fn try_accumulate_geom_cancellable(
        &self,
        scene: &GpuSceneRef<'_>,
        tools: &[ToolPrimitive],
        sample_offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        self.accumulate_plain(
            GeomStone {
                scene,
                tools,
                surface: None,
            },
            SampleRange::new(sample_offset, spp),
            accum,
            cancel,
        )
    }

    /// Locks the renderer for one batch step. A poisoned mutex is never recovered (see
    /// `run_turns`): it marks the backend lost and yields `None`.
    ///
    /// Every lock first frees the buffers of the resident runs that ended while the renderer was
    /// busy ([`Self::defer_resident_release`]), and gives it the kernel kind a setter stored
    /// while it was busy ([`Self::set_pipeline_kind`]).
    pub(super) fn lock_renderer<'m>(
        &self,
        mutex: &'m Mutex<GpuFrameRenderer>,
    ) -> Option<MutexGuard<'m, GpuFrameRenderer>> {
        #[cfg(test)]
        self.lock_attempts.fetch_add(1, Ordering::Relaxed);
        let Ok(mut guard) = mutex.lock() else {
            self.mark_poisoned();
            return None;
        };
        self.release_ended_runs(&mut guard);
        self.apply_pipeline_kind(&mut guard);
        Some(guard)
    }

    /// Frees the resident buffers of every run that ended while the renderer was busy.
    fn release_ended_runs(&self, renderer: &mut GpuFrameRenderer) {
        let ended = std::mem::take(
            &mut *self
                .ended_runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for owner in ended {
            renderer.release_resident(owner);
        }
        let caches = std::mem::take(
            &mut *self
                .ended_caches
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for cache_id in caches {
            renderer.release_cached_slabs(cache_id);
        }
    }

    /// Hands the slabs of the path cache `cache_id` to whoever holds the renderer, like
    /// [`Self::defer_resident_release`]: never waits. A poisoned renderer is left alone, its
    /// replacement starts with no slabs.
    pub(super) fn defer_cache_release(&self, mutex: &Mutex<GpuFrameRenderer>, cache_id: u64) {
        self.ended_caches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(cache_id);
        if let Ok(mut renderer) = mutex.try_lock() {
            self.release_ended_runs(&mut renderer);
        }
    }

    /// How many resident runs and path caches wait for the next lock of the renderer to be
    /// freed.
    #[cfg(test)]
    pub(super) fn pending_releases(&self) -> usize {
        let runs = self
            .ended_runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let caches = self
            .ended_caches
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        runs.len() + caches.len()
    }

    /// Hands the buffers of the ended resident run `owner` to whoever holds the renderer.
    ///
    /// Called when the run could not lock the renderer itself. The holder may have let go since,
    /// so the lock is tried once more after the run is noted: either it is free and the buffers
    /// are freed here, or a render holds it and its next lock frees them. A render that does not
    /// lock again leaves them to the next request on this backend.
    fn defer_resident_release(&self, mutex: &Mutex<GpuFrameRenderer>, owner: u64) {
        self.ended_runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(owner);
        if let Ok(mut renderer) = mutex.try_lock() {
            self.release_ended_runs(&mut renderer);
        }
    }

    /// Locks the renderer for a question that must not wait for a render (a first-time shader
    /// compile holds the mutex for minutes): `None` while a render holds it. A poisoned mutex
    /// marks the backend lost like [`Self::lock_renderer`] does, once.
    fn peek_renderer<'m>(
        &self,
        mutex: &'m Mutex<GpuFrameRenderer>,
    ) -> Option<MutexGuard<'m, GpuFrameRenderer>> {
        match mutex.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Poisoned(_)) => {
                if !self.lost.load(Ordering::Acquire) {
                    self.mark_poisoned();
                }
                None
            }
        }
    }

    /// Records that the renderer mutex was found poisoned: a turn panicked, so the renderer's
    /// state is unknown and the backend is lost until [`Self::try_recover`] replaces it.
    fn mark_poisoned(&self) {
        tracing::warn!(
            "GPU renderer mutex poisoned (a previous turn panicked), disabling the GPU backend \
             until a fresh device is acquired"
        );
        self.mark_lost("GPU renderer mutex poisoned (a previous turn panicked)".into());
    }

    /// Logs a batch step's failure like `run_turns` does: a lost device marks the backend
    /// lost, anything else is an ordinary decline. Returns the fixed reason of the failure.
    pub(super) fn note_error(&self, error: GpuFrameError) -> &'static str {
        let reason = error_reason(&error);
        match error {
            GpuFrameError::DeviceLost(why) => {
                tracing::warn!(
                    "GPU device lost ({why}), disabling the GPU backend until a fresh \
                     device is acquired -- meanwhile every call falls back to the CPU \
                     tracer"
                );
                self.mark_lost(why);
            }
            GpuFrameError::Declined(why) => {
                tracing::warn!(
                    "GPU rejected this batch ({why}), using the CPU tracer for it; the GPU \
                     stays in use"
                );
            }
            other => {
                tracing::debug!("GPU declined this batch, using CPU tracer: {other}");
            }
        }
        reason
    }

    /// The test seam behind [`Self::fail_on_turn`]: an injected loss exactly when `turn`
    /// is the armed turn number, disarming it.
    #[cfg(test)]
    fn injected_failure(&self, turn: usize) -> Option<GpuFrameError> {
        self.fail_on_turn
            .compare_exchange(turn, 0, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
            .then(|| GpuFrameError::DeviceLost("injected failure (test seam)".to_string()))
    }
}
