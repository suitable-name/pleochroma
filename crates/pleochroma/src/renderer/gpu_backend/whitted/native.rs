use super::{GpuAccumulate, GpuWorkLimits, WhittedGpuPrepared};
use crate::{
    geometry::tool::ToolPrimitive,
    renderer::{
        frame_scene::{FrameScene, SampleRange},
        gpu::{
            frame::DECLINE_DEVICE_LOST,
            whitted::{
                CHUNK_PIXELS, WhittedGpuError, WhittedGpuRange, WhittedGpuRenderer,
                WhittedGpuTurnLimits,
            },
        },
        gpu_backend::{
            recovery::{Clock, RecoveryClaim, RecoveryPolicy},
            turnstile::Turnstile,
        },
        whitted::WhittedPrep,
    },
};
use glam::Vec3;
use std::sync::{LockResult, Mutex, MutexGuard, atomic::AtomicBool};

#[cfg(test)]
mod seams;

/// Decline reason: the frame has no pixels or more than a `u32` indexes.
const DECLINE_WHITTED_FRAME_SIZE: &str = "The Ray-Traced frame has no pixels or too many";
/// Decline reason: the frame is over the configured pixel budget.
const DECLINE_WHITTED_FRAME_BUDGET: &str = "The Ray-Traced frame exceeds the GPU memory budget";
/// Decline reason: the request asks for no samples.
const DECLINE_WHITTED_NO_SAMPLES: &str = "The Ray-Traced request asks for no samples";
/// Decline reason: the requested samples end beyond the frame's taps.
const DECLINE_WHITTED_TAPS: &str = "The Ray-Traced request reaches beyond the frame's taps";
/// Decline reason: the request is over the configured samples per call.
const DECLINE_WHITTED_SAMPLE_BUDGET: &str =
    "The Ray-Traced request exceeds the GPU dispatch budget";
/// Decline reason: there is no healthy renderer (none was acquired or its lock is poisoned).
const DECLINE_WHITTED_NO_RENDERER: &str = "No healthy Ray-Traced GPU renderer is available";
/// Decline reason: the Ray-Traced pass refused or failed the request; the device stays in use.
const DECLINE_WHITTED_REFUSED: &str = "The Ray-Traced GPU pass refused this request";
/// Decline reason: the renderer answered a chunk of an unexpected size.
const DECLINE_WHITTED_CHUNK: &str = "The Ray-Traced GPU returned an unexpected chunk size";

/// How many pixels a turn advances the frame by, given that the renderer returned `returned`
/// pixels and `remaining` are still to trace: `None` unless `0 < returned <= remaining`.
/// An empty answer would loop forever and a longer one would write past the frame.
fn chunk_advance(returned: usize, remaining: u32) -> Option<u32> {
    u32::try_from(returned)
        .ok()
        .filter(|&count| count > 0 && count <= remaining)
}

/// The sums buffer of a frame of `pixels` entries, zeroed.
///
/// It is `kept` when that was allocated for exactly this many, else a new allocation, so the
/// backend never keeps a buffer sized for another frame than the one it served last.
fn frame_sums(mut kept: Vec<Vec3>, pixels: usize) -> Vec<Vec3> {
    if kept.capacity() != pixels {
        kept = Vec::with_capacity(pixels);
    }
    kept.clear();
    kept.resize(pixels, Vec3::ZERO);
    kept
}

pub struct WhittedGpuBackend {
    renderer: Mutex<Option<WhittedGpuRenderer>>,
    /// The current renderer's adapter label, `None` while there is no renderer. Kept outside the
    /// `renderer` mutex, so [`Self::adapter_label`] and [`Self::is_lost`] never wait for a render.
    label: Mutex<Option<String>>,
    recovery: Mutex<RecoveryPolicy>,
    /// The time of losses and attempts.
    clock: Clock,
    /// `true` while one thread acquires a replacement, so no second acquisition starts beside
    /// one that outlasts the cool-down.
    recovering: AtomicBool,
    turnstile: Turnstile,
    recoverable: bool,
    limits: Mutex<Option<GpuWorkLimits>>,
    /// The frame sums of the latest request, kept so the next one allocates nothing; empty while
    /// a request has it out.
    sums: Mutex<Vec<Vec3>>,
    /// What tests inject and count on this backend.
    #[cfg(test)]
    seams: seams::Seams,
}

