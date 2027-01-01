//! The cadence emitter: [`run_stream`] owns the socket for the life of one
//! `RenderRequest`, interleaving cadence-paced `FRAME`/`PREVIEW`/`PROGRESS` writes (see
//! [`emit`]) with short-timeout polls (see [`polling`]) for an incoming `CANCEL` or
//! pipelined `RenderRequest`. [`accum`] holds the delta-coalescing buffer and running
//! total the emitter folds sub-batches into, and [`display`] a `DisplayOnly` request's
//! off-thread denoiser -- see `crate::serve`'s module docs for the full architecture.
//!
//! # `PROGRESS` is a liveness signal
//!
//! `StreamEvent::Progress` goes out on every cadence tick regardless of transfer mode or
//! whether new samples landed, and even while `run_stream` waits for a cancelled
//! request's tracer thread to stop. A client treats the absence of any `StreamEvent` for
//! more than a cadence or two as this worker having gone away.
//!
//! `cadence` alone isn't a safe upper bound on that gap: it's client-chosen with only a
//! floor enforced (`super::MIN_CADENCE_FLOOR_MS`). [`super::HEARTBEAT_INTERVAL`] is the
//! hard, cadence-independent ceiling this module additionally guarantees, closing the
//! gap where a wide-cadence 4K export could outrun a client's liveness deadline.

mod accum;
mod display;
mod emit;
mod final_image;
mod gate;
mod picture;
mod polling;
mod stall;
#[cfg(test)]
mod step_tests;
mod watch;
mod wind_down;

