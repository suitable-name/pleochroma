//! The dedicated display thread: owns the À-Trous denoiser, its scratch buffers, and
//! the `FramebufferTransfer`, so denoise+tonemap+push never blocks the render thread's
//! own trace loop. `LiveLoop::send_cycle` in `worker/present.rs` decides when a cycle is
//! handed over.

use super::{
    context::wake::LoopWake,
    denoise::{DenoiseScratch, FirstHitSnapshot},
    frame_helpers::{FrameActivityFlags, FramePayload, push_frame_to_ui},
    metrics_worker::{NOT_YET_EVALUATED, ViewFigures},
    redraw_gate::RedrawGate,
    trace_state::{TraceActivitySink, TraceStamp},
};
use crate::{
    bridge::pixel_buffer::FramebufferTransfer,
    gui::{background::panic_text, thread_start::{refusal_sentence, start_view_worker}},
};
use glam::Vec3;
use pleochroma::renderer::{
    denoise::{AtrousDenoiser, AtrousParams},
    frame_denoise::denoise_and_tonemap_frame_with_params_threads_into_cancellable,
    tonemap::tonemap_to_rgba_with_threads_into,
};
use slint::Weak;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};

mod delivery;
pub(super) use delivery::{Delivery, Receipt};

/// Which cycle a work belongs to and what makes it obsolete.
pub(super) struct CycleTicket {
    /// [`DisplayHandle::current_generation`] when the picture was copied.
    pub(super) generation: u64,
    pub(super) scene_generation: u64,
    /// Raised by the first edit after the picture was copied.
    pub(super) cancel: Arc<AtomicBool>,
}

/// The first-hit guide buffers the denoiser reads.
#[derive(Clone, Copy)]
pub(super) struct GuideSlices<'a> {
    pub(super) depth: &'a [f32],
    pub(super) normal: &'a [Vec3],
    pub(super) facet_id: &'a [i32],
    pub(super) path_sig: &'a [u32],
}

/// The picture of one cycle, read from the render loop's buffers.
pub(super) struct CycleSource<'a> {
    pub(super) size: (u32, u32),
    /// How many samples the sum holds: its divisor, and what the denoiser's strength follows.
    pub(super) samples: u32,
    /// Writes the running sum into the cycle's own buffer.
    pub(super) sum: &'a dyn Fn(&mut Vec<Vec3>),
    /// The first-hit guides; `None` shows the picture without the denoiser.
    pub(super) guides: Option<GuideSlices<'a>>,
}

/// One display cycle's worth of inputs, copied out of the render loop's buffers under
/// no lock (the render loop only hands off a [`DisplayWork`] it isn't touching
/// anymore). Reused across cycles via [`DisplayHandle::reclaim`] instead of
/// reallocated every time.
pub(super) struct DisplayWork {
    /// Stamped with [`DisplayHandle::current_generation`] at snapshot time. The
    /// display thread drops (never pushes) a result whose `generation` no longer
    /// matches the shared counter's CURRENT value, which keeps a `dirty`/resize reset
    /// from letting a stale frame reach the screen.
    generation: u64,
    scene_generation: u64,
    width: u32,
    height: u32,
    current_sample_count: u32,
    denoise_enabled: bool,
    accum: Vec<Vec3>,
    /// The first-hit guide buffers feed only the denoiser, so they are filled only when
    /// `denoise_enabled` and are empty otherwise.
    depth: Vec<f32>,
    normal: Vec<Vec3>,
    facet_id: Vec<i32>,
    path_sig: Vec<u32>,
    /// The figures of the view card, copied through to the UI callback.
    figures: ViewFigures,
    /// Camera movement and convergence at hand-off time (see
    /// [`FrameActivityFlags`]). Defaults to "camera moving, not converged" so
    /// [`Self::empty`]'s never-filled state cannot spuriously start an activity.
    activity_flags: FrameActivityFlags,
    cancel: Option<Arc<AtomicBool>>,
    /// The answer owed for this cycle, set by [`DisplayHandle::send`].
    receipt: Option<Receipt>,
}

