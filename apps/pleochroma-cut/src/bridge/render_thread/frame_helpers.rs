//! Small, pure, unit-tested per-frame helpers [`spawn_render_thread`] calls into: the
//! accumulation-buffer reset ([`update_accumulation_state`]), the
//! suspension/ownership/combining decisions for Local+Remote combined live rendering
//! ([`SuspensionFlags`]/[`remote_suspends_local`]/[`should_combine_remote`]/
//! [`resolve_remote_ownership`]), and the UI hand-off
//! ([`push_frame_to_ui`]). See `mod.rs`'s doc comment for the full design.
//!
//! [`spawn_render_thread`]: super::spawn_render_thread

use super::{
    display_thread::{Delivery, Receipt},
    local_preview::RenderPhase,
    metrics_worker::ViewFigures,
    redraw_gate::{EnqueueError, RedrawGate, retry_in_background},
    trace_state::{self, ShownTrace, TraceActivitySink, TraceDisplay, TraceStamp},
};
use crate::{gui::window_local::window_local, settings::model::LiveComputeTarget};
use glam::Vec3;
use slint::{ComponentHandle, Weak};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

window_local! {
    /// What the window shows of the trace. Read and written on the UI thread only, from the
    /// closures this module queues.
    static SHOWN_TRACE: ShownTrace, holds: |_| false;
}

/// Hard limit even while a full-size trace keeps making progress.
#[cfg(any(test, feature = "ui-harness"))]
pub const TRACE_TOTAL_CAP: Duration = Duration::from_mins(15);

/// How long a live trace may go without showing additional samples.
#[cfg(any(test, feature = "ui-harness"))]
const TRACE_IDLE_CAP: Duration = Duration::from_mins(5);

/// One displayed final-quality frame, identified by its own scene and presentation counter.
#[cfg(any(test, feature = "ui-harness"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceFrame {
    /// The scene used to trace this frame.
    pub scene: u64,
    /// The accepted viewport frame's presentation counter.
    pub frame: usize,
    /// Final-quality samples reported for this picture.
    pub samples: u32,
    /// The render's actual sample target.
    pub target: u32,
    /// The renderer declared this frame converged, including adaptive termination.
    pub converged: bool,
}

#[cfg(any(test, feature = "ui-harness"))]
impl TraceFrame {
    #[must_use]
    pub const fn same_trace(self, other: Self) -> bool {
        self.scene == other.scene && self.target == other.target
    }

    #[must_use]
    pub const fn finished(self) -> bool {
        self.converged && self.target > 0 && self.samples >= self.target
    }
}

#[cfg(any(test, feature = "ui-harness"))]
pub struct TraceWatch {
    deadline: Duration,
    progress: Option<TraceFrame>,
}

#[cfg(any(test, feature = "ui-harness"))]
impl TraceWatch {
    #[must_use]
    pub const fn new() -> Self {
        Self { deadline: TRACE_IDLE_CAP, progress: None }
    }

    #[must_use]
    pub fn expired(&self, elapsed: Duration) -> bool {
        elapsed >= self.deadline
    }

    #[must_use]
    pub const fn has_progress(&self) -> bool {
        self.progress.is_some()
    }