use super::{
    Output, ProducerSink, StreamOutcome, StreamSpec, TimeoutCache, TimeoutRead, TimeoutWrite,
    producer::fire_cancel_hook, tracer::SharedState,
};
use crate::{cli::ComputeMode, serve::ConnectionTimeouts};
use emit::rows_done_of;
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::messages::{
    Done, ErrorMsg, NetError, PayloadEncoding, RenderRequest, Stats, StreamEvent,
    adaptive::PeerLink,
};
use stall::StallWatch;
use std::{
    io::{Read, Write},
    ops::ControlFlow,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use watch::{SocketWatch, await_input};
use wind_down::{
    HeartbeatPace, fail_stalled, heartbeat_bound, settle_producer, wait_for_tracer_until,
};

// Crate-visible re-exports, so `stream_emit`'s tests can name these through `emitter`.
#[cfg(test)]
pub(in crate::stream_emit) use accum::reads_running_total;
pub(in crate::stream_emit) use accum::{EmitterAccum, PendingDelta};
#[cfg(test)]
pub(in crate::stream_emit) use emit::{Due, emit_tick};
pub(in crate::stream_emit) use emit::{
    Pacing, effective_cadence_ms, emit_final, emit_tick_or_heartbeat,
};
#[cfg(test)]
pub(in crate::stream_emit) use polling::{ClientPoll, poll_for_client_message};
use polling::{LoopFlags, poll_once};
pub use polling::{RawPoll, poll_raw_client_message};
#[cfg(test)]
pub(in crate::stream_emit) use stall::test_clock;
#[cfg(test)]
pub(in crate::stream_emit) use wind_down::wait_for_tracer_to_stop;

/// The longest the emitter sits in one timed socket poll, for a stream without a socket handle
/// (a test double; see [`TimeoutRead::readiness_socket`]) and for the wind-down waits, which
/// have no watcher. Independent of `TARGET_SUBBATCH` -- a poll interval, not a batch size.
const EMITTER_POLL: Duration = Duration::from_millis(20);

/// The shortest window of any poll, and the window of the read that follows a readiness report:
/// the loop only has the final write (or a tick that is due) left, or a message that is known
/// to be there, so it must not sit a whole [`EMITTER_POLL`] before doing it.
const FINISHED_POLL: Duration = Duration::from_millis(1);

/// How long one timed poll (the fallback of a stream without a socket) lets the socket wait:
/// [`FINISHED_POLL`] once the producer has `finished`, else [`EMITTER_POLL`] cut short at the
/// next tick or heartbeat that falls due inside it (and never below [`FINISHED_POLL`]).
fn poll_window(pacing: &Pacing, now: Instant, finished: bool) -> Duration {
    if finished {
        FINISHED_POLL
    } else {
        EMITTER_POLL.min(pacing.until_due(now)).max(FINISHED_POLL)
    }
}

/// Starts the request's socket watcher over `stream`, which wakes the loop through the
/// producer's own channel `wake` (see `watch`); `None` for a stream without a socket, which the
/// loop polls with a timeout instead.
///
/// The socket goes to blocking mode first, through `timeouts` (so its cache knows): the
/// connection layer may have left a short read timeout on it (an idle bound, a handshake bound),
/// and the watcher's `peek` shares the socket, so it would return at every timeout and spin
/// instead of parking.
fn start_watch<S: TimeoutRead>(
    stream: &mut S,
    timeouts: &mut TimeoutCache,
    wake: mpsc::Sender<()>,
) -> Option<SocketWatch> {
    let _ = timeouts.apply(stream, None);
    SocketWatch::start(stream, wake)
}

/// What [`spawn_producer`] hands back: the shared state, the cancel flag, the progress channel
/// and the producer thread.
type ProducerParts = (
    Arc<Mutex<SharedState>>,
    Arc<AtomicBool>,
    (mpsc::Sender<()>, mpsc::Receiver<()>),
    std::thread::JoinHandle<()>,
);

/// Spawns `producer` on its own thread against a freshly built [`SharedState`], per
/// [`run_stream`]'s doc comment on why the tracer (or any producer) gets its own thread
/// and shared state rather than running inline.
///
/// # Errors
///
/// [`NetError`] when the operating system refuses the thread (the request is not started).
fn spawn_producer(
    request: &RenderRequest,
    producer: impl FnOnce(ProducerSink) + Send + 'static,
) -> Result<ProducerParts, NetError> {
    let pixel_count = request.scene.width as usize * request.scene.height as usize;
    let state = Arc::new(Mutex::new(SharedState::new(pixel_count)));
    let cancel = Arc::new(AtomicBool::new(false));
    let (progress_tx, progress_rx) = mpsc::channel::<()>();
    let sink = ProducerSink::new(
        Arc::clone(&state),
        Arc::clone(&cancel),
        progress_tx.clone(),
        request.first_sample,
        pixel_count,
    );
    // A real thread (needs `'static`), not a scoped one: the producer owns clones of
    // everything it touches.
    let handle = crate::blocks::thread_start::spawn_named("stream-producer", move || {
        producer(sink);
    })
    .map_err(|e| NetError::Framing(pleochroma_net::framing::FramingError::Io(e)))?;
    Ok((state, cancel, (progress_tx, progress_rx), handle))
}

/// Writes the `DONE { cancelled: true }` reply for a cancelled request. Unsent buffers are
/// discarded, not flushed; see [`run_stream`].
fn write_cancelled_done<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    streaming_start: Instant,
    emission_count: u32,
) -> Result<(), NetError> {
    let tally = {
        let guard = crate::blocks::lock::lock(state);
        Stats {
            samples_done: guard.samples_done,
            requested_cadence_ms: request.stream.cadence_ms,
            effective_cadence_ms: effective_cadence_ms(streaming_start.elapsed(), emission_count),
            // A cancelled request never reaches the contribution wait/reclaim -- see
            // `run_stream_loop`'s doc comment.
            reclaimed_samples: 0,
        }
    };
    pleochroma_net::messages::write_stream_event(
        stream,
        &StreamEvent::Done(Done {
            request_id: request.request_id,
            cancelled: true,
            stats: tally,
        }),
        None,
    )
}

