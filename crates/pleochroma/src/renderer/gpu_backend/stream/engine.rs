//! The GPU side of a stream: the feeder's [`Stepper`] over the backend's shared renderer, and
//! the thread entry.
//!
//! The stepper takes the same turnstile turns as every other request, locks the renderer mutex per
//! call (so the outcome sink never runs under it), and turns each renderer error into the
//! [`Fault`] the feeder acts on. Errors go through `GpuBackend::note_error`, so a lost device
//! marks the backend lost and starts its recovery cool-down exactly as a failed batch does.

use std::sync::{
    Arc, Mutex,
    atomic::Ordering,
    mpsc::{Receiver, Sender},
};

use glam::Vec3;

use super::{
    StreamItem, StreamOutcome, StreamShared,
    feeder::{Fault, RingNeed, Stepper, run_stream, sweep_queue},
};
use crate::renderer::{
    gpu::{
        GpuFrameError, GpuFrameRenderer,
        frame::{ChunkCursor, PendingChunk, StreamBound, TimingKeyMode},
    },
    gpu_backend::{GpuBackend, backend::error_reason, turnstile::TurnstileTurn},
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
    rx: Receiver<StreamItem>,
    tx: Sender<StreamOutcome>,
    shared: Arc<StreamShared>,
) {
    let Some(mutex) = backend.renderer.as_ref() else {
        sweep_queue(&rx, &tx, &shared, true);
        return;
    };
    let stepper = GpuStepper {
        backend,
        mutex,
        ring: params.ring,
        timing: params.timing,
        ticket: 0,
        turn: None,
    };
    if let Some(message) = run_stream(stepper, params.hint, rx, tx, shared) {
        backend.mark_lost(format!("the GPU stream feeder panicked: {message}"));
    }
}

/// The feeder's view of the renderer: one turnstile turn at a time, one locked call at a time.
struct GpuStepper<'b> {
    backend: &'b GpuBackend,
    mutex: &'b Mutex<GpuFrameRenderer>,
    ring: u8,
    timing: TimingKeyMode,
    ticket: u64,
    turn: Option<TurnstileTurn<'b>>,
}

impl GpuStepper<'_> {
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
    fn configure(&self) -> Result<(), Fault> {
        let (ring, timing) = (self.ring, self.timing);
        self.with_renderer(|renderer| {
            if renderer.ring() != usize::from(ring) {
                renderer.set_ring(ring);
            }
            renderer.set_timing_mode(timing);
            Ok(())
        })
    }
}

impl Stepper for GpuStepper<'_> {
    type Chunk = PendingChunk;
    type Cursor = ChunkCursor;
    type Bound<'p> = StreamBound<'p>;

    fn ring(&self) -> usize {
        usize::from(self.ring)
    }

    fn scratch(&self, len: usize) -> Vec<Vec3> {
        self.backend.take_scratch(len)
    }

    fn recycle(&self, buffer: Vec<Vec3>) {
        self.backend.return_scratch(buffer);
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
        self.turn = None;
    }

    fn yield_wanted(&self) -> bool {
        self.turn.is_some() && self.backend.turnstile.has_waiters_behind(self.ticket)
    }

    fn ring_check(&mut self, pixels: usize, spp: u32) -> Result<Option<RingNeed>, Fault> {
        self.with_renderer(|renderer| {
            Ok(renderer
                .ring_need(pixels, spp)
                .filter(|&(max_pixels, max_tuples)| !renderer.ring_holds(max_pixels, max_tuples)))
        })
    }

    fn grow_ring(&mut self, need: RingNeed) -> Result<(), Fault> {
        self.with_renderer(|renderer| {
            renderer.grow_ring(need.0, need.1, 0);
            Ok(())
        })
    }

    fn with_bound<R>(
        &mut self,
        item: &StreamItem,
        f: impl for<'p> FnOnce(&mut Self, &mut StreamBound<'p>) -> R,
    ) -> Result<R, Fault> {
        let scene = item.picture.scene();
        let mut bound = self.with_renderer(|renderer| {
            renderer.stream_bind(&item.picture, &scene, item.first_sample, item.samples)
        })?;
        Ok(f(self, &mut bound))
    }

    fn dispatch(
        &mut self,
        bound: &mut StreamBound<'_>,
        cursor: &mut ChunkCursor,
        global_chunk: usize,
    ) -> Result<(PendingChunk, bool), Fault> {
        self.with_renderer(|renderer| renderer.stream_dispatch(bound, cursor, global_chunk))
            .map_err(Fault::or_reject)
    }

    fn drain(
        &mut self,
        chunk: &PendingChunk,
        spp: u32,
        accum: Option<&mut [Vec3]>,
    ) -> Result<(), Fault> {
        self.with_renderer(|renderer| renderer.stream_drain(chunk, spp, accum))
            .map_err(Fault::or_reject)
    }
}