    pub fn observe(
        &mut self,
        elapsed: Duration,
        scene: Option<u64>,
        shown: Option<TraceFrame>,
        displayed_frame: Option<usize>,
        previous_frame: usize,
        running: bool,
    ) -> Result<(), &'static str> {
        if self.expired(elapsed) {
            return Ok(());
        }
        if let Some(last) = self.progress
            && scene != Some(last.scene)
        {
            return Err("the traced scene changed while its frame was settling");
        }
        let Some(frame) = shown else {
            if self.progress.is_some_and(|last| displayed_frame.is_some_and(|frame| frame > last.frame)) {
                return Err("the live trace lost its stable frame while settling");
            }
            return Ok(());
        };
        if let Some(last) = self.progress
            && (!frame.same_trace(last) || frame.samples < last.samples || frame.frame < last.frame)
        {
            return Err("the traced samples or target reset while their frame was settling");
        }
        if running && !frame.converged && frame.frame > previous_frame
            && frame.samples > 0 && frame.samples < frame.target
            && self.progress.is_none_or(|last| frame.frame > last.frame && frame.samples > last.samples)
        {
            self.deadline = (elapsed + TRACE_IDLE_CAP).min(TRACE_TOTAL_CAP);
            self.progress = Some(frame);
        }
        Ok(())
    }

    #[must_use]
    pub fn finished(&self, shown: Option<TraceFrame>, local: bool) -> bool {
        match self.progress {
            Some(last) => shown.is_some_and(|frame| {
                frame.same_trace(last) && frame.frame > last.frame && frame.finished()
            }),
            None if local => shown.is_some_and(TraceFrame::finished),
            None => true,
        }
    }
}

#[cfg(feature = "ui-harness")]
window_local! {
    static LIVE_TRACE_FRAME: Option<TraceFrame>, holds: |_| false;
}

/// Read the most recent accepted live-trace receipt on the window thread.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn accepted_live_frame() -> Option<TraceFrame> {
    LIVE_TRACE_FRAME.with(|shown| *shown)
}

#[cfg(any(test, feature = "ui-harness"))]
const fn trace_frame(
    before: usize,
    after: usize,
    scene: u64,
    flags: FrameActivityFlags,
) -> Option<TraceFrame> {
    if after == before || flags.phase.is_preview() || flags.camera_moving {
        return None;
    }
    Some(TraceFrame {
        scene,
        frame: after,
        samples: flags.samples,
        target: flags.target_samples,
        converged: flags.converged,
    })
}

/// Camera movement and convergence flags for activity tracking: whether the
/// current frame is a camera-orbit redraw (which should not start/finish a trace
/// activity) and whether it has converged (which finishes the activity). A named
/// struct rather than two positional bools prevents silent transposition errors.
#[derive(Debug, Clone, Copy)]
pub(super) struct FrameActivityFlags {
    pub(super) phase: RenderPhase,
    /// Final-quality committed samples; previews contribute zero.
    pub(super) samples: u32,
    pub(super) target_samples: u32,
    /// When the render loop made the message, which orders it against the others.
    pub(super) stamp: TraceStamp,
    /// Mirrors `RenderContext::holds.camera_moving` at the moment this frame's cycle was
    /// handed to the display thread -- while true, this frame is a lower-quality
    /// camera-orbit redraw, not a step toward a converged full-quality trace, so
    /// [`push_frame_to_ui`] neither starts nor finishes an activity for it.
    pub(super) camera_moving: bool,
    /// Whether THIS frame is the first frame that reaches the target
    /// `RenderContext::target_samples` (`converged_now` in `worker/present.rs`).
    pub(super) converged: bool,
}

/// Runs `change` on a copy of [`SHOWN_TRACE`] and stores it again, so nothing is borrowed
/// while the window is called.
fn with_shown_trace(change: impl FnOnce(&mut ShownTrace)) {
    let mut trace = SHOWN_TRACE.with(|trace| *trace);
    change(&mut trace);
    SHOWN_TRACE.set(trace);
}

/// What the queued announcement does, unless its scene is gone.
fn land_progress<T: TraceDisplay>(
    ui: &T,
    trace: &mut ShownTrace,
    cancel: &AtomicBool,
    generation: u64,
    flags: FrameActivityFlags,
) {
    if !cancel.load(Ordering::Acquire) {
        trace_state::show(ui, trace, generation, flags);
    }
}

/// Queues status before material preparation or tracing can block this worker.
pub(super) fn push_trace_progress<T: TraceActivitySink + 'static>(
    ui_weak: &Weak<T>,
    cancel: Arc<AtomicBool>,
    generation: u64,
    flags: FrameActivityFlags,
) {
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        with_shown_trace(|trace| land_progress(&ui, trace, &cancel, generation, flags));
    });
}