/// The bundle [`run_stream_loop`] hands back to [`run_stream`] once its cadence-paced
/// main loop ends -- the loop's own `Result`, plus the flags/values `run_stream`
/// needs afterward to decide between a normal finish, a peer-closed early return, and
/// a cancelled `DONE` write.
struct StreamLoopOutcome {
    result: Result<StreamOutcome, NetError>,
    peer_closed: bool,
    cancelled: bool,
    pipelined_next: Option<RenderRequest>,
    emission_count: u32,
    /// The loop already waited (bounded) for the producer to stop; see [`LoopState::wound_down`].
    wound_down: bool,
}

/// How a finished producer failed, if it did: a trace panic, or its own failure (stamped with
/// this request's id).
fn producer_failure(
    spec: &StreamSpec<'_>,
    state: &Arc<Mutex<SharedState>>,
) -> Option<StreamOutcome> {
    let (panicked, failed) = {
        let mut guard = crate::blocks::lock::lock(state);
        (guard.panicked, guard.failed.take())
    };
    if panicked {
        return Some(StreamOutcome::TracePanicked);
    }
    // The producer may not know this request's id, so it is stamped here, on the one path
    // every producer error takes to the wire. A late `ERROR` then carries the id of the
    // request it belongs to.
    failed.map(|error| {
        StreamOutcome::Failed(ErrorMsg {
            request_id: Some(spec.request.request_id),
            ..error
        })
    })
}

/// The mutable bookkeeping of [`run_stream_loop`], one field per value its iterations
/// carry, so a single iteration can be the method [`LoopState::step`].
struct LoopState {
    streaming_start: Instant,
    /// The cadence and the two clocks of the loop (see [`Pacing`]).
    pacing: Pacing,
    emission_count: u32,
    /// A CANCEL, a connection-closed/transport-error poll, or a pipelined `RenderRequest`
    /// (queued, not rejected -- see `run_stream`'s doc comment) all set `cancel` and stop
    /// the loop; `tracer_handle` is joined once, by the caller, after the loop returns.
    cancelled: bool,
    peer_closed: bool,
    pipelined_next: Option<RenderRequest>,
    /// The loop already waited (bounded) for the producer to stop after a cancel, a close or a
    /// stall, so [`run_stream_with`] must not wait for it again.
    wound_down: bool,
    stall_watch: StallWatch,
    /// Fresh per request, never reused -- see `poll_for_client_message`'s doc comment.
    timeouts: TimeoutCache,
    /// How a message that arrives while streaming is answered: under the streaming write bound,
    /// which is put back after each reply.
    replies: crate::serve::ReplyWrites,
    /// The request's socket watcher: its readiness and the producer's events wake the one wait of
    /// a pass. `None` for a stream without a socket, which a pass polls with a timeout instead.
    watch: Option<SocketWatch>,
}

/// What the stall watchdog reads of the producer: the samples it has added and the image rows
/// it has finished inside its current sub-batch.
fn producer_progress(state: &Arc<Mutex<SharedState>>) -> (u32, u64) {
    let samples_done = crate::blocks::lock::lock(state).samples_done;
    (samples_done, rows_done_of(state))
}

impl LoopState {
    /// The wait after a CANCEL, a close or a pipelined request. This loop's own emission ends
    /// here, but the producer may still be mid sub-batch for up to one sub-batch's wall time:
    /// keep heartbeating while waiting for it (see `run_stream`'s doc comment). The wait ends at
    /// the request's stall window when it has one: a producer that has not stopped by then is
    /// wedged, and [`run_stream_with`] detaches it instead of joining it.
    fn wind_down<S: Write>(
        &mut self,
        stream: &mut S,
        spec: &StreamSpec<'_>,
        state: &Arc<Mutex<SharedState>>,
        progress_rx: &mpsc::Receiver<()>,
    ) {
        self.wound_down = true;
        let mut pace = HeartbeatPace {
            bound: heartbeat_bound(self.pacing.cadence),
            last_emit: &mut self.pacing.last_event,
            emission_count: &mut self.emission_count,
        };
        let give_up = spec.stall_timeout.map(|window| stall::now() + window);
        wait_for_tracer_until(stream, spec.request, state, progress_rx, &mut pace, give_up);
    }

