//! The GPU side of a stream: the feeder's [`Stepper`] over the backend's shared renderer, and
//! the thread entry.
//!
//! The stepper takes the same turnstile turns as every other request, locks the renderer mutex per
//! call (so the outcome sink never runs under it), and turns each renderer error into the
//! [`Fault`] the feeder acts on. Errors go through `GpuBackend::note_error`, so a lost device
//! marks the backend lost and starts its recovery cool-down exactly as a failed batch does.

use std::sync::{Arc, Mutex, atomic::Ordering, mpsc::Receiver};

use glam::Vec3;

use super::{
    Admitted, OutcomeSender, StreamItem, StreamShared,
    feeder::{Fault, RingNeed, Stepper, run_stream, sweep_queue},
};
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::{
        gpu::{
            GpuFrameError, GpuFrameRenderer,
            frame::{ChunkCursor, PendingChunk, PictureGeneration, StreamBound, TimingKeyMode},
        },
        gpu_backend::{GpuBackend, backend::error_reason, turnstile::TurnstileTurn},
    },
};

/// What the thread entry needs besides the channels.
#[derive(Clone, Copy)]
pub(super) struct StreamParams {
    pub(super) ring: u8,
    pub(super) timing: TimingKeyMode,
    pub(super) hint: Option<(u32, u32, u32)>,
}

/// Runs a stream's feeder on the calling (feeder) thread until the stream ends.
pub(super) fn run(
    backend: &Arc<GpuBackend>,
    params: StreamParams,
    rx: Receiver<Admitted>,
    tx: OutcomeSender,
    shared: Arc<StreamShared>,
) {
    let Some(mutex) = backend.renderer.as_ref() else {
        sweep_queue(&rx, Some(&tx), &shared, true);
        return;
    };
    let stepper = GpuStepper::new(backend, mutex, params);
    if let Some(message) = run_stream(stepper, params.hint, rx, tx, shared) {
        backend.mark_lost(format!("the GPU stream feeder panicked: {message}"));
    }
}

/// The feeder's view of the renderer: one turnstile turn at a time, one locked call at a time.
pub(super) struct GpuStepper<'b> {
    backend: &'b GpuBackend,
    mutex: &'b Mutex<GpuFrameRenderer>,
    ring: u8,
    timing: TimingKeyMode,
    ticket: u64,
    turn: Option<TurnstileTurn<'b>>,
    revision: u64,
    turn_generation: Option<PictureGeneration>,
    picture_generation: Option<PictureGeneration>,
}

impl<'b> GpuStepper<'b> {
    pub(super) const fn new(
        backend: &'b GpuBackend,
        mutex: &'b Mutex<GpuFrameRenderer>,
        params: StreamParams,
    ) -> Self {
        Self {
            backend,
            mutex,
            ring: params.ring,
            timing: params.timing,
            ticket: 0,
            turn: None,
            revision: 0,
            turn_generation: None,
            picture_generation: None,
        }
    }

    /// Runs `call` on the locked renderer. A poisoned mutex marks the backend lost.
    fn with_renderer<T>(
        &self,
        call: impl FnOnce(&mut GpuFrameRenderer) -> Result<T, GpuFrameError>,
    ) -> Result<T, Fault> {
        let Some(mut renderer) = self.backend.lock_renderer(self.mutex) else {
            return Err(Fault::Lost("the GPU renderer was poisoned".to_string()));
        };
        let result = call(&mut renderer);
        drop(renderer);
        result.map_err(|error| self.fault_of(error))
    }

    fn with_generation<T>(
        &self,
        call: impl FnOnce(&mut GpuFrameRenderer) -> Result<T, GpuFrameError>,
    ) -> Result<T, Fault> {
        let generation = self
            .picture_generation
            .as_ref()
            .or(self.turn_generation.as_ref());
        self.with_renderer(|renderer| match generation {
            Some(generation) => renderer.with_picture_generation(generation, call),
            None => call(renderer),
        })
    }

    /// The feeder's reading of `error`, which is also logged and recorded on the backend.
    fn fault_of(&self, error: GpuFrameError) -> Fault {
        let fault = match &error {
            GpuFrameError::DeviceLost(why) => Fault::Lost(why.clone()),
            GpuFrameError::Declined(_) => Fault::Rejected(error_reason(&error)),
            other => Fault::Picture(error_reason(other)),
        };
        self.backend.note_error(error);
        fault
    }