impl DisplayWork {
    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    /// Converts this snapshot directly into the display buffer, reusing the thread's
    /// denoiser scratch. The caller owns CPU-budget leases and checks staleness before push.
    fn render_rgba(
        &self,
        scratch: &mut DenoiseScratch<'_>,
        threads: usize,
        rgba: &mut [u8],
        cancel: &AtomicBool,
    ) -> bool {
        if self.denoise_enabled {
            denoise_and_tonemap_frame_with_params_threads_into_cancellable(
                FirstHitSnapshot {
                    width: self.width,
                    height: self.height,
                    current_sample_count: self.current_sample_count,
                    accum_buffer: &self.accum,
                    first_hit_depth: &self.depth,
                    first_hit_normal: &self.normal,
                    first_hit_facet_id: &self.facet_id,
                    first_hit_path_sig: &self.path_sig,
                },
                scratch,
                &display_params(
                    self.activity_flags.phase.is_preview() || self.activity_flags.camera_moving,
                ),
                threads,
                rgba,
                cancel,
            )
        } else {
            // The plain running average (what `tonemap_running_average` computes),
            // with a zero sample count read as one.
            let inv_samples = 1.0 / self.current_sample_count.max(1) as f32;
            tonemap_to_rgba_with_threads_into(&self.accum, inv_samples, threads, rgba);
            true
        }
    }

    /// A fresh, empty work buffer -- allocates nothing until [`Self::fill`] populates
    /// it; `fill`'s `clear` + `extend_from_slice` reuses whatever capacity a previous
    /// cycle already grew each `Vec` to.
    const fn empty() -> Self {
        Self {
            generation: 0,
            scene_generation: 0,
            cancel: None,
            receipt: None,
            width: 0,
            height: 0,
            current_sample_count: 0,
            denoise_enabled: true,
            accum: Vec::new(),
            depth: Vec::new(),
            normal: Vec::new(),
            facet_id: Vec::new(),
            path_sig: Vec::new(),
            activity_flags: FrameActivityFlags {
                phase: super::local_preview::RenderPhase::Bootstrap,
                samples: 0,
                target_samples: 0,
                camera_moving: true,
                converged: false,
                stamp: TraceStamp::NONE,
            },
            figures: NOT_YET_EVALUATED,
        }
    }

    /// Overwrites every field of the cycle from this frame's live render-loop state, reusing
    /// the heap buffers. The guide buffers are copied only when the denoiser will read them;
    /// otherwise they are emptied.
    pub(super) fn fill(
        &mut self,
        ticket: CycleTicket,
        source: &CycleSource<'_>,
        figures: ViewFigures,
        activity_flags: FrameActivityFlags,
    ) {
        let CycleTicket {
            generation,
            scene_generation,
            cancel,
        } = ticket;
        self.generation = generation;
        self.scene_generation = scene_generation;
        self.cancel = Some(cancel);
        (self.width, self.height) = source.size;
        self.current_sample_count = source.samples;
        self.denoise_enabled = source.guides.is_some();
        self.activity_flags = activity_flags;
        self.accum.clear();
        (source.sum)(&mut self.accum);
        self.depth.clear();
        self.normal.clear();
        self.facet_id.clear();
        self.path_sig.clear();
        if let Some(guides) = source.guides {
            self.depth.extend_from_slice(guides.depth);
            self.normal.extend_from_slice(guides.normal);
            self.facet_id.extend_from_slice(guides.facet_id);
            self.path_sig.extend_from_slice(guides.path_sig);
        }
        self.figures = figures;
    }

    /// Adds a remote contribution into this cycle's accumulator copy and counts its samples,
    /// returning the remote sample count `add` reported. Adding in place avoids a full-frame
    /// scratch copy, and the sums are the same.
    pub(super) fn add_remote(&mut self, add: impl FnOnce(&mut [Vec3]) -> u32) -> u32 {
        let done = add(&mut self.accum);
        self.current_sample_count += done;
        if !self.activity_flags.phase.is_preview() {
            self.activity_flags.samples = self.current_sample_count;
            self.activity_flags.converged = self.activity_flags.target_samples > 0
                && self.current_sample_count >= self.activity_flags.target_samples;
        }
        done
    }
}

/// What the tests of the render loop read of a work they hold, and how they answer it.
#[cfg(test)]
impl DisplayWork {
    /// The scene ticket carried to the display queue by the live loop.
    #[cfg(all(feature = "gpu", feature = "render-bench"))]
    pub(super) const fn scene_generation(&self) -> u64 {
        self.scene_generation
    }

