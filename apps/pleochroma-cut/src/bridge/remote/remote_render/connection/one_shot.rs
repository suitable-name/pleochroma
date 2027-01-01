//! The one-shot connection lifecycle: one request per thread, then the thread ends.
//!
//! [`spawn_remote_render`] sends a `RenderRequest` and [`spawn_final_image_request`] a
//! `FinalImageRequest`; both share the worker body [`run`]. The connection may be one parked by
//! [`super::pool`] after a previous clean `DONE`; what the coordinator said while it was
//! parked is read before it is used.

use super::{
    super::{
        commands::{OneShotCommands, OneShotEnd, RemoteCommand},
        types::{
            Down, FailureCause, HandleKind, RemoteError, RemoteFinalImageRequest,
            RemoteRenderHandle, RemoteRenderRequest, RemoteStream, RemoteUpdate,
        },
    },
    asset_upload::AssetAsk,
    check_capability,
    handshake::connect_while,
    link::{Link, payload_bound},
    pool::{Parked, PoolKey},
    stream_io::{CoordinatorFrame, apply_render_event, to_remote_update},
};
use export_dispatch::TransferWriter;
use parked_link::freshen;
use wire::WireRequest;

mod export_dispatch;
mod parked_link;
mod wire;

pub(in crate::bridge) use export_dispatch::ExportDispatch;

