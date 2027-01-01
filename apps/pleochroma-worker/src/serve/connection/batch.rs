//! Batched preview requests: [`serve_batches`] answers
//! `ClientMessage::BatchRenderRequest`s on one persistent connection with finished PNGs.
//!
//! # Why this exists
//!
//! One picture per request would leave the GPU idle between pictures, and each would carry
//! the full float radiance back. A batch carries up to `MAX_BATCH_ITEMS` pictures, the
//! viewer keeps the NEXT batch queued while the current one traces, and the worker returns
//! the finished, tone-mapped PNG of each picture (`pleochroma::render_setup::encode_preview_png`,
//! the function the viewer's own preview path calls, so remote and local bytes match).
//!
//! # Credits and admission
//!
//! `WELCOME` grants the connection batch credits, and each picture is delivered the moment it
//! is done. A connection may have that many items outstanding (sent, not yet answered by
//! `BATCH_ITEM_DONE` or `BATCH_ITEM_FAILED`) across any number of batches; a batch that does
//! not fit is refused with `VALIDATION_FAILED` (`pleochroma_net::messages::admits_items`).
//!
//! # Threads
//!
//! TLS state cannot be shared, so one thread (the caller's) owns the stream, exactly as
//! in `stream_emit`'s emitter. The helpers do the work.
//!
//! The streaming pipeline (`stream_impl`), per connection:
//!
//! ```text
//!   connection thread       prep thread               stream hub (process-wide)
//!   -----------------       -----------               -------------------------
//!   reads CANCEL / batches  per item: check, pose,    fair round-robin over every
//!   writes every event  --> tray (LRU of 8), scene -> connection's items, ONE GpuStream
//!   (heartbeat every 2 s)   PreparedPicture --------> collector thread: Done -> encoder,
//!        ^                  CPU items --> CPU thread  Declined / lost -> CPU thread
//!        |                                    |                |
//!        |                                    v                v
//!        +------------------------------ encoder thread: tone-map + PNG per item
//! ```
//!
//! Each item is sent on the moment it is prepared, so the GPU starts on item 1 while item 2
//! is still being prepared, and each picture is encoded and written the moment it is done
//! (`BATCH_ITEM_DONE` per item; `BATCH_DONE` is the last event of its batch). The session
//! stays up after its last batch until the socket closes or [`stream_hub::BatchSetup::linger`] passes with
//! nothing in flight. A message that is not a batch (a single render request, a job, an
//! asset) arriving during that linger ends the session at once and is handed back to the
//! request loop, which serves it on the same connection.
//!
//! The session drives its pipeline through [`BatchPipeline`], so a coordinator's router
//! reuses it whole ([`serve_batch_session`]); [`Pipeline`] is the local implementation.
//!
//! # Routing per item
//!
//! `render_core::scene_uses_gpu` decides: a GPU-eligible item goes to the GPU (the stream hub;
//! concave items with their tools); a fluorescent, UV-lit, over-limit-tools or
//! unsupported-material scene, and any item the GPU declines or loses, is traced on the CPU by
//! the plain CPU path. The hybrid CPU+GPU split is deliberately NOT used: a preview is small,
//! and splitting it costs more than it saves. CPU items run on their own thread and never hold
//! up GPU items.
//!
//! # Failure policy
//!
//! One bad item never sinks its batch: an invalid scene, a size mismatch, an HDR
//! environment (previews are studio-lit; the asset round trip is not offered here), a
//! tracer panic or an encode failure becomes `BATCH_ITEM_FAILED` for that item. A batch
//! the connection cannot take (more than its credits, a duplicate id, an empty or oversized
//! item list) is refused with `VALIDATION_FAILED`
//! and the connection stays usable.