    pub(super) const fn samples(&self) -> u32 {
        self.current_sample_count
    }

    pub(super) fn sum(&self) -> &[Vec3] {
        &self.accum
    }

    pub(super) const fn flags(&self) -> FrameActivityFlags {
        self.activity_flags
    }

    pub(super) const fn converged(&self) -> bool {
        self.flags().converged
    }

    /// Answers the cycle and wakes the render loop, as the window does.
    pub(super) fn settle(self, delivery: Delivery) {
        if let Some(receipt) = self.receipt {
            receipt.settle_from_window(delivery);
        }
    }
}

/// The far end of a [`DisplayHandle::held`] handle: the works wait here for the test.
#[cfg(test)]
pub(super) struct HeldDisplay {
    works: Receiver<DisplayWork>,
    in_flight: Arc<AtomicBool>,
    told: Sender<(TraceStamp, Delivery)>,
}

#[cfg(test)]
impl HeldDisplay {
    /// Takes the next work and frees the handle.
    pub(super) fn next(&self) -> Option<DisplayWork> {
        let work = self.works.try_recv().ok()?;
        self.in_flight.store(false, Ordering::Release);
        Some(work)
    }

    /// Puts an answer of any stamp into the channel.
    pub(super) fn tell(&self, stamp: TraceStamp, delivery: Delivery) {
        // A loop that has ended listens no more.
        let _ = self.told.send((stamp, delivery));
    }
}

/// The render loop's handle onto the dedicated display thread: hands off a cycle,
/// reclaims a pooled buffer, and coordinates the generation/in-flight state that keeps
/// at most one cycle running and a reset from letting a stale frame through. See
/// [`spawn_display_thread`].
pub(super) struct DisplayHandle {
    work_tx: Sender<DisplayWork>,
    pool_rx: Receiver<DisplayWork>,
    in_flight: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    /// Why there is no display thread, when the system refused it: the refusal line says so
    /// and the render loop traces nothing.
    unstarted: Option<String>,
    /// Handed to the receipt of every cycle.
    told: Sender<(TraceStamp, Delivery)>,
    /// What became of the cycles, see [`Self::settled`].
    deliveries: Receiver<(TraceStamp, Delivery)>,
    /// The wake of the render loop, for an answer given by the window.
    wake: Arc<LoopWake>,
    /// Every cycle is answered with [`Delivery::Shown`] at once.
    #[cfg(test)]
    answers: bool,
}

/// What the refusal line says when the system refuses the display thread.
fn unstarted_sentence(error: &std::io::Error) -> String {
    let sentence = refusal_sentence("The live view cannot be drawn", error);
    format!("{sentence} Restart the program to try again.")
}

impl DisplayHandle {
    /// Why nothing sent here is ever shown; `None` with a display thread.
    pub(super) fn unstarted(&self) -> Option<&str> {
        self.unstarted.as_deref()
    }

    /// The handle a refused display thread leaves behind.
    #[cfg(test)]
    pub(super) fn refused(error: &std::io::Error) -> Self {
        Self {
            unstarted: Some(unstarted_sentence(error)),
            ..Self::detached()
        }
    }

    /// A handle with no display thread behind it, for a test that drives the render loop: a
    /// cycle sent into it counts as shown at once, is dropped and never leaves the handle busy.
    #[cfg(test)]
    pub(super) fn detached() -> Self {
        let (handle, _work_rx, _pool_tx) = Self::unthreaded(Arc::default());
        Self {
            answers: true,
            ..handle
        }
    }

    /// A handle whose works wait until the test takes and answers them.
    #[cfg(test)]
    pub(super) fn held(wake: Arc<LoopWake>) -> (Self, HeldDisplay) {
        let (handle, works, _pool_tx) = Self::unthreaded(wake);
        let held = HeldDisplay {
            works,
            in_flight: Arc::clone(&handle.in_flight),
            told: handle.told.clone(),
        };
        (handle, held)
    }