    /// This pass's one wait. With a watcher it blocks on the producer's channel, which the
    /// watcher also wakes when the socket becomes readable, for at most the time to the next
    /// tick, heartbeat or stall deadline; it returns the window of the client-message read when
    /// there is input, and `None` when the wait ended on a producer event or a deadline with
    /// nothing to read. Without a watcher (a test double) it is the timed poll of the stream.
    fn wait_for_input<S: TimeoutRead>(
        &mut self,
        stream: &mut S,
        progress_rx: &mpsc::Receiver<()>,
        finished: bool,
    ) -> Option<Duration> {
        let now = stall::now();
        let Some(watch) = self.watch.as_mut() else {
            return Some(poll_window(&self.pacing, now, finished));
        };
        let bound = if finished {
            Duration::ZERO
        } else {
            let due = self.pacing.until_due(now);
            self.stall_watch
                .until_stall(now)
                .map_or(due, |left| left.min(due))
        };
        await_input(stream, watch, progress_rx, bound).then_some(FINISHED_POLL)
    }

    /// Reads the client message the wait found, under `window`, and lets the watcher look for
    /// the next one. `Some` is a transport failure that ends the loop.
    fn read_pending<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        spec: &StreamSpec<'_>,
        cancel: &Arc<AtomicBool>,
        window: Duration,
    ) -> Option<Result<StreamOutcome, NetError>> {
        let mut flags = LoopFlags {
            cancelled: &mut self.cancelled,
            peer_closed: &mut self.peer_closed,
            pipelined_next: &mut self.pipelined_next,
        };
        let polled = poll_once(
            stream,
            spec,
            spec.request,
            cancel,
            (&mut self.timeouts, window, &self.replies),
            &mut flags,
        );
        self.release_watcher(stream);
        polled
    }

    /// Fails a request whose producer stalled for `window` (see [`fail_stalled`]): cancels it,
    /// gives it a bounded wind-down while heartbeating, and returns the `ERROR` to send.
    fn fail_stalled_request<S: Write>(
        &mut self,
        stream: &mut S,
        spec: &StreamSpec<'_>,
        (state, cancel, progress_rx): (
            &Arc<Mutex<SharedState>>,
            &Arc<AtomicBool>,
            &mpsc::Receiver<()>,
        ),
        window: Duration,
    ) -> ErrorMsg {
        self.wound_down = true;
        cancel.store(true, Ordering::Relaxed);
        fire_cancel_hook(state);
        let mut pace = HeartbeatPace {
            bound: heartbeat_bound(self.pacing.cadence),
            last_emit: &mut self.pacing.last_event,
            emission_count: &mut self.emission_count,
        };
        fail_stalled(
            stream,
            spec.request,
            state,
            cancel,
            progress_rx,
            window,
            &mut pace,
        )
    }

    /// The outcome once the producer has `finished`: its failure, or the final payload.
    ///
    /// The final picture (any kind) is converted before it is written, which takes a while on a
    /// large one and reads nothing: [`Self::ended_meanwhile`] looks once more at what the viewer
    /// sent in that time, so a cancel during the conversion ends the request cancelled, with no
    /// picture.
    fn finished_outcome<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        spec: &StreamSpec<'_>,
        (state, cancel): (&Arc<Mutex<SharedState>>, &Arc<AtomicBool>),
        emitter_accum: &mut EmitterAccum,
    ) -> Result<StreamOutcome, NetError> {
        if let Some(failure) = producer_failure(spec, state) {
            return Ok(failure);
        }
        let mut emission_count = self.emission_count;
        let streaming_start = self.streaming_start;
        let outcome = emit_final(
            stream,
            spec,
            state,
            emitter_accum,
            (streaming_start, &mut emission_count),
            &mut |stream: &mut S| self.ended_meanwhile(stream, spec, cancel),
        );
        self.emission_count = emission_count;
        outcome
    }

    /// Reads what the viewer sent since the last pass and reports whether the request ended by
    /// it: a `CANCEL`, a pipelined request or a closed connection. The read is the shortest
    /// window, never a wait.
    fn ended_meanwhile<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        spec: &StreamSpec<'_>,
        cancel: &Arc<AtomicBool>,
    ) -> Result<bool, NetError> {
        match self.read_pending(stream, spec, cancel, FINISHED_POLL) {
            Some(Err(error)) => Err(error),
            Some(Ok(_)) | None => Ok(self.cancelled || self.peer_closed),
        }
    }

    /// After a read: puts the blocking mode back on the socket (the watcher's `peek` shares it),
    /// then lets the watcher look for the next input.
    fn release_watcher<S: TimeoutRead>(&mut self, stream: &mut S) {
        if let Some(watch) = self.watch.as_mut() {
            let _ = self.timeouts.apply(stream, None);
            watch.acknowledge();
        }
    }

    /// One loop iteration: wait for input, then wind down (cancel/close), fail a stalled
    /// producer, emit a cadence tick or heartbeat, or emit the final payload. `Break`
    /// carries the loop's result; `Continue` goes round again.
    fn step<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        spec: &StreamSpec<'_>,
        state: &Arc<Mutex<SharedState>>,
        cancel: &Arc<AtomicBool>,
        progress_rx: &mpsc::Receiver<()>,
        emitter_accum: &mut EmitterAccum,
    ) -> ControlFlow<Result<StreamOutcome, NetError>> {
        let request = spec.request;
        // The pass has one wait, in `wait_for_input`: on the socket and the producer's events
        // together. Events that arrived since the last pass are drained first (the state they
        // announce is read below), so none is left to cut a later wait short.
        while progress_rx.try_recv().is_ok() {}

        // Once the producer has finished there is nothing left to wait for but the final
        // write: a pending message is still read, but the pass does not wait.
        let finished_already = crate::blocks::lock::lock(state).finished;
        let polled = self
            .wait_for_input(stream, progress_rx, finished_already)
            .and_then(|window| self.read_pending(stream, spec, cancel, window));
        if cancel.load(Ordering::Relaxed) {
            // Tell a producer that sleeps on something of its own (`ProducerSink::on_cancel`).
            fire_cancel_hook(state);
        }
        if let Some(outcome) = polled {
            return ControlFlow::Break(outcome);
        }

        if self.cancelled || self.peer_closed {
            self.wind_down(stream, spec, state, progress_rx);
            return ControlFlow::Break(Ok(StreamOutcome::Completed));
        }

        let (finished, samples_done, replaced) = {
            let guard = crate::blocks::lock::lock(state);
            (guard.finished, guard.samples_done, guard.replaced)
        };

        // The coordinator ended the request itself (`ProducerOutcome::Replaced`): answered
        // exactly like a viewer `CANCEL`, with `DONE { cancelled: true }` and nothing more.
        if finished && replaced {
            cancel.store(true, Ordering::Relaxed);
            self.cancelled = true;
            return ControlFlow::Break(Ok(StreamOutcome::Completed));
        }

        // The producer stopped adding samples and finishing rows: fail the request with an
        // ERROR instead of heartbeating a wedged lane forever (see `fail_stalled`).
        if samples_done == 0 && crate::control::renders::preparing().is_some() {
            self.stall_watch.restart();
        }
        if !finished && let Some(window) = self.stall_watch.observe(producer_progress(state)) {
            let error =
                self.fail_stalled_request(stream, spec, (state, cancel, progress_rx), window);
            return ControlFlow::Break(Ok(StreamOutcome::Failed(error)));
        }

        if !finished
            && let Err(e) = emit_tick_or_heartbeat(
                stream,
                request,
                state,
                emitter_accum,
                &mut self.pacing,
                stall::now,
                &mut self.emission_count,
            )
        {
            cancel.store(true, Ordering::Relaxed);
            fire_cancel_hook(state);
            return ControlFlow::Break(Err(e));
        }

        if finished {
            return ControlFlow::Break(self.finished_outcome(
                stream,
                spec,
                (state, cancel),
                emitter_accum,
            ));
        }
        ControlFlow::Continue(())
    }
}