use super::{
    LibraryMode, NO_RENDER_CAPACITY_CODE, answer_in_flight,
    requests::{RequestContext, VALIDATION_FAILED_CODE},
};
use crate::{
    blocks::{
        clock::{Clock, SystemClock},
        wake::WakingSender,
    },
    control::renders::ActiveRenderStart,
    render_core,
    serve::{
        ConnectionTimeouts, ReplyWrites,
        stream_hub::{self, BatchSetup},
    },
    stream_emit::{
        HEARTBEAT_INTERVAL, RawPoll, TimeoutCache, TimeoutRead, TimeoutWrite,
        poll_raw_client_message,
    },
    validate,
};
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::gpu_backend::GpuBackend};
use pleochroma_net::messages::{
    BatchDone, BatchItem, BatchItemDoneHeader, BatchItemFailed, BatchItemProgress,
    BatchRenderRequest, ClientMessage, MAX_BATCH_ITEMS, NetError, Progress, StreamEvent,
    admits_items, error_codes,
};
use std::{
    io::{Read, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

/// How long the connection thread waits for an outgoing event before it looks at the
/// socket again; an event that arrives sooner wakes it at once.
const EVENT_WAIT: Duration = Duration::from_millis(20);

/// How long one look at the socket for a `CANCEL` or the next batch may block.
const SOCKET_POLL: Duration = Duration::from_millis(5);

/// One event for the wire, with its raw payload frame where it has one.
pub type Outgoing = (StreamEvent, Option<Vec<u8>>);

/// A validated batch waiting for, or running on, the tracer thread.
pub struct QueuedBatch {
    /// The admitted request, its zones attached.
    pub request: BatchRenderRequest,
    /// Raised by a `CANCEL` (or the peer closing); the tracer stops between and inside
    /// items.
    pub cancel: Arc<AtomicBool>,
}

/// What the connection thread remembers about a batch until its `BATCH_DONE` is written.
struct Unfinished {
    request_id: u32,
    cancel: Arc<AtomicBool>,
    items: usize,
    /// Items whose picture or failure has been written to the wire; the credits they held are
    /// free again.
    answered: usize,
    started: Instant,
}

mod listing;
use listing::Listing;

/// A traced item on its way to the encoder.
struct Picture {
    request_id: u32,
    item_id: u32,
    samples: u32,
    width: u32,
    height: u32,
    accum: Vec<Vec3>,
    /// What `accum` lost to failed crystal boundary solves, from whichever engine traced it.
    lost: FrameSolveReport,
}

/// What the tracer hands the encoder. One FIFO channel, so a batch's `End` is always
/// written after every one of its pictures and failures.
enum StageJob {
    Picture(Picture),
    Failed {
        request_id: u32,
        item_id: u32,
        reason: String,
    },
    End {
        request_id: u32,
        cancelled: bool,
    },
}

/// Everything the tracer thread owns.
struct TraceEnv {
    /// The process's shared GPU backend.
    gpu: Arc<GpuBackend>,
    /// A backend that always declines, so [`render_core::trace_samples_with_gpu_cancellable`]
    /// runs the plain CPU tracer (the GPU was already offered the item, or cannot take it).
    cpu: GpuBackend,
    prefer_ray_gpu: bool,
    /// CPU tracer threads (`0` = all cores).
    threads: usize,
    /// Samples traced so far across the session, for the heartbeat.
    traced_total: Arc<AtomicU32>,
    /// Image rows the CPU tracer finished across the session, for the heartbeat: an item can
    /// run longer than the coordinator's stall window.
    traced_rows: Arc<AtomicU64>,
    /// Straight to the connection thread (per-item progress).
    out: WakingSender<Outgoing>,
    /// To the encoder (pictures, failures, batch ends).
    stage: mpsc::Sender<StageJob>,
    /// The per-batch answer counter, which ends each batch after its last item.
    tracker: Arc<Tracker>,
}

impl TraceEnv {
    fn fail(&self, request_id: u32, item_id: u32, reason: impl Into<String>) {
        let reason = reason.into();
        tracing::warn!(request_id, item_id, %reason, "batch item failed");
        let _ = self.stage.send(StageJob::Failed {
            request_id,
            item_id,
            reason,
        });
        self.answered(request_id);
    }

    /// Reports that `item` is traced (its picture is being encoded).
    fn traced(&self, request_id: u32, item: &BatchItem) {
        self.traced_total.fetch_add(item.samples, Ordering::Relaxed);
        let _ = self.out.send((
            StreamEvent::BatchItemProgress(BatchItemProgress {
                request_id,
                item_id: item.item_id,
                samples_done: item.samples,
            }),
            None,
        ));
    }

    /// Hands a traced item to the encoder with `lost`, what the engine that traced it
    /// reports as lost.
    fn picture(&self, request_id: u32, item: &BatchItem, accum: Vec<Vec3>, lost: FrameSolveReport) {
        let _ = self.stage.send(StageJob::Picture(Picture {
            request_id,
            item_id: item.item_id,
            samples: item.samples,
            width: item.width,
            height: item.height,
            accum,
            lost,
        }));
        self.answered(request_id);
    }
}

/// Why a batch the connection cannot take is refused, or `Ok` when it fits.
///
/// `in_flight` holds the `request_id` of every unfinished batch and `outstanding` counts the
/// items sent but not yet answered. `credits` is what the handshake granted
/// (`Welcome::batch_credits`): the outstanding items the connection may have.
fn check_admission(
    request: &BatchRenderRequest,
    in_flight: &[u32],
    outstanding: u32,
    credits: u16,
) -> Result<(), String> {
    if in_flight.contains(&request.request_id) {
        return Err(format!(
            "a batch with request_id {} is already in flight",
            request.request_id
        ));
    }
    if request.items.is_empty() {
        return Err("a batch needs at least one item".to_owned());
    }
    if request.items.len() > MAX_BATCH_ITEMS {
        return Err(format!(
            "a batch carries at most {MAX_BATCH_ITEMS} items (got {})",
            request.items.len()
        ));
    }
    let mut ids: Vec<u32> = request.items.iter().map(|item| item.item_id).collect();
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("item_id values must be unique within a batch".to_owned());
    }
    let items = u32::try_from(request.items.len()).unwrap_or(u32::MAX);
    if !admits_items(outstanding, items, credits) {
        return Err(format!(
            "this connection has {credits} batch credits and {outstanding} items are \
             outstanding; a batch of {items} items does not fit"
        ));
    }
    Ok(())
}

/// Why one item cannot be traced, or `Ok`. A failure fails that item only.
///
/// # Errors
///
/// A sentence naming the first broken rule: a size that differs from the scene's, an HDR
/// environment, or a scene or sample range that fails validation.
pub fn check_item(item: &BatchItem) -> Result<(), String> {
    if !item.output_matches_scene() {
        return Err(format!(
            "the output size {}x{} must equal the scene's {}x{}",
            item.width, item.height, item.scene.width, item.scene.height
        ));
    }
    if item.scene.hdr().is_some() {
        return Err(
            "batch items are studio-lit; an HDR map is not served in a batch".to_owned(),
        );
    }
    validate::validate_request(&item.scene, item.first_sample, item.samples)
}

mod pipeline_impl;
mod stream_impl;
mod trace_impl;
mod tray_cache;
use pipeline_impl::ShutDown;
pub use pipeline_impl::{BatchPipeline, Pipeline, PipelineEnv};
use stream_impl::Tracker;
use trace_impl::trace_cpu_item;

/// What [`Session::handle`] decided for one message.
enum Handled {
    /// The session keeps serving.
    Continue,
    /// The session ends and hands this message, not consumed, back to the request loop.
    Leave(ClientMessage),
}

/// One serving session: the batches in flight on this connection, from the first request
/// until the socket closes, the connection has been idle for [`Session::linger`], or a message that
/// is not a batch arrives during that linger.
struct Session {
    pipeline: Box<dyn BatchPipeline>,
    unfinished: Vec<Unfinished>,
    timeouts: TimeoutCache,
    /// The connection's bounds: its `PONG`s and refusals are written under the request bound.
    connection: ConnectionTimeouts,
    /// The time every deadline of the session reads (the heartbeat, the idle linger).
    clock: Arc<dyn Clock>,
    last_write: Instant,
    /// The credits the connection admits batches against.
    credits: u16,
    /// How long the session stays up with nothing in flight.
    linger: Duration,
    /// When the last unfinished batch was written, while none is unfinished.
    idle_since: Option<Instant>,
    listing: Listing,
}

impl Session {
    /// A session over `pipeline` with nothing in flight, admitting batches against `credits`,
    /// reading the system clock.
    fn new(pipeline: Box<dyn BatchPipeline>, credits: u16) -> Self {
        Self::with_clock(pipeline, credits, Arc::new(SystemClock))
    }

    /// A session reading `clock`.
    fn with_clock(pipeline: Box<dyn BatchPipeline>, credits: u16, clock: Arc<dyn Clock>) -> Self {
        let now = clock.now();
        Self {
            pipeline,
            unfinished: Vec::new(),
            timeouts: TimeoutCache::new(),
            connection: ConnectionTimeouts::default(),
            clock,
            last_write: now,
            credits,
            linger: stream_hub::DEFAULT_LINGER,
            idle_since: None,
            listing: Listing::default(),
        }
    }

    /// The session stays up `linger` with nothing in flight.
    const fn lingering(mut self, linger: Duration) -> Self {
        self.linger = linger;
        self
    }

    /// The session answers under the bounds of `connection`.
    const fn bounded_by(mut self, connection: ConnectionTimeouts) -> Self {
        self.connection = connection;
        self
    }

    /// How the session answers a message meanwhile: under the request write bound, read against
    /// the session's clock.
    fn replies(&self) -> ReplyWrites<&dyn Clock> {
        let bounds = &self.connection;
        bounds.replies(bounds.request_write).on_clock(&*self.clock)
    }

    /// The session lists its running batches as `start`.
    fn listed_as(mut self, start: Option<ActiveRenderStart>) -> Self {
        self.listing.start = start;
        self
    }

    /// Ends the session: nothing still running is wanted any more, and the pipeline is shut
    /// down (its threads joined when `join`, a clean end). Also runs from [`Drop`], so a panic
    /// in the session loop cancels and shuts down the same way.
    fn end(&mut self, join: bool) {
        self.cancel_all();
        let pipeline = std::mem::replace(&mut self.pipeline, Box::new(ShutDown));
        pipeline.shutdown(join);
    }

    /// The items sent and not yet answered, across every unfinished batch.
    fn outstanding(&self) -> u32 {
        let items: usize = self
            .unfinished
            .iter()
            .map(|batch| batch.items.saturating_sub(batch.answered))
            .sum();
        u32::try_from(items).unwrap_or(u32::MAX)
    }

    /// Whether the session is still within its idle linger, with nothing unfinished.
    fn within_linger(&self) -> bool {
        self.idle_since
            .is_some_and(|since| self.clock.now().saturating_duration_since(since) < self.linger)
    }

    /// Validates `request`; on success queues it for the tracer, on failure answers
    /// `VALIDATION_FAILED` and carries on.
    fn admit<S: Write + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        request: BatchRenderRequest,
    ) -> Result<(), NetError> {
        let in_flight: Vec<u32> = self.unfinished.iter().map(|b| b.request_id).collect();
        if let Err(message) =
            check_admission(&request, &in_flight, self.outstanding(), self.credits)
        {
            tracing::info!(request_id = request.request_id, %message, "refusing a batch");
            return self.replies().write_error(
                stream,
                VALIDATION_FAILED_CODE,
                message,
                request.request_id,
            );
        }
        // Re-attach the zones sent ahead of this batch. One that does not fit
        // refuses the whole batch (a half-zoned batch would render some items as their base
        // zone without saying so).
        let request = match crate::serve::zoning::attach_to_batch(request) {
            Ok(request) => request,
            Err((request_id, message)) => {
                tracing::info!(request_id, %message, "refusing a batch");
                return self.replies().write_error(
                    stream,
                    VALIDATION_FAILED_CODE,
                    message,
                    request_id,
                );
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.unfinished.push(Unfinished {
            request_id: request.request_id,
            cancel: Arc::clone(&cancel),
            items: request.items.len(),
            answered: 0,
            started: self.clock.now(),
        });
        self.idle_since = None;
        self.listing.running();
        self.pipeline.submit(QueuedBatch { request, cancel });
        Ok(())
    }

    /// Writes one outgoing event, noting a batch's end.
    fn write<S: Write>(
        &mut self,
        stream: &mut S,
        (event, payload): Outgoing,
    ) -> Result<(), NetError> {
        pleochroma_net::messages::write_stream_event(stream, &event, payload.as_deref())?;
        self.last_write = self.clock.now();
        match &event {
            // An answered item gives its credit back.
            StreamEvent::BatchItemDone(BatchItemDoneHeader { request_id, .. })
            | StreamEvent::BatchItemFailed(BatchItemFailed { request_id, .. }) => {
                if let Some(batch) = self
                    .unfinished
                    .iter_mut()
                    .find(|batch| batch.request_id == *request_id)
                {
                    batch.answered += 1;
                }
            }
            StreamEvent::BatchDone(done) => self.finish_batch(*done),
            _ => {}
        }
        Ok(())
    }

    /// Forgets a batch whose `BATCH_DONE` was just written; its unanswered items (a cancelled
    /// batch) return their credits with it.
    fn finish_batch(&mut self, done: BatchDone) {
        let Some(position) = self
            .unfinished
            .iter()
            .position(|batch| batch.request_id == done.request_id)
        else {
            return;
        };
        let batch = self.unfinished.remove(position);
        if self.unfinished.is_empty() {
            self.idle_since = Some(self.clock.now());
            self.listing.idle();
        }
        tracing::info!(
            request_id = batch.request_id,
            items = batch.items,
            cancelled = done.cancelled,
            elapsed = ?self.clock.now().saturating_duration_since(batch.started),
            "worker: served a preview batch"
        );
    }

    /// A bare `PROGRESS` when nothing else went out for [`HEARTBEAT_INTERVAL`], so the
    /// viewer's silence-based liveness deadline holds while a long batch traces.
    fn heartbeat<S: Write>(&mut self, stream: &mut S) -> Result<(), NetError> {
        if self.clock.now().saturating_duration_since(self.last_write) < HEARTBEAT_INTERVAL {
            return Ok(());
        }
        let Some(front) = self.unfinished.first() else {
            return Ok(());
        };
        pleochroma_net::messages::write_stream_event(
            stream,
            &StreamEvent::Progress(Progress {
                request_id: front.request_id,
                samples_done: self.pipeline.heartbeat_total(),
                rows_done: self.pipeline.heartbeat_rows(),
            }),
            None,
        )?;
        // The registry entry of this batch (this is the connection thread that owns it).
        crate::control::renders::note_progress(self.pipeline.status_total());
        self.last_write = self.clock.now();
        Ok(())
    }

    /// Raises the cancel flag of every unfinished batch.
    fn cancel_all(&self) {
        for batch in &self.unfinished {
            batch.cancel.store(true, Ordering::Relaxed);
        }
        // After the flags: a prep thread that waits for room at the stream hub has no timer.
        self.pipeline.flags_raised();
    }

    /// Raises the cancel flag of the unfinished batch `request_id` and tells the pipeline; a
    /// `CANCEL` for a batch that is not in flight is ignored.
    fn cancel_request(&mut self, request_id: u32) {
        if let Some(batch) = self
            .unfinished
            .iter()
            .find(|batch| batch.request_id == request_id)
        {
            batch.cancel.store(true, Ordering::Relaxed);
            self.pipeline.cancel(request_id);
            self.pipeline.flags_raised();
        } else {
            tracing::debug!(
                request_id,
                "CANCEL for a batch that is not in flight -- ignoring"
            );
        }
    }

    /// Handles one message the session read. With batches in flight it never leaves; during
    /// the idle linger (nothing unfinished) it hands back every message that is not a batch,
    /// a `CANCEL`, a `PING` or zones, unconsumed.
    fn handle<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        message: ClientMessage,
    ) -> Result<Handled, NetError> {
        if self.unfinished.is_empty() {
            return self.handle_idle(stream, message);
        }
        self.handle_in_flight(stream, message)?;
        Ok(Handled::Continue)
    }

    /// The idle linger: the messages a batch session itself serves keep it up; any other is
    /// returned unconsumed (an `ASSET`'s or a job's payload frame is still on the wire).
    fn handle_idle<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        message: ClientMessage,
    ) -> Result<Handled, NetError> {
        match message {
            ClientMessage::BatchRenderRequest(request) => self.admit(stream, *request)?,
            ClientMessage::Cancel(cancel) => self.cancel_request(cancel.request_id),
            ClientMessage::Ping { nonce } => self.replies().pong(stream, nonce)?,
            // The zones of the next batch, sent just ahead of it.
            ClientMessage::ZoningPayload(payload) => crate::serve::zoning::stash(*payload),
            other => return Ok(Handled::Leave(other)),
        }
        Ok(Handled::Continue)
    }

    /// Handles one message that arrived while batches are in flight.
    fn handle_in_flight<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        message: ClientMessage,
    ) -> Result<(), NetError> {
        match message {
            ClientMessage::BatchRenderRequest(request) => self.admit(stream, *request),
            ClientMessage::Cancel(cancel) => {
                self.cancel_request(cancel.request_id);
                Ok(())
            }
            // Every other message is answered, none is dropped: a `PONG`, a refusal naming the
            // request in its own reply family, a consumed payload, kept zones.
            other => answer_in_flight(stream, other, LibraryMode::Refuse, &self.replies()),
        }
    }

    /// The session loop for `first` and every batch after it: admit `first`, then
    /// [`Self::serve_loop`].
    ///
    /// Returns the message that ended the session early, if one did (see [`Self::handle`]).
    fn run<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
        first: BatchRenderRequest,
    ) -> Result<Option<ClientMessage>, NetError> {
        self.admit(stream, first)?;
        self.serve_loop(stream)
    }

    /// Writes what the pipeline produces, heartbeats and looks at the socket, until no batch
    /// is unfinished and the idle linger has run out, the peer closes, or a message arrives
    /// during the linger that the session hands back.
    fn serve_loop<S: Read + Write + TimeoutRead + TimeoutWrite>(
        &mut self,
        stream: &mut S,
    ) -> Result<Option<ClientMessage>, NetError> {
        loop {
            if self.unfinished.is_empty() && !self.within_linger() {
                return Ok(None);
            }
            match self.pipeline.recv_timeout(EVENT_WAIT) {
                Ok(event) => {
                    self.write(stream, event)?;
                    while let Some(event) = self.pipeline.try_recv() {
                        self.write(stream, event)?;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return self.helpers_lost(stream).map(|()| None);
                }
            }
            if self.unfinished.is_empty() && !self.within_linger() {
                return Ok(None);
            }
            self.heartbeat(stream)?;
            let replies = self
                .connection
                .replies(self.connection.request_write)
                .on_clock(&*self.clock);
            match poll_raw_client_message(stream, &replies, SOCKET_POLL, &mut self.timeouts)? {
                RawPoll::Pending => {}
                RawPoll::Closed => {
                    self.cancel_all();
                    return Ok(None);
                }
                RawPoll::Message(message) => {
                    if let Handled::Leave(message) = self.handle(stream, message)? {
                        tracing::debug!(
                            "batch session ends early: a request arrived during the idle linger"
                        );
                        return Ok(Some(message));
                    }
                }
            }
        }
    }

    /// The helper threads ended with batches unfinished (one panicked outside every
    /// guard): tell the viewer so its deadline does not have to.
    fn helpers_lost<S: Write + TimeoutWrite>(&mut self, stream: &mut S) -> Result<(), NetError> {
        let lost = std::mem::take(&mut self.unfinished);
        for batch in lost {
            self.replies().write_error(
                stream,
                error_codes::TRACE_PANIC,
                "internal error while tracing this batch".to_owned(),
                batch.request_id,
            )?;
        }
        Ok(())
    }
}