    /// A handle without a display thread, with both far ends of its channels.
    #[cfg(test)]
    fn unthreaded(wake: Arc<LoopWake>) -> (Self, Receiver<DisplayWork>, Sender<DisplayWork>) {
        let (work_tx, work_rx) = channel::<DisplayWork>();
        let (pool_tx, pool_rx) = channel::<DisplayWork>();
        let (told, deliveries) = channel();
        let handle = Self {
            work_tx,
            pool_rx,
            in_flight: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            unstarted: None,
            told,
            deliveries,
            wake,
            answers: false,
        };
        (handle, work_rx, pool_tx)
    }

    /// Wait for the final display slot, but yield immediately to a new camera.
    pub(super) fn wait_until_ready(&self, cancel: &AtomicBool) -> bool {
        let start = std::time::Instant::now();
        while self.busy() {
            if cancel.load(Ordering::Acquire) {
                return false;
            }
            if start.elapsed() >= super::pacing::DISPLAY_BUSY_WAIT_TIMEOUT {
                tracing::warn!("display thread still busy after the convergence wait timeout");
                return false;
            }
            thread::sleep(CONVERGENCE_WAIT_POLL);
        }
        !cancel.load(Ordering::Acquire)
    }
    /// `true` while the display thread is processing a sent cycle. The render loop
    /// must not send another while this holds, except for convergence frames which
    /// wait this out to ensure they display exactly once.
    pub(super) fn busy(&self) -> bool {
        self.in_flight.load(Ordering::Acquire)
    }

    /// Invalidates any in-flight (or queued) display result -- call whenever the
    /// render loop resets progressive accumulation, so a cycle from the OLD pose is
    /// dropped rather than displayed after the reset.
    pub(super) fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub(super) fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Reclaims a pooled [`DisplayWork`] freed by a completed cycle, or allocates a
    /// fresh empty one if none is available yet (only for the first cycle or two).
    pub(super) fn reclaim(&self) -> DisplayWork {
        self.pool_rx
            .try_recv()
            .unwrap_or_else(|_| DisplayWork::empty())
    }

    /// Hands `work` off to the display thread and marks a cycle in flight. Callers must
    /// have already confirmed [`Self::busy`] is `false`.
    ///
    /// A failed send means the display thread has exited. `in_flight` is cleared in that
    /// case, because nothing would clear it later and [`Self::busy`] would stay `true`,
    /// blocking the render loop's convergence wait. The dropped work's receipt says
    /// [`Delivery::Failed`] by itself.
    pub(super) fn send(&self, mut work: DisplayWork) {
        work.receipt = Some(Receipt::new(
            work.activity_flags.stamp,
            self.told.clone(),
            Arc::clone(&self.wake),
        ));
        #[cfg(test)]
        if self.answers {
            if let Some(receipt) = work.receipt.take() {
                receipt.settle(Delivery::Shown);
            }
            return;
        }
        self.in_flight.store(true, Ordering::Release);
        if self.work_tx.send(work).is_err() {
            self.in_flight.store(false, Ordering::Release);
        }
    }

    /// What became of the cycles since the last read, by the stamp of their picture.
    pub(super) fn settled(&self) -> impl Iterator<Item = (TraceStamp, Delivery)> {
        self.deliveries.try_iter()
    }
}

