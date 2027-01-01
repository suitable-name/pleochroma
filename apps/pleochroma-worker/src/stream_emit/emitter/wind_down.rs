//! How a request's producer thread is brought to a stop: the heartbeating wait after a
//! cancel, a close or a stall, the stall failure itself, and the final join-or-detach.

use super::{EMITTER_POLL, emit::emit_progress_heartbeat, stall::now};
use crate::stream_emit::tracer::SharedState;
use pleochroma_net::messages::{ErrorMsg, RenderRequest, error_codes};
use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// The heartbeat pacing state [`wait_for_tracer_until`] shares with its caller: the longest gap
/// between two heartbeats, when the last event went out, and the count of events written.
pub(super) struct HeartbeatPace<'a> {
    /// The longest gap between two heartbeats while waiting.
    pub(super) bound: Duration,
    pub(super) last_emit: &'a mut Instant,
    pub(super) emission_count: &'a mut u32,
}

/// The longest gap between two heartbeats while the loop waits for its producer to stop: the
/// request's `cadence`, but never more than [`crate::stream_emit::HEARTBEAT_INTERVAL`].
pub(super) fn heartbeat_bound(cadence: Duration) -> Duration {
    cadence.min(crate::stream_emit::HEARTBEAT_INTERVAL)
}

/// Fails a stalled request: raises `cancel`, gives the producer a short, bounded
/// (`window / 4`) chance to stop while still heartbeating, and builds the
/// `PRODUCER_STALLED` error the caller returns as `StreamOutcome::Failed`.
///
/// Deliberately does NOT mark the request cancelled, so no `DONE { cancelled: true }` is
/// written: the request did not end because the client asked, it ended because the
/// server gave up on it.
pub(super) fn fail_stalled<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    cancel: &AtomicBool,
    progress_rx: &mpsc::Receiver<()>,
    window: Duration,
    pace: &mut HeartbeatPace<'_>,
) -> ErrorMsg {
    let samples_done = crate::blocks::lock::lock(state).samples_done;
    tracing::warn!(
        request_id = request.request_id,
        samples_done,
        ?window,
        "render lane made no progress; failing the request"
    );
    cancel.store(true, Ordering::Relaxed);
    let give_up = now() + window / 4;
    wait_for_tracer_until(stream, request, state, progress_rx, pace, Some(give_up));
    ErrorMsg {
        code: error_codes::PRODUCER_STALLED,
        message: format!(
            "the render lane made no progress for {window:.1?} (after {samples_done} samples); \
             the request was abandoned"
        ),
        request_id: Some(request.request_id),
    }
}

/// Ends the producer thread of a finished loop: joins it when it has set `finished` (within
/// `bound` of waiting for it, when there is one), otherwise detaches it.
///
/// A producer that never returns (a wedged dispatch) must not pin the connection thread and its
/// limiter slot: joining it would block for ever, and with it the `ERROR` or `DONE` still to be
/// written. A detached producer exits on its own once its dispatch returns (`cancel` is
/// raised), and every permit/turnstile guard it holds is released by RAII then. `bound` is
/// `None` for a request without a stall window (a coordinator job, whose producer honours
/// `cancel`): that one is joined as before.
pub(super) fn settle_producer(
    handle: std::thread::JoinHandle<()>,
    state: &Arc<Mutex<SharedState>>,
    progress_rx: &mpsc::Receiver<()>,
    bound: Option<Duration>,
) {
    let is_finished = || crate::blocks::lock::lock(state).finished;
    let Some(bound) = bound else {
        let _ = handle.join();
        return;
    };
    let give_up = now() + bound;
    while !is_finished() && now() < give_up {
        let _ = progress_rx.recv_timeout(EMITTER_POLL);
    }
    if is_finished() {
        let _ = handle.join();
    } else {
        tracing::warn!("the render producer did not stop in time; it is detached");
        drop(handle);
    }
}

/// Waits for the tracer thread to signal it has stopped (`state.finished`), sending a
/// bare `StreamEvent::Progress` heartbeat at `heartbeat_bound` in the meantime -- see
/// `run_stream`'s doc comment for the liveness gap this closes.
///
/// `heartbeat_bound` is what [`heartbeat_bound`] gives for the cadence in production, computed by
/// `LoopState` each time it starts a wind-down (a cancel, a close or a stall); the tests
/// inject a short bound instead of waiting on the real interval. Capping at
/// `HEARTBEAT_INTERVAL` keeps this wind-down heartbeat from going quiet longer than the
/// client's liveness deadline even when `cadence` is wider than that deadline.
///
/// Polls `state.finished` via the same `progress_rx` channel the main loop uses, rather
/// than time-bounding `tracer_handle.join()` itself (`JoinHandle` has no
/// join-with-timeout).
///
/// Never sends `FRAME`/`PREVIEW`: that state is about to be discarded wholesale once the
/// request is confirmed cancelled, so sending either would be wasted bytes.
///
/// Best-effort: a heartbeat write failing here just stops this loop early -- the
/// connection is already ending, and a failed write means it's also transport-dead,
/// which `write_cancelled_done` will hit again and report.
///
/// This is the form without a deadline, kept for the heartbeat tests; the loop itself calls
/// [`wait_for_tracer_until`] with the request's stall window.
#[cfg(test)]
pub(in crate::stream_emit) fn wait_for_tracer_to_stop<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    progress_rx: &mpsc::Receiver<()>,
    heartbeat_bound: Duration,
    last_emit: &mut Instant,
    emission_count: &mut u32,
) {
    let mut pace = HeartbeatPace {
        bound: heartbeat_bound,
        last_emit,
        emission_count,
    };
    wait_for_tracer_until(stream, request, state, progress_rx, &mut pace, None);
}

/// [`wait_for_tracer_to_stop`] with an optional deadline: with `give_up` set it stops
/// waiting (tracer or not) once that instant passes, so the stall watchdog can fail a
/// request whose tracer never notices `cancel` instead of waiting on it forever.
pub(super) fn wait_for_tracer_until<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    progress_rx: &mpsc::Receiver<()>,
    pace: &mut HeartbeatPace<'_>,
    give_up: Option<Instant>,
) {
    while !crate::blocks::lock::lock(state).finished {
        if give_up.is_some_and(|deadline| now() >= deadline) {
            break;
        }
        let _ = progress_rx.recv_timeout(EMITTER_POLL);
        if now().saturating_duration_since(*pace.last_emit) >= pace.bound {
            if emit_progress_heartbeat(stream, request, state, pace.emission_count).is_err() {
                break;
            }
            *pace.last_emit = now();
        }
    }
}