/// What becomes of the shown progress when the trace stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProgressAfterStop {
    /// It still describes the picture: a pause, a hidden view, or a remote render that
    /// writes it.
    Keep,
    /// It would claim a render that cannot happen.
    Clear,
}

/// Queues the end of the trace activity, behind everything queued before it.
pub(super) fn push_trace_stopped<T: TraceActivitySink + 'static>(
    ui_weak: &Weak<T>,
    progress: ProgressAfterStop,
) {
    let stamp = TraceStamp::next();
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        with_shown_trace(|trace| trace_state::stop(&ui, trace, stamp, progress));
    });
}

/// One finished display cycle's payload, carried by [`push_frame_to_ui`]'s [`RedrawGate`]
/// from the display thread to the Slint UI-thread closure that shows it (via
/// [`RedrawGate::take`]). Owned, since a late-running closure cannot re-read live state.
pub(super) struct FramePayload {
    pub(super) image: slint::SharedPixelBuffer<slint::Rgba8Pixel>,
    pub(super) scene_generation: u64,
    /// The figures of the view card at hand-off time.
    pub(super) figures: ViewFigures,
    pub(super) activity_flags: FrameActivityFlags,
    pub(super) cancel: Option<Arc<AtomicBool>>,
    /// The answer owed for this picture; without one nothing is told.
    pub(super) receipt: Option<Receipt>,
}

/// The picture that replaces a waiting one: the waiting one is withdrawn.
fn newer_frame(queued: FramePayload, newer: FramePayload) -> FramePayload {
    if let Some(receipt) = queued.receipt {
        receipt.settle(Delivery::Withdrawn);
    }
    newer
}

/// What the queued picture closure does: shows the picture and its trace state, unless its
/// scene is gone, and answers for it.
fn land_frame<T: TraceDisplay>(
    ui: &T,
    trace: &mut ShownTrace,
    payload: FramePayload,
    update_image: &impl Fn(&T, slint::SharedPixelBuffer<slint::Rgba8Pixel>, u64),
    update_metrics: &impl Fn(&T, ViewFigures),
) {
    let FramePayload {
        image,
        scene_generation,
        figures,
        activity_flags,
        cancel,
        receipt,
    } = payload;
    let delivery = if cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Acquire))
    {
        Delivery::Withdrawn
    } else {
        #[cfg(feature = "ui-harness")]
        let before = crate::harness_support::render_generation();
        update_image(ui, image, scene_generation);
        #[cfg(feature = "ui-harness")]
        {
            // The MainWindow increments only after it accepts and shows this image.
            let after = crate::harness_support::render_generation();
            if after != before {
                LIVE_TRACE_FRAME.set(trace_frame(before, after, scene_generation, activity_flags));
            }
        }
        update_metrics(ui, figures);
        trace_state::show(ui, trace, scene_generation, activity_flags);
        Delivery::Shown
    };
    if let Some(receipt) = receipt {
        receipt.settle_from_window(delivery);
    }
}

