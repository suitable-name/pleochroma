//! The batch stepper, which traces a list of pictures back to back on the GPU.
//!
//! [`GpuFrameRenderer::batch_step`] and friends are driven by
//! `renderer::gpu_backend::GpuBackend::try_accumulate_batch_cancellable`. The stream
//! (`renderer::gpu_backend::GpuBackend::open_stream`) uses the same chunk discipline through the
//! methods of the `stream_ops` child module.
//!
//! # What "keeping the queue fed" means here
//!
//! The single-request path ([`GpuFrameRenderer::accumulate_turn`]) drains its one pending
//! chunk before every return, so two pictures traced one after the other always leave the
//! GPU idle for the host round trip between them. The stepper instead treats the whole
//! batch as ONE chunk stream: chunk `k` of the stream is dispatched, THEN the oldest chunk of
//! the stream is drained once `R` chunks are queued (`R` is [`GpuFrameRenderer::ring`], two
//! unless a stream raised it) -- whichever picture that chunk belonged to. The first chunk of
//! picture `i + 1` is therefore queued before the last chunk of picture `i` is read back (the
//! exact overlap [`GpuFrameRenderer::run_turn_chunks`] already has between chunks of ONE
//! picture, extended across the boundary), and with `R > 2` the GPU keeps `R - 1` chunks of work.
//!
//! # Why no second set of scene buffers is needed
//!
//! Picture `i + 1`'s camera/material/planes/finishes are written into the SAME persistent
//! [`FrameSceneBuffers`] while picture `i`'s last chunk may still be executing. That is
//! safe for the reason `GpuFrameRenderer::params_buffers` already documents: `wgpu`
//! orders `queue.write_buffer` with `queue.submit` in submission order, so the write lands
//! strictly after every earlier submission that reads the buffer, and strictly before the
//! next one. A buffer that has to GROW (`FrameSceneBuffers::update`) or an HDR environment
//! that changes is replaced by a new `wgpu::Buffer`; the in-flight chunk's bind group keeps
//! the old one alive until it completes. Nothing in the stepper ever waits for the GPU
//! before uploading the next picture's scene.
//!
//! The per-chunk OUTPUT side (`outputs`/`pixel_outputs`/`staging`/`params_buffers`) is the
//! ring of `R` slots, indexed by a batch-global chunk counter instead of the per-picture
//! `chunk_index`, so consecutive chunks always land in different slots even across a picture
//! boundary. [`GpuFrameRenderer::batch_begin_turn`] sizes the ring ONCE for the largest
//! picture of the batch before anything is in flight, so no `ensure_*` call during the batch
//! can replace a buffer a pending chunk still uses. A stream cannot know its largest picture;
//! it asks [`GpuFrameRenderer::ring_need`] and [`GpuFrameRenderer::ring_holds`] before binding
//! each picture and drains every pending chunk before [`GpuFrameRenderer::grow_ring`] (the ring
//! barrier).
//!
//! # Determinism
//!
//! Every value a chunk's output depends on (absolute sample offset, pixel offset, scene)
//! comes from its own picture's [`TurnRequest`]; the ring slot, the chunk size and the
//! order chunks are queued in change only wall-clock behaviour. Each picture is summed
//! into its own zeroed scratch buffer, so a picture's result is bit-identical to running
//! it alone.

use std::{collections::VecDeque, sync::atomic::Ordering};

use glam::Vec3;

use super::{
    ChunkCursor, ChunkFrameState, GpuFrameError, GpuPipelineKind, PendingChunk, TurnRequest,
    TurnSetup, accumulate::validate_turn_request, dispatch::chunk_pixels_for,
    renderer::GpuFrameRenderer,
};

#[cfg(not(target_arch = "wasm32"))]
mod stream_ops;
#[cfg(not(target_arch = "wasm32"))]
pub use stream_ops::StreamBound;

/// What one [`GpuFrameRenderer::batch_step`] learned about the pictures, in input order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchEvent {
    /// Every sample of this picture is traced and summed into its scratch buffer.
    Done(usize),
    /// The renderer cannot serve this picture (unsupported material or environment, an empty
    /// plane list, a scratch buffer of the wrong length); nothing of it was summed. Later pictures are unaffected.
    Declined(usize),
    /// `cancel` fired: this picture and every later one are cancelled; nothing of them
    /// was summed. Earlier pictures keep their `Done`.
    Cancelled(usize),
}

