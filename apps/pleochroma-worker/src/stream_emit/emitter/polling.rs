//! Polling the socket for a pending [`pleochroma_net::messages::ClientMessage`] without
//! blocking the emitter's cadence loop: [`ClientPoll`] is what one poll found, and
//! [`poll_for_client_message`] is the poll itself.

use super::super::{StreamOutcome, StreamSpec, TimeoutCache, TimeoutRead, TimeoutWrite};
use crate::serve::{LibraryMode, ReplyWrites, answer_in_flight};
use pleochroma_net::messages::{ClientMessage, ContributionHeader, NetError, RenderRequest};
use std::{
    io::{Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// What one poll of the socket for a pending [`ClientMessage`] found.
pub(in crate::stream_emit) enum ClientPoll {
    /// Nothing arrived within the poll window -- not necessarily an error.
    Pending,
    /// A `CANCEL` for the request currently streaming.
    Cancelled,
    /// A `CANCEL` for some other `request_id` (e.g. stale, from an already-ended
    /// request), which is not honored; or any other message already answered in place
    /// (refused with `REQUEST_IN_FLIGHT`, or consumed).
    Stale,
    /// The peer closed the connection.
    Closed,
    /// The client's next `RenderRequest`, pipelined ahead of `DONE` for the request
    /// currently streaming -- see [`super::run_stream`]'s doc comment for how this is
    /// handled.
    NextRequest(Box<RenderRequest>),
    /// A `PING` with this nonce: answer with a `PONG` and keep streaming.
    Ping(u64),
    /// Any other message: answered in place by the shared in-flight rule (a request is refused
    /// with `REQUEST_IN_FLIGHT`, an unsolicited asset consumed, pipelined zones kept) and then
    /// counted as stale.
    Other(ClientMessage),
    /// A `CONTRIBUTION` header: read, but its payload frame is NOT. The caller
    /// (`super::run_stream_loop`) must consume the frame (into a reserved
    /// [`super::super::ContributionSlot`], or discard it) before the next poll, or the
    /// stream desyncs.
    Contribution(ContributionHeader),
}

/// What one [`poll_raw_client_message`] found.
pub enum RawPoll {
    /// Nothing arrived within the poll window.
    Pending,
    /// The peer closed the connection.
    Closed,
    /// One whole, decoded message (an `ASSET`'s payload frame is NOT read yet).
    Message(ClientMessage),
}

/// Reads one pending [`ClientMessage`] frame without blocking past `poll_timeout` before
/// its first byte.
///
/// This is the timeout-tolerant read that [`poll_for_client_message`] interprets for a
/// streaming request, and that `crate::assets` uses while it waits for an asset. See
/// [`poll_for_client_message`] for the first-byte and remainder timeout rules and
/// `timeouts`.
///
/// # Errors
///
/// [`NetError`] for a transport error (including a connection that ends inside a frame),
/// a frame over `MAX_CONTROL_FRAME_LEN`, or undecodable bytes.
pub fn poll_raw_client_message<
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: crate::blocks::clock::Clock,
>(
    stream: &mut S,
    replies: &ReplyWrites<C>,
    poll_timeout: Duration,
    timeouts: &mut TimeoutCache,
) -> Result<RawPoll, NetError> {
    // Once a byte has arrived the rest is read under a bounded timeout, not `None`: a stall
    // there is a protocol error, not "nothing new yet".
    let frame = crate::poll::poll_control_frame(
        stream,
        replies,
        poll_timeout,
        super::super::FRAME_REMAINDER_TIMEOUT,
        |stream, timeout| timeouts.apply(stream, timeout),
    );
    let payload = match frame {
        Ok(None) => return Ok(RawPoll::Pending),
        Ok(Some(payload)) => payload,
        Err(pleochroma_net::framing::FramingError::Io(e))
            if e.kind() == std::io::ErrorKind::UnexpectedEof =>
        {
            return Ok(RawPoll::Closed);
        }
        Err(e) => return Err(NetError::Framing(e)),
    };
    Ok(RawPoll::Message(
        pleochroma_net::messages::decode_control_frame(&payload)?,
    ))
}

/// Attempts to read one pending message frame, tolerating a `WouldBlock`/`TimedOut`/
/// `WriteZero` `io::Error` as "nothing pending" rather than a fatal error (see
/// [`pleochroma_net::framing::is_read_timeout`] for why `WriteZero` counts here too).
///
/// Reads the length prefix with a single `read` (not `read_exact`) so a timeout can only
/// land before any byte of a new message has arrived. Once a byte is observed, the rest
/// of that message is read under a bounded timeout ([`super::super::FRAME_REMAINDER_TIMEOUT`])
/// rather than an unbounded blocking read; a timeout there is a protocol error tearing
/// down the connection, since a message already in flight never arriving is itself the
/// anomaly.
///
/// # `timeouts` avoids a redundant `set_read_timeout` on every poll
///
/// `timeouts` (see [`TimeoutCache`]) caches the last read-timeout value actually applied
/// to `stream` through it and skips the underlying `set_read_timeout` call when the
/// requested value is unchanged. On an idle streaming connection this function is called
/// every [`super::EMITTER_POLL`] (20ms) and always asks for the same `poll_timeout`, so without
/// this the socket option would be set ~50 times/s for no behavioral effect; the
/// `FRAME_REMAINDER_TIMEOUT` switch after the first byte still goes through normally,
/// since that value genuinely differs from `poll_timeout`. Owned by [`super::run_stream`] for
/// the life of one request, not shared across requests -- see [`TimeoutCache::new`].
///
/// # Pipelining a `RENDER` ahead of `DONE` is supported
///
/// Whatever bytes arrive here while a request is streaming decode as a tagged
/// [`ClientMessage`] (`Cancel` or `RenderRequest`) rather than being assumed to be
/// `Cancel`. [`ClientPoll::NextRequest`] is how a pipelined request surfaces to
/// [`super::run_stream`], which treats it as an implicit cancel of the request currently
/// streaming (matches how the viewer actually behaves, and removes the `DONE` round
/// trip from the drag-to-render responsiveness path).
pub(in crate::stream_emit) fn poll_for_client_message<
    S: Read + Write + TimeoutRead + TimeoutWrite,
>(
    stream: &mut S,
    replies: &ReplyWrites,
    request_id: u32,
    poll_timeout: Duration,
    timeouts: &mut TimeoutCache,
) -> Result<ClientPoll, NetError> {
    let msg = match poll_raw_client_message(stream, replies, poll_timeout, timeouts)? {
        RawPoll::Pending => return Ok(ClientPoll::Pending),
        RawPoll::Closed => return Ok(ClientPoll::Closed),
        RawPoll::Message(msg) => msg,
    };
    Ok(match msg {
        ClientMessage::Cancel(cancel) if cancel.request_id == request_id => ClientPoll::Cancelled,
        ClientMessage::Cancel(_) => ClientPoll::Stale,
        ClientMessage::RenderRequest(next) => ClientPoll::NextRequest(next),
        ClientMessage::Ping { nonce } => ClientPoll::Ping(nonce),
        // Handed to the caller with its payload frame still unread: only it knows whether
        // this request reserved a contribution slot (see `ClientPoll::Contribution`).
        ClientMessage::Contribution(header) => ClientPoll::Contribution(header),
        // Everything else arrived while this render streams, which owns the connection: the
        // poller answers it ([`answer_polled`]). Nothing is queued.
        other => ClientPoll::Other(other),
    })
}

/// Answers a mid-stream message right away: a `PING` with its `PONG`, anything else by the shared
/// in-flight rule (a request is refused in its own reply family with `REQUEST_IN_FLIGHT` and its
/// id, an unsolicited asset is consumed, pipelined zones are kept for the request behind them; a
/// library request is refused too, this emitter holds no library handle). Every reply is written
/// through `replies`: one deadline for the whole reply, the streaming write bound put back after.
/// Every other poll result passes through unchanged, so [`super::run_stream_loop`] needs no extra
/// arm for it.
fn answer_polled<S, C>(
    stream: &mut S,
    polled: ClientPoll,
    replies: &ReplyWrites<C>,
) -> Result<ClientPoll, NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: crate::blocks::clock::Clock,
{
    match polled {
        ClientPoll::Ping(nonce) => {
            replies.pong(stream, nonce)?;
            Ok(ClientPoll::Ping(nonce))
        }
        ClientPoll::Other(message) => {
            answer_in_flight(stream, message, LibraryMode::Refuse, replies)?;
            Ok(ClientPoll::Stale)
        }
        polled => Ok(polled),
    }
}

/// Routes one `CONTRIBUTION` whose header is already read: into `spec.contribution` when
/// it is this request's own reserved slot, else discarded (a stale or mismatched
/// `request_id`, or a request with no reserved share). Either way the payload frame that
/// follows is consumed, keeping the stream in sync.
///
/// # Errors
///
/// [`NetError`] only for a transport-level failure -- the connection is out of sync and
/// [`super::run_stream_loop`] ends the loop on it, exactly like any other read error.
fn route_contribution<S: Read + Write + TimeoutRead, C: crate::blocks::clock::Clock>(
    stream: &mut S,
    slot: Option<&crate::stream_emit::ContributionSlot>,
    request_id: u32,
    header: ContributionHeader,
    timeouts: &mut TimeoutCache,
    replies: &ReplyWrites<C>,
) -> Result<(), NetError> {
    match slot {
        Some(slot) if header.request_id == request_id => {
            slot.receive(stream, &header, request_id, timeouts)
        }
        _ => {
            // Discard re-arms the reader outside the poll cache.
            *timeouts = TimeoutCache::new();
            replies.discard(stream, &ClientMessage::Contribution(header))
        }
    }
}

/// The mutable loop-control state [`poll_once`] updates for [`super::run_stream_loop`]: whether
/// the client cancelled, whether it closed the connection, and the request it pipelined.
pub(super) struct LoopFlags<'a> {
    pub(super) cancelled: &'a mut bool,
    pub(super) peer_closed: &'a mut bool,
    pub(super) pipelined_next: &'a mut Option<RenderRequest>,
}

/// One [`super::run_stream_loop`] iteration's poll-and-dispatch step: reads whatever's pending
/// on `stream` (`poll_for_client_message`), answers a `PING` or any other message inline
/// ([`answer_polled`]), and applies the result to `flags`/`cancel`. Returns `Some(outcome)` when the loop must break right
/// away (a transport-level failure only -- cancel/close/pipelining instead set `flags`
/// for the caller's own end-of-iteration checks).
pub(super) fn poll_once<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    spec: &StreamSpec<'_>,
    request: &RenderRequest,
    cancel: &Arc<AtomicBool>,
    (timeouts, poll_timeout, replies): (&mut TimeoutCache, Duration, &ReplyWrites),
    flags: &mut LoopFlags<'_>,
) -> Option<Result<StreamOutcome, NetError>> {
    match poll_for_client_message(stream, replies, request.request_id, poll_timeout, timeouts)
        .and_then(|polled| answer_polled(stream, polled, replies))
    {
        Ok(ClientPoll::Cancelled) => {
            cancel.store(true, Ordering::Relaxed);
            *flags.cancelled = true;
        }
        Ok(ClientPoll::NextRequest(next)) => {
            // Implicit cancel-then-queue: discard the unsent buffer like an explicit
            // CANCEL, and remember `next` for the caller.
            cancel.store(true, Ordering::Relaxed);
            *flags.cancelled = true;
            *flags.pipelined_next = Some(*next);
        }
        Ok(ClientPoll::Closed) => {
            cancel.store(true, Ordering::Relaxed);
            *flags.peer_closed = true;
        }
        // Routed into this request's reserved slot, or discarded -- see `route_contribution`.
        Ok(ClientPoll::Contribution(header)) => {
            if let Err(e) = route_contribution(
                stream,
                spec.contribution,
                request.request_id,
                header,
                timeouts,
                replies,
            ) {
                cancel.store(true, Ordering::Relaxed);
                return Some(Err(e));
            }
        }
        // A PING or another message was already answered by `answer_polled` above.
        Ok(
            ClientPoll::Pending | ClientPoll::Stale | ClientPoll::Ping(_) | ClientPoll::Other(_),
        ) => {}
        Err(e) => {
            cancel.store(true, Ordering::Relaxed);
            return Some(Err(e));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        blocks::clock::Clock,
        serve::ConnectionTimeouts,
        test_support::{clock::ManualClock, trickle::TricklePeer},
    };

    #[test]
    fn a_stale_contribution_is_discarded_under_one_payload_deadline() {
        use std::{
            io,
            net::{TcpListener, TcpStream},
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        pleochroma_net::framing::write_frame(&mut client, &[0; 12]).unwrap();
        // Simulate time passing inside a TLS read. The socket clock is already past the
        // discard budget when the first raw read is attempted, with a whole frame ready.
        let clock = ManualClock::new();
        let socket_clock = Arc::new(ManualClock::new());
        socket_clock.advance(Duration::from_secs(120));
        let mut socket =
            crate::serve::PreHelloSocket::with_clock(server, clock.now(), socket_clock);
        socket.end_deadline();
        let header = ContributionHeader {
            request_id: 1,
            first_sample: 0,
            samples: 1,
            width: 1,
            height: 1,
            encoding: pleochroma_net::messages::PayloadEncoding::Raw,
            payload_len: 12,
            raw_len: 12,
        };
        let replies = ConnectionTimeouts::default()
            .standing_replies()
            .on_clock(&clock);
        let error = route_contribution(
            &mut socket,
            None,
            2,
            header,
            &mut TimeoutCache::new(),
            &replies,
        )
        .expect_err("the raw payload read is past its absolute deadline");
        assert!(
            matches!(error, NetError::Framing(pleochroma_net::framing::FramingError::Io(e))
            if e.kind() == io::ErrorKind::TimedOut)
        );
        assert!(socket.deadline().is_none());
        assert_eq!(
            pleochroma_net::framing::read_frame(&mut socket).unwrap(),
            [0; 12]
        );
    }

    /// A `PING` that arrives while a render streams is answered under one deadline for the whole
    /// `PONG`, and the streaming write bound (7 s here, not the standing 5 s) is put back. Fails
    /// when `answer_polled` writes the `PONG` without `ReplyWrites::pong` (a write timeout that
    /// restarts with every write never ends).
    #[test]
    fn a_mid_stream_pong_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_reply() {
        let clock = ManualClock::new();
        let started = clock.now();
        let bound = Duration::from_secs(5);
        let streaming = Duration::from_secs(7);
        let replies = ConnectionTimeouts::all(bound)
            .replies(streaming)
            .on_clock(&clock);
        let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());

        let Err(error) = answer_polled(&mut peer, ClientPoll::Ping(3), &replies) else {
            panic!("the deadline of the reply ends the write");
        };

        assert!(error.to_string().contains("deadline exceeded"), "{error}");
        assert_eq!(
            clock.now() - started,
            bound,
            "ended at the deadline, no later"
        );
        assert_eq!(peer.taken, 5, "one byte per second until the deadline");
        assert_eq!(
            peer.write_timeout,
            Some(streaming),
            "the streaming bound is back"
        );
    }
}