/// `run_stream`'s own cadence-paced main loop: polls for a client message, then either
/// winds down (cancel/close), emits a cadence tick or heartbeat, or emits the final
/// payload once the tracer finishes -- the loop of [`LoopState::step`] passes, plus the
/// bundle of what `run_stream_with` needs once it ends. See `run_stream`'s own doc comment for
/// the full cancellation/heartbeat/pipelining rationale this loop implements.
fn run_stream_loop<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    spec: &StreamSpec<'_>,
    (state, cancel, progress_rx): (
        &Arc<Mutex<SharedState>>,
        &Arc<AtomicBool>,
        &mpsc::Receiver<()>,
    ),
    wake: mpsc::Sender<()>,
    emitter_accum: &mut EmitterAccum,
    (streaming_start, connection): (Instant, &ConnectionTimeouts),
) -> StreamLoopOutcome {
    let mut timeouts = TimeoutCache::new();
    let watch = start_watch(stream, &mut timeouts, wake);
    let cadence = Duration::from_millis(u64::from(spec.request.stream.cadence_ms));
    let mut ls = LoopState {
        streaming_start,
        pacing: Pacing::new(stall::now(), cadence),
        emission_count: 0,
        cancelled: false,
        peer_closed: false,
        pipelined_next: None,
        wound_down: false,
        stall_watch: StallWatch::new(spec.stall_timeout),
        timeouts,
        replies: connection.replies(connection.stream_write),
        watch,
    };
    let result = loop {
        if let ControlFlow::Break(result) =
            ls.step(stream, spec, state, cancel, progress_rx, emitter_accum)
        {
            break result;
        }
    };
    StreamLoopOutcome {
        result,
        peer_closed: ls.peer_closed,
        cancelled: ls.cancelled,
        pipelined_next: ls.pipelined_next,
        emission_count: ls.emission_count,
        wound_down: ls.wound_down,
    }
}