/// The result of one [`GpuFrameRenderer::batch_step`].
#[derive(Debug, Default)]
pub struct BatchStep {
    /// Pictures that finished (one way or another) during this step, in input order.
    pub(crate) events: Vec<BatchEvent>,
    /// Whether this step queued a new chunk (the caller counts these against its turn
    /// budget).
    pub(crate) dispatched: bool,
}

/// One chunk queued but not yet read back, with the picture it belongs to.
struct BatchPending {
    chunk: PendingChunk,
    item: usize,
    spp: u32,
    /// The chunk is the picture's last, so draining it completes the picture.
    last_of_item: bool,
}

/// The per-picture setup [`GpuFrameRenderer::prepare_turn`] produced, valid until the
/// next picture starts or the turn is handed to another request.
struct BatchSetup<'a> {
    item: usize,
    state: ChunkFrameState<'a>,
    byte_budget_pixels: usize,
}

/// The caller-owned progress through one batch, carried across turns (and across other
/// requests' turns) exactly like [`ChunkCursor`] is for a single request.
pub struct BatchState<'a> {
    next_item: usize,
    cursor: ChunkCursor,
    /// Batch-global chunk counter: the output-slot ring index.
    global_chunk: usize,
    /// The chunks queued but not yet read back, oldest first: at most `ring - 1` between steps.
    pending: VecDeque<BatchPending>,
    setup: Option<BatchSetup<'a>>,
    /// The pipeline kind the output ring was sized for (see
    /// [`GpuFrameRenderer::batch_begin_turn`]).
    sized_for: GpuPipelineKind,
    finished: bool,
}

impl BatchState<'_> {
    /// A fresh batch cursor: first picture, first chunk, nothing pending or finished.
    pub(crate) fn new() -> Self {
        Self {
            next_item: 0,
            cursor: ChunkCursor::default(),
            global_chunk: 0,
            pending: VecDeque::new(),
            setup: None,
            sized_for: GpuPipelineKind::default(),
            finished: false,
        }
    }

    /// The picture the next step works on (the batch length once all are dispatched).
    pub(crate) const fn next_item(&self) -> usize {
        self.next_item
    }

    /// Whether every picture has been reported (`Done`, `Declined` or `Cancelled`).
    pub(crate) const fn is_finished(&self) -> bool {
        self.finished
    }
}

impl GpuFrameRenderer {
    /// Starts (or resumes after another request's turn) a batch turn: forgets the cached
    /// per-picture setup, because another request may have overwritten the scene buffers
    /// since, and sizes the output ring for the largest picture of `requests`.
    ///
    /// Must be called with nothing in flight (`state` has no pending chunk) -- true at the
    /// start of every turn, since a yielded turn drains via [`Self::batch_yield`].
    pub(crate) fn batch_begin_turn<'a>(
        &mut self,
        requests: &[TurnRequest<'a>],
        state: &mut BatchState<'a>,
    ) {
        debug_assert!(
            state.pending.is_empty(),
            "a turn must start with nothing in flight"
        );
        state.setup = None;
        self.batch_reserve(requests);
        state.sized_for = self.pipeline_kind;
    }

    /// The per-slot buffer sizes one picture of `num_pixels` pixels at `spp` samples needs:
    /// `(pixels, tuples)` per chunk, exactly the sizing [`Self::prepare_turn`] applies when it binds
    /// the picture, so the `ensure_*` calls inside it are no-ops while the ring already holds them.
    ///
    /// `None` for a picture that dispatches nothing (no samples, no pixels) or that no dispatch can
    /// hold (more samples per pixel than one dispatch takes; binding declines it).
    pub(crate) fn ring_need(&self, num_pixels: usize, spp: u32) -> Option<(usize, usize)> {
        let max_spp = super::MAX_WORKGROUPS_PER_DIMENSION * super::WORKGROUP_SIZE;
        if spp == 0 || num_pixels == 0 || spp as usize > max_spp {
            return None;
        }
        let budget = chunk_pixels_for(self.chunk_budget_bytes, spp, num_pixels);
        let budget = self.cap_byte_budget_for_wavefront(budget, spp);
        Some((budget, budget * spp as usize))
    }

