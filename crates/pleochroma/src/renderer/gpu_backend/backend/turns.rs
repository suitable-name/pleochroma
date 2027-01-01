//! The turn loops of [`GpuBackend`]: one request ([`GpuBackend::run_turns`]) or one batch
//! ([`GpuBackend::run_batch`]) driven through the FIFO turnstile.

mod pass_scope;

use std::sync::{Mutex, atomic::Ordering};

use glam::Vec3;

use super::{
    DECLINE_DEVICE_LOST, DECLINE_REJECTED, GpuBackend, batch_output::BatchOutput, error_reason,
};
use pass_scope::PassTimingScope;

use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::{
        gpu::{
            GpuFrameError, GpuFrameRenderer,
            frame::{BatchState, ChunkCursor, ChunkTurnOutcome, TurnRequest},
            timing::{self, TurnSlot},
        },
        gpu_backend::{GpuAccumulate, turnstile::CHUNKS_PER_TURN},
    },
};

/// Test seam: how [`GpuBackend::end_after_turn`] ends a turn that did its work.
#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(in crate::renderer::gpu_backend) enum TurnEnd {
    /// The request is cancelled.
    Cancel,
    /// The device rejects the request; the renderer stays in use.
    Decline,
}

impl GpuBackend {
    /// The outcome of a turn, replaced if a test armed [`Self::end_after_turn`].
    #[cfg(test)]
    pub(super) fn armed_turn_end(
        &self,
        outcome: Result<ChunkTurnOutcome, GpuFrameError>,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        let mut armed = self
            .end_after_turn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((turns_to_pass, _)) = armed.as_mut()
            && *turns_to_pass > 0
        {
            *turns_to_pass -= 1;
            return outcome;
        }
        let end = armed.take().map(|(_, end)| end);
        drop(armed);
        match end {
            None => outcome,
            Some(TurnEnd::Cancel) => Ok(ChunkTurnOutcome::Cancelled),
            Some(TurnEnd::Decline) => {
                Err(GpuFrameError::Declined("injected (test seam)".to_string()))
            }
        }
    }

    /// Runs `request` turn by turn, summing into `scratch` (never the caller's buffer --
    /// see [`Self::try_accumulate_cancellable`]), until it completes, is cancelled or
    /// declines. `scratch` holds partial sums after any outcome but `Done`; the caller
    /// discards it.
    ///
    /// Every turn's losses to failed crystal boundary solves leave the renderer with the turn,
    /// while its lock is held, and are merged into `lost`, the report of this request alone. So
    /// no request leaves anything in the renderer, whatever its outcome; the caller hands `lost`
    /// out with the sums on `Done` and drops it otherwise.
    pub(super) fn run_turns(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        request: &TurnRequest<'_>,
        scratch: &mut [Vec3],
        lost: &mut FrameSolveReport,
        pass: Option<&timing::PassTiming>,
    ) -> GpuAccumulate {
        let mut cursor = ChunkCursor::default();
        let mut generation = None;
        #[cfg(test)]
        let mut turns_started = 0_usize;

        loop {
            // Admission is FIFO across every caller sharing this GpuBackend: a ticket is
            // taken here, at the moment this turn is ready to start, so a request that
            // rejoins the queue after finishing a turn goes to the BACK of it -- see
            // Turnstile's own doc comment.
            let mut wait_mark = timing::Mark::now();
            let ticket = self.turnstile.take_ticket();
            let _turn = self.turnstile.wait_for_turn(ticket);

            // Re-checked after waiting: the turn ahead may have lost the device (the
            // `Err(DeviceLost)` arm below sets `self.lost`). Checked before `mutex.lock()`,
            // so this waiter declines instead of submitting into a lost renderer.
            if self.lost.load(Ordering::Acquire) {
                return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
            }

            // A poisoned mutex is never recovered with `PoisonError::into_inner`: the
            // renderer's state after a panic is unknown. It is treated as `DeviceLost`
            // instead: decline until `try_recover` replaces the renderer.
            let Some(mut renderer) = self.lock_renderer(mutex) else {
                return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
            };
            wait_mark.lap_turn(pass, TurnSlot::TurnstileWait);
            if let Some(limits) = self.configured_limits() {
                renderer.set_chunk_budget_bytes(limits.chunk_budget_bytes);
            }
            let generation =
                generation.get_or_insert_with(|| renderer.picture_generation(request.estimator));
            // The renderer books this turn's probes to this request, and to nothing else once the
            // scope ends, also when the turn unwinds.
            let outcome = {
                let mut scope = PassTimingScope::begin(&mut renderer, pass);
                scope.with_picture_generation(generation, |renderer| {
                    renderer.accumulate_turn(request, scratch, &mut cursor)
                })
            };
            lost.merge(renderer.take_solve_report());
            // Released before `_turn` ends, so a woken waiter never contends for a guard this
            // turn has finished with.
            drop(renderer);
            #[cfg(test)]
            let outcome = {
                turns_started += 1;
                let outcome = self.armed_turn_end(outcome);
                self.injected_failure(turns_started).map_or(outcome, Err)
            };

            match outcome {
                Ok(ChunkTurnOutcome::Done) => return GpuAccumulate::Done,
                Ok(ChunkTurnOutcome::Cancelled) => return GpuAccumulate::Cancelled,
                // This turn's chunk budget is spent but pixels remain. `_turn` drops at the
                // bottom of this loop body, so the next waiter in FIFO order (this request
                // included, at the back) takes the next admission.
                Ok(ChunkTurnOutcome::MoreWork) => {}
                Err(GpuFrameError::DeviceLost(why)) => {
                    tracing::warn!(
                        "GPU device lost ({why}), disabling the GPU backend until a fresh \
                         device is acquired -- meanwhile every call falls back to the CPU \
                         tracer"
                    );
                    self.mark_lost(why);
                    return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
                }
                // A validation or out-of-memory error rejects this request only: the device
                // and the renderer stay in use, so no loss is recorded.
                Err(GpuFrameError::Declined(why)) => {
                    tracing::warn!(
                        "GPU rejected this request ({why}), using the CPU tracer for it; the \
                         GPU stays in use"
                    );
                    return GpuAccumulate::Declined(DECLINE_REJECTED);
                }
                Err(e) => {
                    // Not worth `warn`: an unsupported material or environment is a
                    // documented limit of the megakernel, not a malfunction, and the CPU
                    // path produces the image either way.
                    tracing::debug!("GPU declined this dispatch, using CPU tracer: {e}");
                    return GpuAccumulate::Declined(error_reason(&e));
                }
            }
        }
    }