/// Streams one `RenderRequest`'s samples over `stream`.
///
/// A tracer thread (`super::tracer::run_tracer`) never touches `stream`. This function, the
/// emitter, owns `stream` for the rest of the request. It interleaves cadence-paced
/// `FRAME`/`PREVIEW`/`PROGRESS` writes with short-timeout polls for a `CANCEL` or a
/// pipelined `RenderRequest` (see [`poll_for_client_message`]). The decoupling keeps a
/// slow `write()` from stalling sample production. See `serve`'s module docs for the
/// architecture.
///
/// On a normal finish, sends a final `FRAME` (the whole request for
/// `TransferMode::FinalOnly`; whatever's left un-coalesced for
/// `TransferMode::LiveProgressive`) followed by
/// `DONE { cancelled: false, .. }`. On cancellation (a `CANCEL` or a pipelined
/// `RenderRequest`), discards whatever hasn't been sent and sends
/// `DONE { cancelled: true, .. }` with no further payload (via [`write_cancelled_done`]).
/// When the peer closed the connection, discards it too and writes nothing more: nobody is
/// left to read a `DONE`. A producer's failure is returned as [`StreamOutcome::Failed`] for
/// the caller to write as the `ERROR`.
/// If the tracer panics, sends nothing further and returns
/// [`StreamOutcome::TracePanicked`]. Restores `stream`'s read timeout to blocking before
/// returning either way. Every [`StreamEvent`] written carries `request.request_id`, so
/// a stale reply is identifiable on the reading side.
///
/// # Cancellation still heartbeats while the tracer winds down
///
/// The tracer can take up to one sub-batch's wall time to notice `cancel` and stop after
/// this function's own cadence loop has already ended. Rather than going silent for that
/// window, this keeps sending a bare `Progress` heartbeat at most every
/// `cadence.min(HEARTBEAT_INTERVAL)` (see [`wait_for_tracer_to_stop`]), so a client
/// watching for `DONE` can't confuse "cancelling" with "worker died". The cadence-paced
/// loop has the identical gap: `cadence` is client-chosen with only a floor
/// (`super::MIN_CADENCE_FLOOR_MS`), never a ceiling, so this loop also wakes and
/// heartbeats at least every [`super::HEARTBEAT_INTERVAL`] regardless of `cadence`,
/// whenever a real due tick isn't already covering that instant.
///
/// # The cancelled `DONE` write stays inside the streaming write bound
///
/// `write_cancelled_done` runs, and its error is propagated, before the write timeout is
/// cleared: clearing both timeouts right after `tracer_handle.join()` and only then
/// attempting this write would leave it able to block forever against a peer that
/// stopped reading. The read timeout is restored to blocking right after the join
/// regardless of outcome; the write timeout stays live through this one additional write.
///
/// # A pipelined `RenderRequest` is queued, not rejected
///
/// [`poll_for_client_message`] can hand back [`ClientPoll::NextRequest`], the client's next
/// `RenderRequest` sent before `DONE`. It is treated as an implicit `CANCEL` followed by
/// the new request, matching how the viewer behaves. The superseded [`SharedState`] is
/// dropped when this call returns; the caller starts the new request with a fresh call.
///
/// Returns the pipelined request (if any) as the second tuple element, for the caller to
/// start immediately instead of blocking on another read.
///
/// `gpu` threads through to the tracer (`super::tracer::run_tracer`, via
/// [`run_stream_with`]'s producer thread), which prefers it over the CPU tracer per
/// adaptively-sized sub-batch; `compute_mode` threads through to the tracer job, one
/// connection-wide choice applied to every request.
///
/// `payload_encoding` is the connection's negotiated encoding and `link` its
/// adaptive-compression state: with a `link`, every `FRAME`, `PREVIEW` and display picture
/// is encoded for the connection's measured write speed and its blocking write is timed
/// (see [`PeerLink`]); without one every payload uses `payload_encoding`. Encoding runs on
/// this (emitter) thread, never under the tracer's lock; a payload that would not shrink
/// goes out `Raw`, as its header says.
///
/// A `PING` arriving mid-stream is answered with a `PONG` between this request's own
/// events.
///
/// `timeouts` are the connection's: the streaming phase bounds every write by
/// `timeouts.stream_write` and puts `timeouts.standing_write` back when it ends.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure -- the same conditions
/// `handle_connection`'s request loop already propagates for.
pub fn run_stream<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &RenderRequest,
    threads: usize,
    gpu: &Arc<GpuBackend>,
    compute_mode: ComputeMode,
    (payload_encoding, link): (PayloadEncoding, Option<&Arc<PeerLink>>),
    timeouts: &ConnectionTimeouts,
) -> Result<(StreamOutcome, Option<RenderRequest>), NetError> {
    run_stream_timed(
        stream,
        &StreamSpec {
            request,
            payload_encoding,
            link,
            output: Output::Radiance,
            // A plain `RENDER` never reserves a viewer contribution; only a coordinator's
            // `FinalImageRequest` job does (see `coordinator::job`).
            contribution: None,
            // A plain worker's tracer is its only producer, so no progress for the
            // whole window means it is wedged (see `StreamSpec::stall_timeout`).
            stall_timeout: Some(super::PRODUCER_STALL_TIMEOUT),
            final_total_supplied: false,
            final_encoder: None,
        },
        timeouts,
        super::local_tracer(request, threads, gpu, compute_mode),
    )
}