impl Drop for Session {
    /// However the session ends, also by a panic in its loop, nothing still running is cancelled
    /// by anyone else: raise every cancel flag and let the pipeline wind down (detached, since a
    /// session that panicked is not a clean one).
    fn drop(&mut self) {
        self.end(false);
    }
}

/// Serves `first` and every batch that follows on `stream` until none is unfinished and the
/// idle linger has passed; returns to the request loop, which picks up a later batch (or
/// anything else) normally.
///
/// A message that is not a batch arriving during the linger ends the session at once: it is
/// returned unconsumed (`Ok(Some(message))`, an `ASSET`'s or a job's payload frame still on the
/// wire) for the request loop to sort and serve on this same connection.
///
/// A coordinator with a batch router never comes here: the request loop sends its batches to
/// `coordinator::serve_batches`. A connection with no render lane of its own refuses with
/// `NO_RENDER_CAPACITY`. A coordinator lacks a router only when it has neither an own lane nor
/// a worker port, and then its `WELCOME` advertised no render capability either.
///
/// # Errors
///
/// [`NetError`] for a transport-level failure (the helper threads are then detached; they
/// stop on their own once the cancel flags they check are raised).
pub(super) fn serve_batches<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    first: BatchRenderRequest,
    ctx: &RequestContext<'_>,
    listing: Option<ActiveRenderStart>,
) -> Result<Option<ClientMessage>, NetError> {
    if !ctx.own_lane {
        let request_id = first.request_id;
        let message = "this server has no render lane; its WELCOME advertised no render capability";
        tracing::info!(request_id, "{message}");
        return ctx
            .timeouts
            .standing_replies()
            .write_error(
                stream,
                NO_RENDER_CAPACITY_CODE,
                message.to_owned(),
                request_id,
            )
            .map(|()| None);
    }

    let default_setup = BatchSetup::default();
    let setup = ctx.batch.unwrap_or(&default_setup);
    let credits = stream_hub::session_credits(setup, ctx.granted_credits);
    let env = PipelineEnv {
        gpu: Arc::clone(ctx.gpu),
        threads: ctx.threads,
        compute_mode: ctx.compute_mode,
    };
    let pipeline = Box::new(Pipeline::start(env, setup, credits));
    serve_batch_session(
        stream,
        first,
        credits,
        pipeline,
        listing,
        setup.linger(),
        &ctx.timeouts,
    )
}