impl WhittedGpuBackend {
    /// A backend over `renderer`, whose adapter label is `label`.
    const fn with_renderer(renderer: Option<WhittedGpuRenderer>, label: Option<String>) -> Self {
        let recoverable = renderer.is_some();
        Self {
            renderer: Mutex::new(renderer),
            label: Mutex::new(label),
            recovery: Mutex::new(RecoveryPolicy::new()),
            clock: Clock::new(),
            recovering: AtomicBool::new(false),
            turnstile: Turnstile::new(),
            recoverable,
            limits: Mutex::new(None),
            sums: Mutex::new(Vec::new()),
            #[cfg(test)]
            seams: seams::Seams::new(),
        }
    }
    #[must_use]
    pub const fn disabled() -> Self {
        Self::with_renderer(None, None)
    }
    #[must_use]
    pub fn acquire() -> Self {
        Self::acquire_with_diagnostics().0
    }
    #[must_use]
    pub fn acquire_with_diagnostics() -> (Self, Option<String>) {
        match WhittedGpuRenderer::new() {
            Ok(renderer) => {
                let label = renderer.adapter_label().to_owned();
                (Self::with_renderer(Some(renderer), Some(label)), None)
            }
            Err(error) => (Self::disabled(), Some(error.to_string())),
        }
    }
    /// The adapter's label; `None` without a renderer, while the device is lost and after a
    /// panic poisoned the renderer. Never waits for a render.
    pub fn adapter_label(&self) -> Option<String> {
        if self.renderer.is_poisoned() {
            return None;
        }
        self.label
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    /// Whether the device was lost (or poisoned) and not yet recovered. Never waits for a render.
    pub fn is_lost(&self) -> bool {
        self.recoverable && self.adapter_label().is_none()
    }
    /// Whether a panic unwound out of a GPU call while the renderer was locked. Such a backend
    /// is lost: it declines every request until [`Self::try_recover`] replaces its renderer
    /// after the cool-down, like [`super::GpuBackend`].
    #[must_use]
    pub fn is_poisoned(&self) -> bool {
        self.renderer.is_poisoned()
    }
    pub fn set_work_limits(&self, limits: GpuWorkLimits) {
        *self
            .limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(limits);
    }
    /// `true` when the backend is usable on return: it was never lost, or a fresh device was
    /// just acquired. `false` when it is still lost (cool-down, a failed attempt), like
    /// [`super::GpuBackend::try_recover`]. A poisoned renderer counts as a loss, noticed here: its
    /// state is never reused, the cool-down starts when it is first noticed, and the attempt
    /// after it replaces the renderer. One attempt runs at a time.
    pub fn try_recover(&self) -> bool {
        if !self.is_lost() {
            return true;
        }
        let _claim = {
            let mut policy = self
                .recovery
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = self.clock.now();
            if self.renderer.is_poisoned() && !policy.has_pending_loss() {
                policy.record_loss(now);
            }
            if !policy.may_attempt(now) {
                return !self.is_lost();
            }
            let Some(claim) = RecoveryClaim::take(&self.recovering) else {
                return !self.is_lost();
            };
            policy.record_attempt(now);
            claim
        };
        // The slow acquisition runs before the turn and the renderer lock, so concurrent
        // requests decline meanwhile instead of waiting for it.
        #[cfg(test)]
        let acquired = self
            .seams
            .before_acquire(self)
            .and_then(|()| WhittedGpuRenderer::new());
        #[cfg(not(test))]
        let acquired = WhittedGpuRenderer::new();
        let renderer = match acquired {
            Ok(renderer) => renderer,
            Err(error) => {
                tracing::info!(%error, "Ray-Traced GPU re-acquisition failed");
                return false;
            }
        };
        let ticket = self.turnstile.take_ticket();
        let _turn = self.turnstile.wait_for_turn(ticket);
        // A poisoned guard is only replaced, never read.
        let (mut current, poisoned) = match self.lock_renderer() {
            Ok(guard) => (guard, false),
            Err(error) => (error.into_inner(), true),
        };
        if current.is_some() && !poisoned {
            return true;
        }
        *self
            .label
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(renderer.adapter_label().to_owned());
        *current = Some(renderer);
        drop(current);
        self.renderer.clear_poison();
        self.recovery
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .record_recovered();
        true
    }

    /// The renderer lock of a request or a recovery: they take it nowhere else.
    fn lock_renderer(&self) -> LockResult<MutexGuard<'_, Option<WhittedGpuRenderer>>> {
        #[cfg(test)]
        self.seams.count_lock_attempt();
        self.renderer.lock()
    }