    /// Drives the batch while a turn is held and runs ordered callbacks after the ring is drained
    /// and ownership has been returned to the scheduler.
    pub(super) fn run_batch(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        requests: &[TurnRequest<'_>],
        declines: Vec<Option<&'static str>>,
        output: &mut BatchOutput<'_, '_>,
    ) {
        let mut state = BatchState::new().with_preflight_declines(declines);
        #[cfg(test)]
        let mut steps_started = 0_usize;

        loop {
            let ticket = self.turnstile.take_ticket();
            let turn = self.turnstile.wait_for_turn(ticket);
            if self.lost.load(Ordering::Acquire) {
                drop(turn);
                output.finish_rest(self, GpuAccumulate::Declined(DECLINE_DEVICE_LOST));
                return;
            }
            state.begin_turn();

            let mut chunks = 0;
            let mut events = Vec::new();
            let result = loop {
                let Some(mut renderer) = self.lock_renderer(mutex) else {
                    break Err(DECLINE_DEVICE_LOST);
                };
                if !self.provision_scratch(&mut renderer, requests, &mut state, output) {
                    break self.drain_batch_turn(renderer, &mut state, output, &mut events);
                }
                let result = renderer.batch_step(requests, &mut output.scratches, &mut state);
                #[cfg(test)]
                let result = {
                    steps_started += 1;
                    self.injected_failure(steps_started).map_or(result, Err)
                };
                let step = match result {
                    Ok(step) => step,
                    Err(error) => {
                        drop(renderer);
                        break Err(self.note_error(error));
                    }
                };
                events.extend(step.events);
                if state.is_finished() {
                    break Ok(());
                }
                chunks += usize::from(step.dispatched);
                let fair_yield =
                    chunks >= CHUNKS_PER_TURN && self.turnstile.has_waiters_behind(ticket);
                if events.is_empty() && !fair_yield {
                    if chunks >= CHUNKS_PER_TURN {
                        chunks = 0;
                    }
                    continue;
                }
                break self.drain_batch_turn(renderer, &mut state, output, &mut events);
            };

            drop(turn);
            for event in events {
                output.deliver(self, event);
            }
            if let Err(reason) = result {
                output.finish_rest(self, GpuAccumulate::Declined(reason));
                return;
            }
            if output.callback_panic.is_some() {
                output.finish_rest(self, GpuAccumulate::Cancelled);
                return;
            }
            if state.is_finished() {
                return;
            }
        }
    }

    fn drain_batch_turn(
        &self,
        mut renderer: std::sync::MutexGuard<'_, GpuFrameRenderer>,
        state: &mut BatchState<'_>,
        output: &mut BatchOutput<'_, '_>,
        events: &mut Vec<crate::renderer::gpu::frame::BatchEvent>,
    ) -> Result<(), &'static str> {
        let drained = renderer.batch_yield(&mut output.scratches, state);
        drop(renderer);
        events.extend(drained.map_err(|error| self.note_error(error))?);
        Ok(())
    }

    /// Returns false when completed pictures must transfer their scratch ownership first.
    fn provision_scratch(
        &self,
        renderer: &mut GpuFrameRenderer,
        requests: &[TurnRequest<'_>],
        state: &mut BatchState<'_>,
        output: &mut BatchOutput<'_, '_>,
    ) -> bool {
        use crate::renderer::gpu_backend::MAX_PICTURE_ACCUM_BYTES;

        let index = state.next_item();
        let Some(request) = requests.get(index) else {
            return true;
        };
        if request.spp == 0
            || state.preflight_decline(index).is_some()
            || !output.scratches[index].is_empty()
        {
            return true;
        }
        let pixels = match renderer.batch_scratch_pixels(request, state) {
            Ok(pixels) => pixels,
            Err(error) => {
                state.record_preflight_decline(index, error_reason(&error));
                return true;
            }
        };
        let Some(bytes) = pixels
            .checked_mul(size_of::<Vec3>())
            .filter(|&bytes| bytes <= MAX_PICTURE_ACCUM_BYTES)
        else {
            state.record_preflight_decline(
                index,
                "The picture exceeds the GPU batch accumulation budget",
            );
            return true;
        };
        if bytes > MAX_PICTURE_ACCUM_BYTES - output.scratch_bytes {
            return false;
        }
        if pixels > 0 {
            match self.take_exact_scratch(pixels) {
                Ok(scratch) => {
                    output.scratch_bytes += scratch.capacity() * size_of::<Vec3>();
                    output.scratches[index] = scratch;
                }
                Err(reason) => state.record_preflight_decline(index, reason),
            }
        }
        true
    }
}