use crate::{
    gui::thread_start::{refusal_sentence, start_thread},
    settings::WorkerSettings,
};
use pleochroma_net::{
    client::{Accumulator, ApplyOutcome},
    messages::{Backend, EventPoll, PayloadEncoding, StreamEvent, Welcome},
};
use std::{
    io::Write,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// What one one-shot connection sends once the handshake is done.
enum OneShotRequest {
    /// A `RenderRequest` (export chunks, batch previews).
    Render(Box<RemoteRenderRequest>, Option<Arc<ExportDispatch>>),
    /// A `FinalImageRequest` ("final picture only").
    FinalImage(Box<RemoteFinalImageRequest>, Arc<ExportDispatch>),
}

impl OneShotRequest {
    const fn worker(&self) -> &WorkerSettings {
        match self {
            Self::Render(r, _) => &r.worker,
            Self::FinalImage(r, _) => &r.worker,
        }
    }

    const fn request_id(&self) -> u32 {
        match self {
            Self::Render(r, _) => r.request_id,
            Self::FinalImage(r, _) => r.request_id,
        }
    }

    /// The scene the request renders.
    fn scene(&self) -> &pleochroma_net::SceneState {
        match self {
            Self::Render(r, _) => &r.scene,
            Self::FinalImage(r, _) => &r.scene,
        }
    }

    /// The absolute sample range `[first, first + samples)` the request asks for.
    const fn range(&self) -> (u32, u32) {
        match self {
            Self::Render(r, _) => (r.first_sample, r.samples),
            Self::FinalImage(r, _) => (r.first_sample, r.samples),
        }
    }

    fn dispatch(&self) -> Option<&ExportDispatch> {
        match self {
            Self::Render(_, control) => control.as_deref(),
            Self::FinalImage(_, control) => Some(control),
        }
    }
}

/// Renders one `RenderRequest` on `request.worker` and streams the replies into `accumulator`.
///
/// It connects, performs the mutual-TLS handshake and `HELLO`/`WELCOME`, then sends and streams
/// the request, covering `[request.first_sample, request.first_sample + request.samples)` of
/// `request.scene` at the session's `request.width x request.height` resolution.
///
/// `accumulator` is shared with the caller: [`Accumulator::begin_request`] is called
/// here (synchronously, right before the request is sent -- see
/// `pleochroma_net::client::session`'s module docs on why that ordering matters) and every
/// reply is applied into it as it arrives, under a short-held lock each time so the
/// caller can read a consistent snapshot from another thread at any point.
pub fn spawn_remote_render(
    request: RemoteRenderRequest,
    accumulator: Arc<Mutex<Accumulator>>,
    on_update: impl FnMut(RemoteUpdate) + Send + 'static,
) -> RemoteRenderHandle {
    spawn(
        OneShotRequest::Render(Box::new(request), None),
        accumulator,
        on_update,
    )
}

pub(in crate::bridge) fn spawn_export_render(
    request: RemoteRenderRequest,
    accumulator: Arc<Mutex<Accumulator>>,
    dispatch: Arc<ExportDispatch>,
    on_update: impl FnMut(RemoteUpdate) + Send + 'static,
) -> RemoteRenderHandle {
    spawn(
        OneShotRequest::Render(Box::new(request), Some(dispatch)),
        accumulator,
        on_update,
    )
}

/// [`spawn_remote_render`]'s twin for a `FinalImageRequest` ("final picture only"): the remote
/// renders `[first_sample, first_sample + samples)` and tone-maps it itself.
///
/// Replies are `PROGRESS` heartbeats, one `FINAL_IMAGE` (lands, still encoded, in
/// `accumulator.final_image()`, reported as [`RemoteUpdate::FinalImage`]) and `DONE`; a cancel ends
/// it with `DONE { cancelled: true }` and no picture; a plain worker answers
/// [`RemoteUpdate::Unsupported`].
pub(in crate::bridge) fn spawn_final_image_request(
    request: RemoteFinalImageRequest,
    accumulator: Arc<Mutex<Accumulator>>,
    dispatch: Arc<ExportDispatch>,
    on_update: impl FnMut(RemoteUpdate) + Send + 'static,
) -> RemoteRenderHandle {
    spawn(
        OneShotRequest::FinalImage(Box::new(request), dispatch),
        accumulator,
        on_update,
    )
}

fn spawn(
    request: OneShotRequest,
    accumulator: Arc<Mutex<Accumulator>>,
    on_update: impl FnMut(RemoteUpdate) + Send + 'static,
) -> RemoteRenderHandle {
    let commands = Arc::new(OneShotCommands::default());
    let handle_end = OneShotEnd(Arc::clone(&commands));
    // Owned by the thread: a refused start drops it, which closes the queue.
    let thread_end = OneShotEnd(commands);
    let request_id = request.request_id();
    // Both sides can reach `on_update`, so a refused thread still fails the request.
    let on_update = Arc::new(Mutex::new(on_update));
    let on_refused = Arc::clone(&on_update);

    let started = start_thread("remote-render", move || {
        let thread_end = thread_end;
        let mut on_update = on_update.lock().unwrap_or_else(PoisonError::into_inner);
        let result = run(
            &request,
            &accumulator,
            &thread_end.0,
            &mut *on_update,
            super::LIVENESS_TIMEOUT,
        );
        if let Err(e) = result {
            if e.is_final()
                && let Some(dispatch) = request.dispatch()
            {
                dispatch.note_refused();
            }
            (*on_update)(RemoteUpdate::failed(request_id, &e));
        }
    });
    if let Err(error) = started {
        let mut on_update = on_refused.lock().unwrap_or_else(PoisonError::into_inner);
        (*on_update)(RemoteUpdate::Failed {
            request_id,
            cause: FailureCause::Down(Down::NoAnswer),
            message: refusal_sentence("The remote render could not start", &error),
        });
    }

    RemoteRenderHandle(HandleKind::OneShot(handle_end))
}

/// Whether the request is over before anything was sent: the cutter cancelled it, which is
/// confirmed here, or nobody listens any more.
fn ended_before_sending(
    commands: &OneShotCommands,
    request_id: u32,
    on_update: &mut dyn FnMut(RemoteUpdate),
) -> bool {
    // Asked first, so that a handle that is cancelled and dropped still gets its update.
    if commands.cancelled() {
        on_update(RemoteUpdate::Done {
            request_id,
            cancelled: true,
        });
        return true;
    }
    commands.closed()
}

/// Fails with [`RemoteError::CancelUnacknowledged`] once a `CANCEL` written at
/// `cancel_sent_at` has gone unanswered for [`super::CANCEL_ACK_TIMEOUT`]. Called on
/// every loop pass -- idle polls and non-terminal events alike -- because a heartbeating
/// worker keeps producing the latter and would otherwise never let the silence clock fire.
fn ensure_cancel_acknowledged(cancel_sent_at: Option<Instant>) -> Result<(), RemoteError> {
    let now = Instant::now();
    if super::cancel_ack_overdue(cancel_sent_at, now, super::CANCEL_ACK_TIMEOUT) {
        let waited =
            cancel_sent_at.map_or(Duration::ZERO, |sent| now.saturating_duration_since(sent));
        return Err(RemoteError::CancelUnacknowledged(waited));
    }
    Ok(())
}

/// The checks of a pass on which nothing arrived. Past `deadline` without a sign of life the
/// worker has gone silent, so give up rather than poll a dead connection forever.
fn ensure_still_heard(
    last_event: Instant,
    deadline: Duration,
    cancel_sent_at: Option<Instant>,
) -> Result<(), RemoteError> {
    let silent = Instant::now().saturating_duration_since(last_event);
    if silent > deadline {
        return Err(RemoteError::WorkerSilent(silent));
    }
    ensure_cancel_acknowledged(cancel_sent_at)
}

/// A handshaken connection, the `WELCOME` it holds and the key it is parked under.
struct Conn {
    link: Link,
    welcome: Welcome,
    key: PoolKey,
}

/// The connection [`super::pool`] parked for `request`, when it is still usable. Only a
/// `RenderRequest` takes one.
fn parked_connection(request: &OneShotRequest) -> Option<Conn> {
    if !matches!(request, OneShotRequest::Render(..)) {
        return None;
    }
    let key = PoolKey::of(request.worker());
    let Parked {
        mut link,
        mut welcome,
    } = super::pool::take(&key)?;
    freshen(&mut link, &mut welcome).then_some(Conn { link, welcome, key })
}

/// What [`run_on`] had done by the time it failed -- whether the same request can still
/// be retried unchanged on a fresh connection.
#[derive(Default)]
struct Attempt {
    /// Any stream event arrived: the worker received and started the request.
    events_seen: bool,
    /// A `CANCEL` or contribution was taken off the command queue (and so is lost to a
    /// retry).
    command_taken: bool,
}

/// The one-shot body, with the liveness deadline threaded in as a parameter -- see
/// [`super::LIVENESS_TIMEOUT`]'s own doc comment for why.
///
/// A `RenderRequest` first tries a connection parked by [`super::pool`], which saves the
/// DNS, TCP, TLS and `HELLO`/`WELCOME` of a new one. A pooled connection may have gone stale
/// while idle. If it fails before the worker answered and before any command was consumed,
/// the request is sent again, unchanged, on a fresh connection, so an idle drop never fails
/// a chunk.
///
/// A request that is cancelled or dropped before anything was sent ends without sending.
fn run(
    request: &OneShotRequest,
    accumulator: &Arc<Mutex<Accumulator>>,
    commands: &OneShotCommands,
    on_update: &mut dyn FnMut(RemoteUpdate),
    liveness_timeout: Duration,
) -> Result<(), RemoteError> {
    let request_id = request.request_id();
    if ended_before_sending(commands, request_id, on_update) {
        return Ok(());
    }
    if let Some(conn) = parked_connection(request) {
        let mut attempt = Attempt::default();
        match run_on(
            request,
            conn,
            accumulator,
            commands,
            on_update,
            liveness_timeout,
            &mut attempt,
        ) {
            Err(e) if !attempt.events_seen && !attempt.command_taken => {
                if let Some(dispatch) = request.dispatch() {
                    dispatch.set_dispatched_at(None);
                    // The greeting of the replaced connection says nothing about the next.
                    drop(dispatch.take_found());
                }
                tracing::debug!("pooled connection failed before any reply ({e}); reconnecting");
            }
            other => return other,
        }
    }
    if request.dispatch().is_some_and(ExportDispatch::sealed) {
        return Ok(());
    }
    // Made before the dial: the connection belongs to the route it is opened under.
    let key = PoolKey::of(request.worker());
    let dialed = connect_while(request.worker(), || !commands.stopped());
    // Asked whatever the dial returned: a connection nobody wants is closed again here.
    if ended_before_sending(commands, request_id, on_update) {
        return Ok(());
    }
    let (stream, welcome) = dialed?;
    run_on(
        request,
        Conn {
            link: Link::new(stream),
            welcome,
            key,
        },
        accumulator,
        commands,
        on_update,
        liveness_timeout,
        &mut Attempt::default(),
    )
}

/// Uploads the viewer's reserved-tail `sum` as one `CONTRIBUTION` for a
/// `FinalImageRequest` (a no-op for a plain `RenderRequest` and for a request that reserved
/// no tail). Afterwards it restarts the liveness countdown through `last_event`, and
/// [`take_commands`] goes back to the longer wait for a first event: the last bytes may still
/// sit in the buffers of the system, and the coordinator says nothing while it reads.
fn send_viewer_contribution(
    stream: &mut impl Write,
    request: &OneShotRequest,
    sum: &[glam::Vec3],
    negotiated: PayloadEncoding,
    last_event: &mut Instant,
) -> Result<(), RemoteError> {
    let OneShotRequest::FinalImage(final_request, _) = request else {
        return Ok(());
    };
    let Some(tail) = final_request.reserved_range() else {
        return Ok(());
    };
    // One adaptive link per connection, keyed by the coordinator's address:
    // the upload is encoded for the link speed measured last time and its
    // own blocking write (straight on the TLS socket, no buffering in
    // between) is timed for the next connection.
    let link = super::payload_setting::open_link(&request.worker().address, negotiated);
    pleochroma_net::client::send_contribution_with_link(
        stream,
        request.request_id(),
        tail,
        (final_request.scene.width, final_request.scene.height),
        sum,
        &link,
    )?;
    // Same reset as the `NEED_ASSET` upload: a large upload can
    // legitimately take a while, and the server sends nothing back while
    // it reads it.
    *last_event = Instant::now();
    Ok(())
}

/// Takes every waiting command and writes what it asks for. `false` once nobody listens any
/// more. After a contribution the wait is the one for a first event again.
fn take_commands(
    request: &OneShotRequest,
    stream: &mut RemoteStream,
    negotiated: PayloadEncoding,
    commands: &OneShotCommands,
    attempt: &mut Attempt,
    cancel_sent_at: &mut Option<Instant>,
    (last_event, seen_first_event): (&mut Instant, &mut bool),
) -> Result<bool, RemoteError> {
    while let Some(command) = commands.next() {
        attempt.command_taken = true;
        match command {
            RemoteCommand::Cancel => {
                pleochroma_net::client::send_cancel(stream, request.request_id())?;
                cancel_sent_at.get_or_insert_with(Instant::now);
            }
            // The viewer's reserved-tail sum, uploaded as one `CONTRIBUTION`. Only a
            // `FinalImageRequest` gets one; for a `RenderRequest` this is a no-op.
            RemoteCommand::Contribute(sum) => {
                let mut noted = TransferWriter {
                    inner: &mut *stream,
                    dispatch: request.dispatch(),
                };
                send_viewer_contribution(&mut noted, request, &sum, negotiated, last_event)?;
                *seen_first_event = false;
            }
        }
    }
    Ok(!commands.closed())
}

/// Fails when a clock of the request has run out, else sleeps until a command or data comes,
/// or the next clock runs out.
fn wait_out_silence(
    link: &Link,
    commands: &OneShotCommands,
    last_event: Instant,
    deadline: Duration,
    cancel_sent_at: Option<Instant>,
) -> Result<(), RemoteError> {
    ensure_still_heard(last_event, deadline, cancel_sent_at)?;
    let until = super::next_look(last_event, deadline, cancel_sent_at, link.next_deadline());
    link.wait(commands.wake(), Some(until));
    Ok(())
}

/// Parks or drops the connection of a request that has ended, then reports the end.
fn finish(
    conn: Conn,
    reusable: bool,
    update: Option<RemoteUpdate>,
    on_update: &mut dyn FnMut(RemoteUpdate),
) {
    if reusable {
        super::pool::give_back(conn.key, conn.link, conn.welcome);
    } else {
        drop(conn);
    }
    // The next chunk may start as soon as the update is out.
    if let Some(update) = update {
        on_update(update);
    }
}

/// Sends the HDR map the server asked for and restarts the clocks of the request; returns the
/// moment the map was on the wire.
fn upload_asset(
    ask: &mut AssetAsk,
    link: &mut Link,
    content_hash: &pleochroma_net::messages::ContentHash,
    dispatch: Option<&ExportDispatch>,
) -> Result<Instant, RemoteError> {
    let mut noted = TransferWriter {
        inner: link.stream(),
        dispatch,
    };
    ask.answer(&mut noted, content_hash)
        .map_err(RemoteError::Asset)?;
    let sent = Instant::now();
    if let Some(dispatch) = dispatch {
        dispatch.set_dispatched_at(Some(sent));
    }
    Ok(sent)
}

/// Notes a read that did not finish an event. Only a picture on its way counts as a sign of
/// life: small messages of nobody's request must not keep a silent request alive.
fn heard_reading(link: &Link, dispatch: Option<&ExportDispatch>, last_event: &mut Instant) {
    if link.mid_payload() {
        *last_event = Instant::now();
        if let Some(dispatch) = dispatch {
            dispatch.note_transfer(*last_event);
        }
    }
}

/// [`run`]'s body on one already-handshaken connection. On a clean `DONE` of a
/// `RenderRequest` that was never cancelled the connection is parked in [`super::pool`]
/// for the next request; every other ending drops it.
fn run_on(
    request: &OneShotRequest,
    conn: Conn,
    accumulator: &Arc<Mutex<Accumulator>>,
    commands: &OneShotCommands,
    on_update: &mut dyn FnMut(RemoteUpdate),
    liveness_timeout: Duration,
    attempt: &mut Attempt,
) -> Result<(), RemoteError> {
    let request_id = request.request_id();
    let mut conn = conn;
    let mut coordinator_frame = dispatch_request(request, &mut conn, accumulator, on_update)?;
    let dispatch = request.dispatch();
    if dispatch.is_some_and(ExportDispatch::sealed) {
        return Ok(());
    }
    let Conn {
        mut link,
        mut welcome,
        key,
    } = conn;
    let mut ask = AssetAsk::for_scene(request.scene());
    // Reset right after the request is actually on the wire -- see `LIVENESS_TIMEOUT`'s
    // own doc comment for why the countdown starts from the most recent sign of life,
    // and sending the request counts as one (a fresh TCP+TLS round trip and a write just
    // succeeded), not from whenever this function happened to be called.
    let mut last_event = Instant::now();
    // Whether ANY stream event has been observed yet for this request -- selects
    // `FIRST_EVENT_TIMEOUT` (before) or `liveness_timeout` (after) via
    // `liveness_deadline`. See `FIRST_EVENT_TIMEOUT`'s own doc comment for why the wait
    // for the very first tick needs more slack than every wait after it.
    let mut seen_first_event = false;
    // When the first `CANCEL` went out; a repeated cancel keeps the original stamp so the
    // acknowledgement window never restarts.
    let mut cancel_sent_at: Option<Instant> = None;
    link.attach(commands.wake());
    loop {
        if !take_commands(
            request,
            link.stream(),
            welcome.payload_encoding,
            commands,
            attempt,
            &mut cancel_sent_at,
            (&mut last_event, &mut seen_first_event),
        )? {
            return Ok(());
        }

        let (event, payload) = match link.poll(super::POLL_INTERVAL)? {
            EventPoll::Event(event, payload) => (event, payload),
            EventPoll::Reading => {
                heard_reading(&link, dispatch, &mut last_event);
                ensure_cancel_acknowledged(cancel_sent_at)?;
                continue;
            }
            EventPoll::Quiet => {
                // Nothing arrived within this poll. Not an I/O error (see
                // `RemoteError::WorkerSilent`).
                let deadline = super::liveness_deadline(seen_first_event, liveness_timeout);
                wait_out_silence(&link, commands, last_event, deadline, cancel_sent_at)?;
                continue;
            }
        };
        ensure_cancel_acknowledged(cancel_sent_at)?;
        if event.request_id() == Some(request_id) {
            last_event = Instant::now();
            seen_first_event = true;
            attempt.events_seen = true;
        }

        // The server needs the scene's HDR map before it can start. Answered
        // inline (this thread owns the stream); the upload's own writes are bounded by
        // the socket's write timeout, and the clock restarts once it is on the wire.
        if let StreamEvent::NeedAsset { content_hash } = &event {
            attempt.events_seen = true;
            // A cancelled request uploads nothing.
            if cancel_sent_at.is_none() {
                last_event = upload_asset(&mut ask, &mut link, content_hash, dispatch)?;
                seen_first_event = false;
            }
            continue;
        }
        if let StreamEvent::CapabilityChanged { render } = &event {
            pleochroma_net::client::apply_capability_change(&mut welcome, render.as_ref())?;
        }

        let Some(outcome) = apply_if_open(
            accumulator,
            dispatch,
            &mut coordinator_frame,
            &event,
            payload,
        )?
        else {
            return Ok(());
        };
        note_final_error(dispatch, &event, &outcome);

        let is_done = matches!(outcome, ApplyOutcome::Done { cancelled: false });
        let is_terminal = is_done
            || matches!(
                outcome,
                ApplyOutcome::Done { .. } | ApplyOutcome::WorkerError
            );
        let update = to_remote_update(request_id, &event, outcome);
        if is_terminal {
            // A request that was never cancelled and ended in `DONE` leaves nothing
            // unread on the socket, so the next request can reuse it. A cancelled one,
            // a `FinalImageRequest` (it may still owe a contribution exchange) and an
            // error are not trusted to be that clean.
            let reusable = is_done
                && cancel_sent_at.is_none()
                && matches!(request, OneShotRequest::Render(..));
            finish(Conn { link, welcome, key }, reusable, update, on_update);
            return Ok(());
        }
        if let Some(update) = update {
            on_update(update);
        }
    }
}

fn dispatch_request(
    request: &OneShotRequest,
    conn: &mut Conn,
    accumulator: &Mutex<Accumulator>,
    on_update: &mut dyn FnMut(RemoteUpdate),
) -> Result<Option<CoordinatorFrame>, RemoteError> {
    let request_id = request.request_id();
    let Conn { link, welcome, .. } = conn;
    on_update(RemoteUpdate::Connected {
        request_id,
        info: welcome.clone().into(),
    });
    // Ask before sending, and before the accumulator changes: the handshake advertises what
    // the server renders, so a client never learns a limit by having a request rejected.
    let capability = check_capability(welcome, request.scene())?;

    let dispatch = request.dispatch();
    if let Some(control) = dispatch
        && control.coordinator.is_some_and(|coordinator| {
            coordinator != matches!(capability.backend, Backend::Coordinator { .. })
        })
    {
        control.note_found((capability.clone(), welcome.zoning));
        return Err(RemoteError::BackendChanged);
    }
    {
        let (first_sample, samples) = request.range();
        let mut acc = accumulator.lock().unwrap_or_else(PoisonError::into_inner);
        if dispatch.is_some_and(ExportDispatch::sealed) {
            return Ok(None);
        }
        // Declares the requested range too: a FRAME outside it is a protocol
        // bug and is never summed -- see `Accumulator::begin_request_for_range`. A plain
        // worker's frames are contiguous sub-ranges, so a repeated or reordered one is
        // refused too; a coordinator merges several workers' frames and keeps the plain
        // range check.
        if matches!(capability.backend, Backend::Coordinator { .. }) {
            acc.begin_request_for_range(request_id, first_sample, samples);
        } else {
            acc.begin_request_contiguous(request_id, first_sample, samples);
        }
    }
    let (message, coordinator_frame) = request.wire(capability);
    link.allow(payload_bound(
        request.scene().width,
        request.scene().height,
    ));
    match message {
        WireRequest::Render(render) => pleochroma_net::client::send_render_request_for_peer(
            link.stream(),
            &render,
            welcome.zoning,
        )?,
        WireRequest::FinalImage(image) => {
            pleochroma_net::client::send_final_image_request_for_peer(
                link.stream(),
                &image,
                welcome.zoning,
            )?;
        }
    }
    if let Some(dispatch) = dispatch {
        dispatch.set_dispatched_at(Some(Instant::now()));
    }

    Ok(coordinator_frame)
}

/// Notes on `dispatch` that the server's `ERROR` cannot change, before it becomes an update.
fn note_final_error(
    dispatch: Option<&ExportDispatch>,
    event: &StreamEvent,
    outcome: &ApplyOutcome,
) {
    if let (Some(dispatch), StreamEvent::Error(error), ApplyOutcome::WorkerError) =
        (dispatch, event, outcome)
        && RemoteError::code_is_final(error.code)
    {
        dispatch.note_refused();
    }
}

fn apply_if_open(
    accumulator: &Mutex<Accumulator>,
    dispatch: Option<&ExportDispatch>,
    coordinator_frame: &mut Option<CoordinatorFrame>,
    event: &StreamEvent,
    payload: Option<Vec<u8>>,
) -> Result<Option<ApplyOutcome>, RemoteError> {
    let mut acc = accumulator.lock().unwrap_or_else(PoisonError::into_inner);
    if dispatch.is_some_and(ExportDispatch::sealed) {
        return Ok(None);
    }
    apply_render_event(&mut acc, coordinator_frame, event, payload).map(Some)
}

#[cfg(test)]
mod tests;