/// [`run_stream_timed`] under the production [`ConnectionTimeouts`]: for a caller that has no
/// connection context (the emitter's own tests).
///
/// # Errors
///
/// As [`run_stream`].
#[cfg(test)]
pub fn run_stream_with<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    spec: &StreamSpec<'_>,
    producer: impl FnOnce(ProducerSink) + Send + 'static,
) -> Result<(StreamOutcome, Option<RenderRequest>), NetError> {
    run_stream_timed(stream, spec, &ConnectionTimeouts::default(), producer)
}

/// [`run_stream`] with any producer in place of the local tracer.
///
/// `producer` runs on its own thread with a [`ProducerSink`] (add chunks, watch the cancel
/// flag, finish). This thread emits as [`run_stream`] documents: cadence-paced events,
/// `PROGRESS` heartbeats at least every [`super::HEARTBEAT_INTERVAL`] however long the
/// producer takes, cancellation and pipelining. `spec.output` selects the final event
/// ([`Output`]). A producer that finishes with `ProducerOutcome::Failed` yields
/// [`StreamOutcome::Failed`] (no `DONE`).
///
/// Every write of the streaming phase is bounded by `timeouts.stream_write`; when the phase
/// ends the connection's `timeouts.standing_write` is put back.
///
/// # Errors
///
/// As [`run_stream`].
pub fn run_stream_timed<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    spec: &StreamSpec<'_>,
    timeouts: &ConnectionTimeouts,
    producer: impl FnOnce(ProducerSink) + Send + 'static,
) -> Result<(StreamOutcome, Option<RenderRequest>), NetError> {
    let request = spec.request;
    let (state, cancel, (progress_tx, progress_rx), tracer_handle) =
        spawn_producer(request, producer)?;
    let link = spec.link.map_or_else(
        || Arc::new(PeerLink::fixed(spec.payload_encoding)),
        Arc::clone,
    );
    let mut emitter_accum = EmitterAccum::for_spec(spec, link);

    // Bounds every write this call makes to at most `timeouts.stream_write`; scoped to the
    // streaming phase and restored before returning.
    let _ = stream.set_write_timeout(Some(timeouts.stream_write));

    let streaming_start = Instant::now();

    let finished = run_stream_loop(
        stream,
        spec,
        (&state, &cancel, &progress_rx),
        progress_tx,
        &mut emitter_accum,
        (streaming_start, timeouts),
    );

    // The request is over: its multi-megabyte compression scratch is not needed until the
    // next one.
    emitter_accum.link().release_buffers();

    settle_producer(
        tracer_handle,
        &state,
        &progress_rx,
        // A loop that already waited for the producer (a cancel, a close or a stall) does
        // not give it a second window.
        if finished.wound_down {
            Some(Duration::ZERO)
        } else {
            spec.stall_timeout
        },
    );

    finish_stream(stream, request, &state, streaming_start, timeouts, finished)
}