    /// Notes a failed request (a device loss drops the renderer) and returns its fixed reason.
    fn record_error(
        &self,
        current: &mut Option<WhittedGpuRenderer>,
        error: &WhittedGpuError,
    ) -> &'static str {
        let lost = matches!(error, WhittedGpuError::DeviceLost(_));
        if lost {
            *current = None;
            *self
                .label
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            self.recovery
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .record_loss(self.clock.now());
        }
        tracing::info!(%error, "Ray-Traced GPU request declined");
        if lost {
            DECLINE_DEVICE_LOST
        } else {
            DECLINE_WHITTED_REFUSED
        }
    }

    /// The reason a request is not admitted, `None` when it is.
    fn request_decline(
        &self,
        pixels: u64,
        taps: u32,
        offset: u32,
        spp: u32,
    ) -> Option<&'static str> {
        // A poisoned renderer is not checked here: the entries recover before they lock it (like
        // `GpuBackend`), and a renderer still poisoned declines at the lock.
        if pixels == 0 || u32::try_from(pixels).is_err() {
            return Some(DECLINE_WHITTED_FRAME_SIZE);
        }
        if spp == 0 {
            return Some(DECLINE_WHITTED_NO_SAMPLES);
        }
        if offset.checked_add(spp).is_none_or(|end| end > taps) {
            return Some(DECLINE_WHITTED_TAPS);
        }
        let limits = self.configured_limits()?;
        if pixels > limits.max_frame_pixels {
            Some(DECLINE_WHITTED_FRAME_BUDGET)
        } else if spp > limits.max_samples_per_call {
            Some(DECLINE_WHITTED_SAMPLE_BUDGET)
        } else {
            None
        }
    }

    fn configured_limits(&self) -> Option<GpuWorkLimits> {
        *self
            .limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Upload a frozen scene once, then reuse it for subsequent absolute tap ranges.
    /// Preparation is cancellable around its FIFO turn; no caller accumulator changes.
    ///
    /// # Errors
    ///
    /// Returns [`GpuAccumulate::Cancelled`] when `cancel` fires, and
    /// [`GpuAccumulate::Declined`] when the frame is empty or over the work limits,
    /// no healthy renderer is available, or the upload is declined.
    pub fn prepare_cancellable(
        &self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        prep: &WhittedPrep<'_>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<WhittedGpuPrepared, GpuAccumulate> {
        if cancel() {
            return Err(GpuAccumulate::Cancelled);
        }
        let pixels = u64::from(scene.width) * u64::from(scene.height);
        if pixels == 0 || pixels > u64::from(u32::MAX) {
            return Err(GpuAccumulate::Declined(DECLINE_WHITTED_FRAME_SIZE));
        }
        if self
            .configured_limits()
            .is_some_and(|limits| pixels > limits.max_frame_pixels)
        {
            return Err(GpuAccumulate::Declined(DECLINE_WHITTED_FRAME_BUDGET));
        }
        let _ = self.try_recover();
        let ticket = self.turnstile.take_ticket();
        let _turn = self.turnstile.wait_for_turn(ticket);
        if cancel() {
            return Err(GpuAccumulate::Cancelled);
        }
        let Ok(mut current) = self.lock_renderer() else {
            return Err(GpuAccumulate::Declined(DECLINE_WHITTED_NO_RENDERER));
        };
        let Some(renderer) = current.as_ref() else {
            return Err(GpuAccumulate::Declined(DECLINE_WHITTED_NO_RENDERER));
        };
        let uploaded = match renderer.prepare(scene, tools, prep) {
            Ok(inner) => WhittedGpuPrepared {
                inner,
                size: (scene.width, scene.height),
            },
            Err(error) => {
                let reason = self.record_error(&mut current, &error);
                return Err(GpuAccumulate::Declined(reason));
            }
        };
        if cancel() {
            Err(GpuAccumulate::Cancelled)
        } else {
            Ok(uploaded)
        }
    }

    /// Each bounded pair of chunks takes a FIFO turn. The frozen uploads belong to the
    /// request, so other requests can interleave. `accum` is written only after all chunks
    /// and cancellation checks succeed. Limits are checked on each call.
    ///
    /// An `accum` whose length is not the prepared frame's `width * height` is declined first
    /// with the typed `SceneError::Buffer` reason
    /// ([`super::super::backend::check_one_entry_per_pixel`]), `accum` untouched.
    /// It does not panic in practice: every integer conversion it unwraps is a `u32`
    /// value widened to `usize` or a chunk size clamped to `CHUNK_PIXELS`.
    pub fn try_accumulate_prepared_cancellable(
        &self,
        prepared: &WhittedGpuPrepared,
        offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
    ) -> GpuAccumulate {
        self.try_accumulate_prepared_filtered(prepared, offset, spp, accum, cancel, |_| {})
    }

    /// Filter a completed tap batch before it extends the caller's sum. A decline
    /// or cancellation never invokes the filter.
    ///
    /// An `accum` without one entry per pixel is declined with `SceneError::Buffer`.
    pub fn try_accumulate_prepared_filtered(
        &self,
        prepared: &WhittedGpuPrepared,
        offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
        filter: impl FnOnce(&mut [Vec3]),
    ) -> GpuAccumulate {
        self.accumulate_prepared_impl(prepared, offset, spp, accum, cancel, filter)
            .0
    }

    /// Runs the prepared Ray-Traced GPU frame and returns the number of pixel/tap tuples
    /// that finished readback and were merged. The count is zero on decline or cancellation.
    ///
    /// An output buffer without one entry per pixel is declined with `SceneError::Buffer`.
    pub fn try_accumulate_prepared_observed(
        &self,
        prepared: &WhittedGpuPrepared,
        offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
    ) -> (GpuAccumulate, u64) {
        self.accumulate_prepared_impl(prepared, offset, spp, accum, cancel, |_| {})
    }

    fn accumulate_prepared_impl(
        &self,
        prepared: &WhittedGpuPrepared,
        offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
        filter: impl FnOnce(&mut [Vec3]),
    ) -> (GpuAccumulate, u64) {
        let (width, height) = prepared.size;
        if let Err(error) =
            super::super::backend::check_one_entry_per_pixel(accum.len(), width, height)
        {
            return (GpuAccumulate::Refused(error), 0);
        }
        if cancel() {
            return (GpuAccumulate::Cancelled, 0);
        }
        let pixels = u64::from(prepared.inner.pixels);
        if let Some(reason) = self.request_decline(pixels, prepared.inner.taps, offset, spp) {
            return (GpuAccumulate::Declined(reason), 0);
        }
        let _ = self.try_recover();
        let limits = self.configured_limits();
        let turn_limits = WhittedGpuTurnLimits {
            max_chunk_pixels: limits.map_or(CHUNK_PIXELS, |value| {
                let budget = (value.chunk_budget_bytes / 12).clamp(1, CHUNK_PIXELS as usize);
                u32::try_from(budget).expect("clamped to CHUNK_PIXELS")
            }),
            max_chunks: limits.map_or(2, |value| value.chunks_per_turn.clamp(1, 2)),
        };
        // The frame's sums live in a buffer the backend keeps between calls: zeroed here, taken
        // out while this request uses it (a concurrent request allocates its own), and written
        // into `accum` only when every chunk succeeded.
        let kept = std::mem::take(
            &mut *self
                .sums
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        // `pixels` came from a `u32` field, so the conversion is exact.
        let mut sums = frame_sums(
            kept,
            usize::try_from(prepared.inner.pixels).expect("u32 fits usize"),
        );
        let samples = SampleRange::new(offset, spp);
        let outcome = self.trace_frame(prepared, samples, turn_limits, &mut sums, cancel);
        let receipt = match outcome {
            Ok(pixels) => {
                filter(&mut sums);
                for (dst, value) in accum.iter_mut().zip(&sums) {
                    *dst += *value;
                }
                (GpuAccumulate::Done, pixels as u64 * u64::from(spp))
            }
            Err(outcome) => (outcome, 0),
        };
        *self
            .sums
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = sums;
        receipt
    }

    /// Traces every pixel of `prepared` into `sums` (one entry per pixel), a bounded pair of
    /// chunks per FIFO turn. `Done` only when every pixel was traced and `cancel` never fired.
    fn trace_frame(
        &self,
        prepared: &WhittedGpuPrepared,
        samples: SampleRange,
        turn_limits: WhittedGpuTurnLimits,
        sums: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
    ) -> Result<usize, GpuAccumulate> {
        let SampleRange { offset, count: spp } = samples;
        let total = prepared.inner.pixels;
        let mut first = 0u32;
        while first < total {
            let ticket = self.turnstile.take_ticket();
            let _turn = self.turnstile.wait_for_turn(ticket);
            if cancel() {
                return Err(GpuAccumulate::Cancelled);
            }
            let Ok(mut current) = self.lock_renderer() else {
                return Err(GpuAccumulate::Declined(DECLINE_WHITTED_NO_RENDERER));
            };
            let Some(renderer) = current.as_mut() else {
                return Err(GpuAccumulate::Declined(DECLINE_WHITTED_NO_RENDERER));
            };
            let remaining = WhittedGpuRange {
                first_pixel: first,
                pixels: total - first,
                sample_offset: offset,
                spp,
            };
            match renderer.trace_turn(&prepared.inner, remaining, turn_limits, cancel) {
                Ok(Some(part)) => {
                    // The loop advances by what the renderer returned: never by nothing, never
                    // past the frame.
                    let returned = part.len();
                    #[cfg(test)]
                    let returned = self.seams.take_chunk_len().unwrap_or(returned);
                    let Some(count) = chunk_advance(returned, total - first) else {
                        tracing::info!("Ray-Traced GPU request declined: {DECLINE_WHITTED_CHUNK}");
                        return Err(GpuAccumulate::Declined(DECLINE_WHITTED_CHUNK));
                    };
                    let range = first as usize..(first + count) as usize;
                    sums[range].copy_from_slice(&part);
                    first += count;
                }
                Ok(None) => return Err(GpuAccumulate::Cancelled),
                Err(error) => {
                    let reason = self.record_error(&mut current, &error);
                    return Err(GpuAccumulate::Declined(reason));
                }
            }
        }
        if cancel() {
            return Err(GpuAccumulate::Cancelled);
        }
        Ok(first as usize)
    }

    /// Convenience for one-shot consumers. Repeated consumers should retain the
    /// prepared snapshot and call `try_accumulate_prepared_cancellable` instead. `samples` is the
    /// sample range to trace.
    ///
    /// An `accum` that is not `scene.width * scene.height` long is declined with `SceneError::Buffer`.
    pub fn try_accumulate_cancellable(
        &self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        prep: &WhittedPrep<'_>,
        samples: SampleRange,
        accum: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
    ) -> GpuAccumulate {
        let SampleRange { offset, count: spp } = samples;
        if let Err(error) =
            super::super::backend::check_one_entry_per_pixel(accum.len(), scene.width, scene.height)
        {
            return GpuAccumulate::Refused(error);
        }
        if cancel() {
            return GpuAccumulate::Cancelled;
        }
        let taps = crate::renderer::engine::RayOptions {
            aa_taps: prep.taps,
            fire: false,
        }
        .sanitized()
        .aa_taps;
        let pixels = u64::from(scene.width) * u64::from(scene.height);
        if let Some(reason) = self.request_decline(pixels, u32::from(taps), offset, spp) {
            return GpuAccumulate::Declined(reason);
        }
        match self.prepare_cancellable(scene, tools, prep, cancel) {
            Ok(prepared) => {
                self.try_accumulate_prepared_cancellable(&prepared, offset, spp, accum, cancel)
            }
            Err(outcome) => outcome,
        }
    }
}

#[cfg(test)]
mod tests;