    /// Applies the stream's ring depth and timing mode to the renderer, which another stream or a
    /// recovery may have changed while this stream did not hold the turn.
    fn configure(&mut self) -> Result<(), Fault> {
        let (ring, timing) = (self.ring, self.timing);
        self.revision = self.backend.pipeline_revision.load(Ordering::Acquire);
        let generation = self.with_renderer(|renderer| {
            if renderer.ring() != usize::from(ring) {
                renderer.set_ring(ring);
            }
            renderer.set_timing_mode(timing);
            Ok(renderer.picture_generation(None))
        })?;
        self.turn_generation = Some(generation);
        Ok(())
    }
}

impl Stepper for GpuStepper<'_> {
    type Chunk = PendingChunk;
    type Cursor = ChunkCursor;
    type Bound<'p> = StreamBound<'p>;

    fn ring(&self) -> usize {
        usize::from(self.ring)
    }

    fn admit(&mut self, item: &StreamItem) -> Result<(), Fault> {
        let generation = self.with_generation(|renderer| {
            renderer.preflight_prepared(&item.picture, item.samples)?;
            Ok(renderer.picture_generation(item.picture.estimator()))
        })?;
        self.picture_generation = Some(generation);
        Ok(())
    }

    fn scratch(&self, len: usize) -> Result<Vec<Vec3>, Fault> {
        let mut buffer = Vec::new();
        crate::renderer::gpu_backend::resize_budgeted_sums(&mut buffer, len)
            .map_err(Fault::Picture)?;
        Ok(buffer)
    }

    fn end_picture(&mut self) {
        self.picture_generation = None;
    }

    fn acquire(&mut self) -> Result<(), Fault> {
        if self.turn.is_some() {
            return Ok(());
        }
        let backend = self.backend;
        self.ticket = backend.turnstile.take_ticket();
        let turn = backend.turnstile.wait_for_turn(self.ticket);
        // Re-checked after waiting: the turn ahead may have lost the device.
        if backend.lost.load(Ordering::Acquire) {
            return Err(Fault::Lost(
                backend
                    .last_lost_reason()
                    .unwrap_or_else(|| "the GPU device was lost".to_string()),
            ));
        }
        self.turn = Some(turn);
        self.configure()
    }

    fn release(&mut self) {
        self.turn_generation = None;
        self.turn = None;
    }

    fn configuration_changed(&self) -> bool {
        self.turn.is_some()
            && self.revision != self.backend.pipeline_revision.load(Ordering::Acquire)
    }

    fn yield_wanted(&self) -> bool {
        self.turn.is_some() && self.backend.turnstile.has_waiters_behind(self.ticket)
    }

    fn ring_check(&mut self, pixels: usize, spp: u32) -> Result<Option<RingNeed>, Fault> {
        self.with_generation(|renderer| {
            Ok(renderer
                .ring_need(pixels, spp)
                .filter(|&(max_pixels, max_tuples)| !renderer.ring_holds(max_pixels, max_tuples)))
        })
    }

    fn grow_ring(&mut self, need: RingNeed) -> Result<(), Fault> {
        self.with_generation(|renderer| {
            renderer.grow_ring(need.0, need.1, 0);
            Ok(())
        })
    }

    fn with_bound<R>(
        &mut self,
        item: &StreamItem,
        f: impl for<'p> FnOnce(&mut Self, &mut StreamBound<'p>) -> R,
    ) -> Result<R, Fault> {
        let mut bound = self.with_generation(|renderer| {
            if let Some((pixels, tuples)) =
                renderer.ring_need(item.picture.num_pixels(), item.samples)
                && !renderer.ring_holds(pixels, tuples)
            {
                // Initial bindings have passed the feeder's ring barrier. Re-entry is drained.
                renderer.grow_ring(pixels, tuples, 0);
            }
            let mut bound = renderer.stream_bind(&item.picture, item.first_sample, item.samples)?;
            bound.retain_generation();
            Ok(bound)
        })?;
        Ok(f(self, &mut bound))
    }

    fn dispatch(
        &mut self,
        bound: &mut StreamBound<'_>,
        cursor: &mut ChunkCursor,
        global_chunk: usize,
    ) -> Result<(PendingChunk, bool), Fault> {
        self.with_generation(|renderer| renderer.stream_dispatch(bound, cursor, global_chunk))
            .map_err(Fault::or_reject)
    }

    fn drain(
        &mut self,
        chunk: &PendingChunk,
        spp: u32,
        accum: Option<&mut [Vec3]>,
    ) -> Result<FrameSolveReport, Fault> {
        self.with_renderer(|renderer| renderer.stream_drain(chunk, spp, accum))
            .map_err(Fault::or_reject)
    }
}