/// Serves `first` and every batch after it on `stream` through `pipeline`.
///
/// One session with the write timeout set, admission against `credits`, the 2 s heartbeat,
/// the idle linger and the cancels. A plain worker passes its local [`Pipeline`]; a
/// coordinator's router its own.
///
/// `listing` is how the connection shows in the render registry: from the admission of a batch
/// until the last `BATCH_DONE`, not through the linger (`None`: not listed). `linger` is how long
/// the session stays up with nothing in flight.
///
/// Returns the message that ended the session early, if one did: a message that is not a batch
/// arriving during the idle linger, unconsumed (see [`serve_batches`]).
///
/// However the session ends, every batch still running is cancelled and the pipeline is shut
/// down (its threads joined after a clean end), and the connection's standing write timeout is
/// put back (never a blocking one).
///
/// # Errors
///
/// [`NetError`] for a transport-level failure (the pipeline's threads are then detached; they
/// stop on their own once the cancel flags they check are raised).
pub fn serve_batch_session<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    first: BatchRenderRequest,
    credits: u16,
    pipeline: Box<dyn BatchPipeline>,
    listing: Option<ActiveRenderStart>,
    linger: Duration,
    timeouts: &ConnectionTimeouts,
) -> Result<Option<ClientMessage>, NetError> {
    timeouts.arm_request_write(stream);
    let mut session = Session::new(pipeline, credits)
        .bounded_by(*timeouts)
        .listed_as(listing)
        .lingering(linger);
    let result = session.run(stream, first);
    session.end(result.is_ok());
    timeouts.arm_standing_write(stream);
    result
}

#[cfg(test)]
mod tests;