    /// Grows the output ring to the largest picture of `requests`, using exactly the sizing
    /// [`Self::prepare_turn`] applies per picture, so the per-picture `ensure_*` calls inside it
    /// are no-ops while a chunk is in flight.
    fn batch_reserve(&mut self, requests: &[TurnRequest<'_>]) {
        let mut max_tuples = 0usize;
        let mut max_pixels = 0usize;
        for request in requests {
            if !request.scene.material.gpu_supported() {
                continue;
            }
            let num_pixels = request.scene.width as usize * request.scene.height as usize;
            let Some((pixels, tuples)) = self.ring_need(num_pixels, request.spp) else {
                continue;
            };
            max_pixels = max_pixels.max(pixels);
            max_tuples = max_tuples.max(tuples);
        }
        if max_pixels == 0 {
            return;
        }
        self.ensure_capacity(max_tuples);
        self.ensure_pixel_capacity(max_pixels);
        self.ensure_staging_capacity(max_pixels);
        self.ensure_params_buffers();
        self.ensure_reduce_params_buffers();
    }

    /// One step of the batch: queues at most one chunk of the picture at
    /// `state.next_item()` (preparing its scene first when it is a new picture or the
    /// turn was just resumed), then reads back the oldest queued chunk once the ring is full --
    /// possibly the last chunk of an earlier picture. Pictures that finish are reported in
    /// `events`, in input order.
    ///
    /// `scratches[i]` must be a zeroed buffer of picture `i`'s pixel count by the time a
    /// step first works on picture `i` (see `GpuBackend`'s provisioning); a picture's
    /// samples are summed only into its own scratch.
    ///
    /// Cancellation mirrors the single-request path exactly: `cancel` is polled before
    /// each chunk is queued. A picture whose last chunk is already queued when `cancel`
    /// fires still completes (the single path never polls after its last dispatch); the
    /// first picture that has not queued everything is cancelled, along with all later
    /// ones, and its in-flight chunks are waited on but not summed.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::DeviceLost`] if this renderer is (or just became) poisoned, a
    /// readback failed, or the device was lost. The renderer is abandoned and every picture
    /// not yet reported is the caller's to decline. [`GpuFrameError::Declined`] if the device
    /// rejected the work with a validation or out-of-memory error: the renderer stays
    /// usable and every picture not yet reported is the caller's to decline. A per-picture
    /// refusal (unsupported material or environment, an empty plane list) is a
    /// [`BatchEvent::Declined`], not an error.
    pub(crate) fn batch_step<'a>(
        &mut self,
        requests: &[TurnRequest<'a>],
        scratches: &mut [Vec<Vec3>],
        state: &mut BatchState<'a>,
    ) -> Result<BatchStep, GpuFrameError> {
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        if self.turn_in_progress {
            self.abandon_in_flight();
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned: a previous turn unwound without completing".to_string(),
            ));
        }
        self.check_uncaptured_error()?;
        self.turn_in_progress = true;
        let result = self.batch_step_body(requests, scratches, state);
        self.turn_in_progress = false;
        if let Err(error) = &result {
            self.settle_after_error(error);
        }
        result
    }

    /// Drains whatever chunks are still in flight (summing them) so another request can take
    /// the renderer, reporting a picture that this completes. The batch-side twin of the
    /// final drain in [`Self::run_turn_chunks`].
    ///
    /// # Errors
    ///
    /// Same as [`Self::batch_step`].
    pub(crate) fn batch_yield(
        &mut self,
        scratches: &mut [Vec<Vec3>],
        state: &mut BatchState<'_>,
    ) -> Result<Vec<BatchEvent>, GpuFrameError> {
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        self.check_uncaptured_error()?;
        let mut step = BatchStep::default();
        self.drain_batch_pending(state, scratches, true, &mut step)?;
        state.setup = None;
        self.check_uncaptured_error()?;
        Ok(step.events)
    }

    /// Settles a picture that never reaches the GPU and reports whether it did.
    ///
    /// Decided before the cancel poll, as the single path does: it returns `Done` or `Declined`
    /// before its chunk loop polls `cancel`. The previous pictures' chunks are read back first
    /// so events stay in input order. A picture whose scratch buffer has the wrong length (or
    /// that no dispatch can hold) is declined like an unsupported one; summing into it would
    /// index out of bounds.
    fn settle_unqueued_picture<'a>(
        &mut self,
        request: &TurnRequest<'a>,
        scratches: &mut [Vec<Vec3>],
        state: &mut BatchState<'a>,
        step: &mut BatchStep,
    ) -> Result<bool, GpuFrameError> {
        let num_pixels = request.scene.width as usize * request.scene.height as usize;
        let trivial = request.spp == 0 || num_pixels == 0;
        let unusable = !trivial
            && (!request.scene.material.gpu_supported()
                || validate_turn_request(
                    request,
                    scratches.get(state.next_item).map_or(0, Vec::len),
                )
                .is_err());
        if !(trivial || unusable) {
            return Ok(false);
        }
        if !state.pending.is_empty() {
            self.drain_batch_pending(state, scratches, true, step)?;
            self.check_uncaptured_error()?;
            return Ok(true);
        }
        step.events.push(if trivial {
            BatchEvent::Done(state.next_item)
        } else {
            BatchEvent::Declined(state.next_item)
        });
        state.next_item += 1;
        state.cursor = ChunkCursor::default();
        Ok(true)
    }

    /// The body of [`Self::batch_step`], split out so its poisoning bookkeeping wraps
    /// every early return.
    fn batch_step_body<'a>(
        &mut self,
        requests: &[TurnRequest<'a>],
        scratches: &mut [Vec<Vec3>],
        state: &mut BatchState<'a>,
    ) -> Result<BatchStep, GpuFrameError> {
        let mut step = BatchStep::default();
        if state.finished {
            return Ok(step);
        }

        // Nothing left to queue: read back the tail and close the batch.
        let Some(request) = requests.get(state.next_item) else {
            self.drain_batch_pending(state, scratches, true, &mut step)?;
            state.finished = true;
            self.check_uncaptured_error()?;
            return Ok(step);
        };
        if self.settle_unqueued_picture(request, scratches, state, &mut step)? {
            return Ok(step);
        }

        // The single path's per-chunk cancel poll.
        if request
            .cancel
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            self.cancel_batch(scratches, state, &mut step)?;
            return Ok(step);
        }

        // A pipeline-kind change from another thread would invalidate the sizing from
        // `batch_reserve`, so re-size with nothing in flight.
        if self.pipeline_kind != state.sized_for {
            self.drain_batch_pending(state, scratches, true, &mut step)?;
            state.setup = None;
            self.batch_reserve(requests);
            state.sized_for = self.pipeline_kind;
        }

        // New picture, or this turn was just resumed: (re)upload its scene.
        if !self.ensure_batch_setup(request, state, scratches, &mut step)? {
            return Ok(step);
        }

        // Queue this picture's next chunk, THEN read back the oldest one once the ring is full.
        self.dispatch_batch_chunk(request, scratches, state, &mut step)?;
        self.check_uncaptured_error()?;
        Ok(step)
    }

    /// Ends the batch at a cancelled picture: waits on every queued chunk and reports the
    /// picture and all later ones as cancelled.
    ///
    /// A queued chunk of an earlier picture belongs to a picture that finished dispatching, so it
    /// is summed; a queued chunk of the current picture is waited on and dropped.
    fn cancel_batch(
        &mut self,
        scratches: &mut [Vec<Vec3>],
        state: &mut BatchState<'_>,
        step: &mut BatchStep,
    ) -> Result<(), GpuFrameError> {
        let current = state.next_item;
        while let Some(pending) = state.pending.pop_front() {
            let keep = pending.item != current;
            self.drain_one(pending, scratches, keep, step)?;
        }
        step.events.push(BatchEvent::Cancelled(current));
        state.finished = true;
        self.check_uncaptured_error()
    }

    /// Queues the next chunk of the picture at `state.next_item` (its setup is in place) and,
    /// once `R` chunks are queued, reads back the oldest.
    fn dispatch_batch_chunk<'a>(
        &mut self,
        request: &TurnRequest<'a>,
        scratches: &mut [Vec<Vec3>],
        state: &mut BatchState<'a>,
        step: &mut BatchStep,
    ) -> Result<(), GpuFrameError> {
        let num_pixels = request.scene.width as usize * request.scene.height as usize;
        let Some(setup) = state.setup.as_ref() else {
            return Err(GpuFrameError::InvalidRequest(
                "the batch picture has no setup".to_string(),
            ));
        };
        let first_pixel = state.cursor.first_pixel;
        let chunk_pixels = Self::next_chunk_pixels(
            self.ns_per_tuple_ema,
            self.growth_limited_pixels(request.spp, setup.byte_budget_pixels),
            request.spp,
            num_pixels,
        );
        let pixels_this_chunk = chunk_pixels.min(num_pixels - first_pixel);
        self.ensure_chunk_engine(&setup.state, pixels_this_chunk);
        let Some(frame_buffers) = self.scene_buffers.as_ref() else {
            return Err(GpuFrameError::InvalidRequest(
                "the batch picture has no scene buffers".to_string(),
            ));
        };
        let chunk = self.dispatch_chunk(
            &setup.state,
            frame_buffers,
            first_pixel,
            pixels_this_chunk,
            state.global_chunk,
        )?;
        let next_first_pixel = first_pixel + pixels_this_chunk;
        let last_of_item = next_first_pixel >= num_pixels;
        state.pending.push_back(BatchPending {
            chunk,
            item: state.next_item,
            spp: request.spp,
            last_of_item,
        });
        step.dispatched = true;
        state.global_chunk += 1;
        if last_of_item {
            state.next_item += 1;
            state.cursor = ChunkCursor::default();
            state.setup = None;
        } else {
            state.cursor.first_pixel = next_first_pixel;
            state.cursor.chunk_index += 1;
        }
        while state.pending.len() >= self.ring {
            let Some(oldest) = state.pending.pop_front() else {
                break;
            };
            self.drain_one(oldest, scratches, true, step)?;
        }
        Ok(())
    }

    /// Uploads the scene of the picture at `state.next_item` unless that is already done
    /// (a new picture, or a turn that was just resumed).
    ///
    /// `Ok(false)` when the GPU declined the picture: it is reported as `Declined`, the batch
    /// moves on to the next picture, and `step` is complete.
    fn ensure_batch_setup<'a>(
        &mut self,
        request: &TurnRequest<'a>,
        state: &mut BatchState<'a>,
        scratches: &mut [Vec<Vec3>],
        step: &mut BatchStep,
    ) -> Result<bool, GpuFrameError> {
        if state
            .setup
            .as_ref()
            .is_some_and(|setup| setup.item == state.next_item)
        {
            return Ok(true);
        }
        match self.prepare_turn(request) {
            Ok(TurnSetup {
                state: chunk_state,
                frame_buffers,
                byte_budget_pixels,
            }) => {
                self.scene_buffers = Some(frame_buffers);
                state.setup = Some(BatchSetup {
                    item: state.next_item,
                    state: chunk_state,
                    byte_budget_pixels,
                });
                Ok(true)
            }
            Err(GpuFrameError::DeviceLost(why)) => Err(GpuFrameError::DeviceLost(why)),
            Err(error) => {
                tracing::debug!("GPU declined a batch picture, using CPU tracer: {error}");
                self.drain_batch_pending(state, scratches, true, step)?;
                step.events.push(BatchEvent::Declined(state.next_item));
                state.next_item += 1;
                state.cursor = ChunkCursor::default();
                state.setup = None;
                self.check_uncaptured_error()?;
                Ok(false)
            }
        }
    }

    /// Reads back every queued chunk, oldest first. `sum: false` waits for them but throws their
    /// samples away.
    fn drain_batch_pending(
        &mut self,
        state: &mut BatchState<'_>,
        scratches: &mut [Vec<Vec3>],
        sum: bool,
        step: &mut BatchStep,
    ) -> Result<(), GpuFrameError> {
        while let Some(pending) = state.pending.pop_front() {
            self.drain_one(pending, scratches, sum, step)?;
        }
        Ok(())
    }

    /// Reads back one chunk into its own picture's scratch, reporting the picture as
    /// `Done` when that was its last chunk. A failed readback abandons the renderer (its
    /// staging slots are stuck mapped), exactly like the single path.
    fn drain_one(
        &mut self,
        pending: BatchPending,
        scratches: &mut [Vec<Vec3>],
        sum: bool,
        step: &mut BatchStep,
    ) -> Result<(), GpuFrameError> {
        let BatchPending {
            chunk,
            item,
            spp,
            last_of_item,
        } = pending;
        let accum = sum.then(|| scratches[item].as_mut_slice());
        if let Err(error) = self.drain_pending_chunk(&chunk, spp, accum) {
            self.settle_after_error(&error);
            return Err(error);
        }
        if sum && last_of_item {
            step.events.push(BatchEvent::Done(item));
        }
        Ok(())
    }
}