/// Restores the connection and sends the loop's sole terminal reply on cancellation.
fn finish_stream<S: Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    streaming_start: Instant,
    timeouts: &ConnectionTimeouts,
    finished: StreamLoopOutcome,
) -> Result<(StreamOutcome, Option<RenderRequest>), NetError> {
    // Restore the read timeout to blocking now -- nothing more is read on `stream`
    // regardless of outcome. The write timeout deliberately stays live a little
    // further, through `write_cancelled_done` below (see this function's doc comment).
    let _ = stream.set_read_timeout(None);

    if finished.peer_closed {
        timeouts.arm_standing_write(stream);
        return Ok((StreamOutcome::Completed, None));
    }

    if finished.cancelled {
        // `?` (not `let _ =`) is deliberate: a write failing under the streaming write bound
        // means this connection is dead, and swallowing it would pretend DONE was delivered.
        let cancelled_done_result = write_cancelled_done(
            stream,
            request,
            state,
            streaming_start,
            finished.emission_count,
        );
        timeouts.arm_standing_write(stream);
        cancelled_done_result?;
        // `state` (this request's PendingDelta/running total) is dropped right here
        // either way, never handed to whatever comes next.
        return Ok((StreamOutcome::Completed, finished.pipelined_next));
    }

    timeouts.arm_standing_write(stream);
    finished.result.map(|outcome| (outcome, None))
}