/// Pushes one finished frame's image and gemological metrics to the UI thread's event
/// loop, through `redraw_gate` -- see [`RedrawGate`] for why: `spawn_display_thread`'s
/// loop can finish converting and call this again before Slint runs the PREVIOUS call's
/// closure, so without this gate a burst of fast cycles could queue one closure per
/// cycle. `redraw_gate` collapses any such burst to at most one pending closure, which
/// always shows the LATEST image once it runs.
pub(super) fn push_frame_to_ui<T, F, M>(
    ui_weak: &Weak<T>,
    update_image: &F,
    update_metrics: &M,
    redraw_gate: &Arc<RedrawGate<FramePayload>>,
    payload: FramePayload,
) where
    T: TraceActivitySink + 'static,
    F: Fn(&T, slint::SharedPixelBuffer<slint::Rgba8Pixel>, u64) + Send + 'static + Clone,
    M: Fn(&T, ViewFigures) + Send + 'static + Clone,
{
    let mut enqueue = {
        let gate = Arc::clone(redraw_gate);
        let ui_weak = ui_weak.clone();
        let update_image = update_image.clone();
        let update_metrics = update_metrics.clone();
        move || {
            let closure_gate = Arc::clone(&gate);
            let update_image = update_image.clone();
            let update_metrics = update_metrics.clone();
            ui_weak
                .upgrade_in_event_loop(move |ui| {
                    let Some(payload) = closure_gate.take() else {
                        // Unreachable: a closure is queued only for a posted payload.
                        return;
                    };
                    with_shown_trace(|trace| {
                        land_frame(&ui, trace, payload, &update_image, &update_metrics);
                    });
                })
                .map_err(EnqueueError::from)
        }
    };
    let refused = redraw_gate.post_merging(payload, newer_frame, &mut enqueue);
    if let Some(retry) = refused {
        retry_in_background(redraw_gate, retry, enqueue);
    }
}

/// Pushes just this iteration's gemological metrics to the UI thread, with no image.
/// An invisible picture (e.g. the Solid view while the traced one is held) keeps updating the HUD and tilt-dialog
/// metrics without denoise, tone-map or framebuffer copies. No `RedrawGate`: this path is
/// not image-bound, so bursts do not pile up.
pub(super) fn push_metrics_to_ui<T, M>(
    ui_weak: &Weak<T>,
    update_metrics: &M,
    figures: ViewFigures,
) where
    T: ComponentHandle + 'static,
    M: Fn(&T, ViewFigures) + Send + 'static + Clone,
{
    let update_metrics = update_metrics.clone();
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        update_metrics(&ui, figures);
    });
}

/// The render loop's accumulation state, kept across frames and reallocated only on a reset.
///
/// Steady-state rendering therefore does no per-frame heap allocation. Bundled to keep
/// [`update_accumulation_state`]'s parameter list short. Preview and full resolution share
/// this state: the caller passes the effective, possibly reduced, size, so a preview-to-full
/// switch is an ordinary dimension change.
pub(super) struct AccumulationBuffers<'a> {
    pub(super) accum: &'a mut Vec<Vec3>,
    pub(super) first_hit_depth: &'a mut Vec<f32>,
    pub(super) first_hit_normal: &'a mut Vec<Vec3>,
    pub(super) first_hit_facet_id: &'a mut Vec<i32>,
}

/// Resets the accumulation state when the dimensions change, and separately when `dirty`
/// is set.
///
/// On a `dirty` reset the guide buffers keep their values, since the tracer overwrites every
/// pixel's guides on each pass.
///
/// The four buffers keep their capacity across resizes. Their capacity therefore grows to
/// the largest frame seen and is not released until the app restarts.
pub(super) fn update_accumulation_state(
    width: u32,
    height: u32,
    dirty: bool,
    buffers: &mut AccumulationBuffers<'_>,
    accum_samples: &mut u32,
    last_width: &mut u32,
    last_height: &mut u32,
) {
    // Dimension change or camera movement resets progressive accumulation
    let resized = width != *last_width || height != *last_height;
    if resized {
        let pixel_count = (width * height) as usize;
        // `clear` + `resize` keeps each Vec's capacity, so a preview<->full
        // transition re-initialises every element exactly as a fresh `vec![..]`
        // would, without a new allocation once the largest frame has been seen.
        buffers.accum.clear();
        buffers.accum.resize(pixel_count, Vec3::ZERO);
        buffers.first_hit_depth.clear();
        buffers.first_hit_depth.resize(pixel_count, 1.0e6);
        buffers.first_hit_normal.clear();
        buffers.first_hit_normal.resize(pixel_count, Vec3::ZERO);
        buffers.first_hit_facet_id.clear();
        buffers.first_hit_facet_id.resize(pixel_count, -1);
        *accum_samples = 0;
        *last_width = width;
        *last_height = height;
    }

    if dirty {
        // A resize above already zeroed `accum`; only an in-place reset needs the fill.
        if !resized {
            buffers.accum.fill(Vec3::ZERO);
        }
        *accum_samples = 0;
    }
}