/// Clears `in_flight` on any exit path, including panic unwinding. The normal
/// path clears it explicitly after finishing; this guard is a safety net so a
/// panic mid-cycle cannot leave `in_flight` permanently true, which would wedge
/// the convergence wait forever.
struct InFlightGuard<'a>(&'a AtomicBool);

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Ends a display cycle: the buffers go back for the render loop to reuse (a failed send means
/// the render loop is already gone), and only then does dropping the guard release `in_flight`,
/// once, so a job started in between keeps its busy flag. `wake` is told last: a parked render
/// loop may hold a metrics result or a remote frame back until the display is free.
fn finish_cycle(
    guard: InFlightGuard<'_>,
    pool_tx: &Sender<DisplayWork>,
    work: DisplayWork,
    wake: &LoopWake,
) {
    let _ = pool_tx.send(work);
    drop(guard);
    wake.notify();
}

/// Number of A-Trous passes while the camera is moving. The two widest passes (strides 8
/// and 16) cost 40 % of the denoiser and only refine a frame the next orbit step replaces,
/// so they run once the camera settles.
const MOVING_DENOISE_PASSES: u32 = 3;

/// Reports a panicking display cycle without terminating the display thread.
fn report_display_panic(payload: &(dyn std::any::Any + Send), width: u32, height: u32) {
    let message = panic_text(payload);
    tracing::error!(
        width,
        height,
        "display thread's denoise/tonemap/push cycle panicked -- dropping \
         this one frame and continuing with the next: {message}"
    );
}

/// The filter parameters for one display cycle: the defaults, with the widest passes
/// skipped while `camera_moving`.
fn display_params(camera_moving: bool) -> AtrousParams {
    let mut params = AtrousParams::default();
    if camera_moving {
        params.num_passes = MOVING_DENOISE_PASSES;
    }
    params
}

/// Tells the render loop that a cycle's picture will not be shown.
fn withdraw(receipt: Option<Receipt>) {
    if let Some(receipt) = receipt {
        receipt.settle(Delivery::Withdrawn);
    }
}

/// The denoiser, its scratch buffers and the framebuffer of the display thread.
struct CycleBuffers {
    denoiser: AtrousDenoiser,
    avg_color_buf: Vec<Vec3>,
    filtered_buf: Vec<Vec3>,
    fb_transfer: FramebufferTransfer,
    width: u32,
    height: u32,
}

impl CycleBuffers {
    const fn new() -> Self {
        Self {
            denoiser: AtrousDenoiser::new(),
            avg_color_buf: Vec::new(),
            filtered_buf: Vec::new(),
            fb_transfer: FramebufferTransfer::new(1, 1),
            width: 0,
            height: 0,
        }
    }

    /// Has the next cycle build its framebuffer anew.
    const fn forget_size(&mut self) {
        self.width = 0;
        self.height = 0;
    }

    /// Filters and tone-maps `work` into a new picture; `None` when it became obsolete
    /// meanwhile.
    fn filter(
        &mut self,
        work: &DisplayWork,
        generation: &AtomicU64,
    ) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
        if work.width != self.width || work.height != self.height {
            self.fb_transfer = FramebufferTransfer::new(work.width, work.height);
            self.width = work.width;
            self.height = work.height;
        }

        // The frame is tone-mapped straight into the buffer handed to Slint:
        // no intermediate byte vector and no second copy.
        let uncancelled = AtomicBool::new(false);
        let cancel = work.cancel.as_deref().unwrap_or(&uncancelled);
        let mut completed = true;
        let display_start = std::time::Instant::now();
        let _lease = pleochroma::renderer::tonemap::live_cpu_budget::single_core_lease();
        // Once converged, lend the tracing partition to the final
        // filter. The lease keeps a newly started trace from competing;
        // camera cancellation still interrupts the obsolete filter.
        let _final_lease = work
            .activity_flags
            .converged
            .then(pleochroma::renderer::tonemap::live_cpu_budget::trace_lease);
        let display_threads = if work.activity_flags.converged {
            pleochroma::renderer::tonemap::effective_thread_count(0)
        } else {
            pleochroma::renderer::tonemap::live_cpu_budget::partition().1
        };
        let image = self.fb_transfer.fill_with(|rgba| {
            completed = work.render_rgba(
                &mut DenoiseScratch {
                    denoiser: &mut self.denoiser,
                    avg_color_buf: &mut self.avg_color_buf,
                    filtered_buf: &mut self.filtered_buf,
                },
                display_threads,
                rgba,
                cancel,
            );
        });
        if !completed || work.cancelled() || work.generation != generation.load(Ordering::Acquire)
        {
            return None;
        }
        tracing::debug!(
            width = work.width,
            height = work.height,
            elapsed_ms = display_start.elapsed().as_millis(),
            "live display pass completed"
        );
        Some(image)
    }
}

/// Spawns the dedicated display thread and returns the render loop's [`DisplayHandle`].
///
/// The display thread owns the `AtrousDenoiser`, its scratch buffers, and the
/// `FramebufferTransfer` (reallocated whenever a cycle's `width`/`height` differ from
/// the last one processed) -- denoising, tone-mapping, and pushing to the UI all
/// happen off the render thread's own trace loop.
///
/// Runs until `work_tx` (owned by the returned [`DisplayHandle`]) is dropped, which
/// happens when `spawn_render_thread`'s loop exits -- at which point `work_rx.recv()`
/// returns `Err` and this thread ends cleanly.
pub(super) fn spawn_display_thread<T, F, M>(
    ui_weak: Weak<T>,
    update_image: F,
    update_metrics: M,
    wake: Arc<LoopWake>,
) -> DisplayHandle
where
    // `TraceActivitySink` lets `push_frame_to_ui` reach `ActivityModel` while
    // staying generic over `T`.
    T: TraceActivitySink + 'static,
    F: Fn(&T, slint::SharedPixelBuffer<slint::Rgba8Pixel>, u64) + Send + 'static + Clone,
    M: Fn(&T, ViewFigures) + Send + 'static + Clone,
{
    let (work_tx, work_rx) = channel::<DisplayWork>();
    let (pool_tx, pool_rx) = channel::<DisplayWork>();
    let in_flight = Arc::new(AtomicBool::new(false));
    let generation = Arc::new(AtomicU64::new(0));
    let in_flight_thread = Arc::clone(&in_flight);
    let generation_thread = Arc::clone(&generation);
    let (told, deliveries) = channel();
    let handle_wake = Arc::clone(&wake);

    // Coalesces a burst of finished display cycles into at most one pending Slint
    // UI-thread closure -- see `push_frame_to_ui`/`RedrawGate`: `in_flight`/`busy()`
    // only bounds cycles being CONVERTED, not results already queued in Slint's event loop.
    let redraw_gate: Arc<RedrawGate<FramePayload>> = Arc::new(RedrawGate::new());

    // Refused, the closure and its receiver are dropped: `DisplayHandle::send` treats that as
    // a gone display thread, so no cycle stays marked in flight.
    let started = start_view_worker("display", move || {
        let mut buffers = CycleBuffers::new();

        while let Ok(mut work) = work_rx.recv() {
            // Clears in_flight exactly once, whichever way the cycle ends (also a panic
            // outside the catch below), and only after the buffers went back.
            let in_flight_guard = InFlightGuard(&in_flight_thread);
            let receipt = work.receipt.take();

            // A reset landing after this item was snapshotted means its pose/
            // accumulation no longer matches what belongs on screen -- drop it.
            let stale =
                work.cancelled() || work.generation != generation_thread.load(Ordering::Acquire);

            if stale {
                withdraw(receipt);
            } else {
                // Catch panics in denoise/tonemap/framebuffer-copy/UI-push so a bad
                // frame only costs that one frame, not the entire session (which would
                // wedge the convergence wait forever if in_flight gets stuck true). The
                // receipt is moved in: a panic drops it, which says the picture was lost.
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let Some(image) = buffers.filter(&work, &generation_thread) else {
                        withdraw(receipt);
                        return;
                    };
                    push_frame_to_ui(
                        &ui_weak,
                        &update_image,
                        &update_metrics,
                        &redraw_gate,
                        FramePayload {
                            image,
                            scene_generation: work.scene_generation,
                            figures: work.figures.clone(),
                            activity_flags: work.activity_flags,
                            cancel: work.cancel.clone(),
                            receipt,
                        },
                    );
                }));
                if let Err(payload) = outcome {
                    report_display_panic(payload.as_ref(), work.width, work.height);
                    // The framebuffer and its size may have been left mid update by the
                    // unwind; forcing a rebuild next cycle is cheap and guarantees they can
                    // never stay mismatched with a future `work`.
                    buffers.forget_size();
                }
            }

            finish_cycle(in_flight_guard, &pool_tx, work, &wake);
        }
    });
    let unstarted = started.err().map(|error| {
        tracing::error!("the display thread could not be created: {error}");
        unstarted_sentence(&error)
    });

    DisplayHandle {
        work_tx,
        pool_rx,
        in_flight,
        generation,
        unstarted,
        told,
        deliveries,
        wake: handle_wake,
        #[cfg(test)]
        answers: false,
    }
}

/// Poll interval of [`DisplayHandle::wait_until_ready`].
///
/// The final picture and the first preview are not skipped while the display thread is busy:
/// their send waits for a free display thread, until a cancel or
/// `pacing::DISPLAY_BUSY_WAIT_TIMEOUT`.
pub(super) const CONVERGENCE_WAIT_POLL: Duration = Duration::from_millis(1);

#[cfg(test)]
mod tests;