/// Whether the render loop should skip tracing this iteration: an explicit user pause,
/// the picture not being visible, a remote worker SOLELY owning the displayed image
/// (`remote_suspends` -- see its own doc comment for why this isn't simply
/// `RenderContext::remote.active`), or a running high-resolution export.
///
/// A set of named [`SuspensionReason`]s rather than five positional `bool`s: transposing any
/// two at a call site would compile and silently suspend for the wrong reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SuspensionFlags(u8);

/// One reason the render loop may skip tracing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SuspensionReason {
    /// The user paused the render.
    Paused,
    /// The picture is not visible (an invisible tab).
    TabHidden,
    /// `RenderContext::remote.active`'s resolved value, already narrowed by the caller
    /// to only the case where it should suspend tracing -- see [`remote_suspends_local`].
    /// Named differently from the source field on purpose: this is "does that activity
    /// mean local must stay off", not "is remote active at all".
    RemoteOwnsImage,
    /// A high-resolution export is running.
    ExportRunning,
    /// `RenderContext::material_unresolved.is_some()`. Unlike the other reasons, this
    /// is not about ownership; it reflects whether computed results would be valid.
    MaterialUnresolved,
}

impl SuspensionReason {
    /// This reason's bit in a [`SuspensionFlags`].
    const fn bit(self) -> u8 {
        match self {
            Self::Paused => 1,
            Self::TabHidden => 1 << 1,
            Self::RemoteOwnsImage => 1 << 2,
            Self::ExportRunning => 1 << 3,
            Self::MaterialUnresolved => 1 << 4,
        }
    }
}

impl SuspensionFlags {
    /// No reason to suspend.
    pub(super) const NONE: Self = Self(0);

    /// These flags, plus `reason` when `active`.
    #[must_use]
    pub(super) const fn with(self, reason: SuspensionReason, active: bool) -> Self {
        if active {
            Self(self.0 | reason.bit())
        } else {
            self
        }
    }

    /// Whether `reason` is in the set.
    #[cfg(test)]
    pub(super) const fn has(self, reason: SuspensionReason) -> bool {
        self.0 & reason.bit() != 0
    }

    /// Whether the render loop should skip tracing: any reason at all.
    pub(super) const fn tracing_suspended(self) -> bool {
        self.0 != 0
    }

    /// Whether gemological METRICS evaluation should be skipped, distinct from
    /// full path-tracing suspension. An invisible picture must not freeze HUD
    /// metrics while the cutter edits, and neither may a remote worker that owns the picture:
    /// the metrics score the local stone, whoever traces it. Only an
    /// explicit pause or a running export blocks metrics, since those mean "nothing should
    /// compute now" versus just "nothing is on screen".
    pub(super) const fn metrics_suspended(self) -> bool {
        // `MaterialUnresolved` blocks metrics (unlike just an invisible tab)
        // because there is no honest answer to compute when the material is
        // unresolved; the other reasons mean "not right now".
        self.0 & !(SuspensionReason::TabHidden.bit() | SuspensionReason::RemoteOwnsImage.bit()) != 0
    }
}

/// Whether a resolved `remote_active == true` should suspend LOCAL tracing this frame --
/// only ever true for [`LiveComputeTarget::RemoteOnly`], the one mode where local
/// contributing anything would be immediately-discarded work. For
/// [`LiveComputeTarget::Both`], `remote_active` instead gates combining (see
/// [`should_combine_remote`]) and local keeps tracing regardless; for
/// [`LiveComputeTarget::LocalOnly`], `remote_active` never becomes `true` (no remote
/// render is ever dispatched), so this is unreachable in practice but stays total
/// rather than `unreachable!()`. Pure and unit-tested.
#[must_use]
pub(super) const fn remote_suspends_local(
    remote_active: bool,
    live_compute_target: LiveComputeTarget,
) -> bool {
    remote_active && matches!(live_compute_target, LiveComputeTarget::RemoteOnly)
}

/// Whether the render loop should claim its per-frame ranges from `RenderContext::
/// live_epoch` and fold that epoch's remote contribution into the shown image -- true
/// only for [`LiveComputeTarget::Both`] while a resolved `remote_active` says a remote
/// epoch still owns part of the image (this stays `true` well past completion, so local's
/// continued tracing keeps adding to remote's finished contribution). Always `false`
/// for `RemoteOnly`/`LocalOnly` -- `RemoteOnly` never reaches this at all since
/// [`remote_suspends_local`] suspends the whole display step outright in that mode.
/// Pure and unit-tested.
#[must_use]
pub(super) const fn should_combine_remote(
    remote_active: bool,
    live_compute_target: LiveComputeTarget,
) -> bool {
    remote_active && matches!(live_compute_target, LiveComputeTarget::Both)
}

/// Releases stale remote-image ownership. This is the only place that does so, so no
/// individual `dirty = true` call site needs to know about remote ownership. See
/// `RenderContext::remote.active` for why it stays set through a completed remote render.
///
/// The hand-off sets `dirty` and `remote_active` together, from `remote_active == false`.
/// So on the first frame that sees both set, the `dirty` belongs to the hand-off and
/// ownership is kept. A `dirty` seen while `remote_active` was already set on the previous
/// frame came from some other callback that changed the scene, so ownership is released.
/// Pure and unit-tested.
///
/// `was_remote_active_last_frame` must mean "active for THIS epoch" ([`same_epoch_as_last_frame`]):
/// a new epoch installed while the previous one was active brings its own `dirty` with it.
pub(super) const fn resolve_remote_ownership(
    dirty: bool,
    remote_active: bool,
    was_remote_active_last_frame: bool,
) -> bool {
    if dirty && remote_active && was_remote_active_last_frame {
        false
    } else {
        remote_active
    }
}

/// Whether the epoch of this frame's snapshot is the one remote ownership was held for on the
/// previous frame: `prev_active` was true and `prev` and `current`
/// are the same epoch (or both absent). Replacing epoch A with B during a slow local pass makes
/// this `false`, so B's own `dirty` is not taken for a scene change and B is not released.
/// Pure and unit-tested.
#[must_use]
pub(super) fn same_epoch_as_last_frame(
    prev_active: bool,
    prev: Option<&std::sync::Weak<crate::bridge::sample_cursor::LiveEpoch>>,
    current: Option<&std::sync::Arc<crate::bridge::sample_cursor::LiveEpoch>>,
) -> bool {
    prev_active
        && match (prev, current) {
            (None, None) => true,
            (Some(prev), Some(current)) => {
                std::ptr::eq(prev.as_ptr(), std::sync::Arc::as_ptr(current))
            }
            _ => false,
        }
}

/// How long the render loop should sleep at the end of an iteration that took `elapsed`,
/// given the target iteration length `frame`.
///
/// `paced` is whether this iteration handled a moving camera (see `pacing.rs`'s
/// `FRAME_PACE`): only those iterations are held to the frame interval, and then only by the
/// remainder the work itself did not already use. An iteration of a still picture, or one
/// that already ran past `frame`, does not sleep. Pure and unit-tested.
#[must_use]
pub(super) fn pacing_sleep(paced: bool, elapsed: Duration, frame: Duration) -> Option<Duration> {
    if !paced {
        return None;
    }
    frame.checked_sub(elapsed).filter(|rest| !rest.is_zero())
}

#[cfg(test)]
mod tests;
