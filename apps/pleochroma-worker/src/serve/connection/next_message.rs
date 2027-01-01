//! Reading and sorting the next message of a request loop.
//!
//! [`NextRequest`] is a request the loop must serve, [`read_next_message`] waits for one, and
//! [`classify_message`] sorts one message that is already in hand: the request loop's own reads
//! and a batch session's hand-back of a message that arrived during its idle linger both end
//! there.

use super::handle_non_render_message;
use crate::{
    blocks::clock::{Clock, SystemClock},
    coordinator::{self, CapabilityWatch},
    serve::{ConnectionTimeouts, library::LibraryHandle},
    stream_emit::{TimeoutRead, TimeoutWrite},
};
use pleochroma_net::{
    framing::FramingError,
    messages::{
        BatchRenderRequest, ClientMessage, FinalImageRequest, JobRequest, LivePassRequest,
        NetError, PatternScoreRequest, RenderRequest, RiRangeRequest, TiltCurvesRequest,
    },
};
use std::{
    io::{self, Read, Write},
    time::Duration,
};

/// What [`read_next_message`] found once it stopped reading. `Cancel`/`Library`/`Ping`
/// are fully handled inline before this ever returns, so this enum only carries the
/// request kinds that end the read loop.
pub(super) enum NextRequest {
    Render(RenderRequest),
    TiltCurves(TiltCurvesRequest),
    RiRange(RiRangeRequest),
    PatternScore(PatternScoreRequest),
    FinalImage(FinalImageRequest),
    Batch(BatchRenderRequest),
    Job(Box<JobRequest>),
    LivePass(Box<LivePassRequest>),
}

impl NextRequest {
    /// Whether the reply is a run of `StreamEvent`s (a render stream, a final image, a batch,
    /// a live pass), as opposed to one response message (tilt curves, an RI range,
    /// pattern figures, a job).
    pub(super) const fn is_answered_with_events(&self) -> bool {
        match self {
            Self::Render(_) | Self::FinalImage(_) | Self::Batch(_) | Self::LivePass(_) => true,
            Self::TiltCurves(_) | Self::RiRange(_) | Self::PatternScore(_) | Self::Job(_) => false,
        }
    }

    /// The `request_id` the client addressed this request (and the zones sent ahead of it) by;
    /// `None` for a job, which has none.
    pub(super) const fn request_id(&self) -> Option<u32> {
        match self {
            Self::Render(r) => Some(r.request_id),
            Self::TiltCurves(r) => Some(r.request_id),
            Self::RiRange(r) => Some(r.request_id),
            Self::PatternScore(r) => Some(r.request_id),
            Self::FinalImage(r) => Some(r.request_id),
            Self::Batch(r) => Some(r.request_id),
            Self::LivePass(r) => Some(r.request_id),
            Self::Job(_) => None,
        }
    }
}

/// Sorts one message: a request becomes <code>Some([NextRequest])</code>; every other kind is
/// handled here and gives `None`.
///
/// `Ping` is answered with a `PONG`, a `ZoningPayload` is stashed for the request that follows,
/// an `Asset` or `Contribution` has its payload frame discarded to keep the stream in sync
/// (under a deadline of its own, whatever read timeout the previous reader left on the socket),
/// and `Cancel` and `Library` go to [`handle_non_render_message`].
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure while answering or discarding.
pub(super) fn classify_message<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    message: ClientMessage,
    db: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
) -> Result<Option<NextRequest>, NetError> {
    classify_message_on(stream, message, db, timeouts, SystemClock)
}

/// [`classify_message`] with the deadline of the replies written here read against `clock`.
pub(super) fn classify_message_on<S, C>(
    stream: &mut S,
    message: ClientMessage,
    db: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
    clock: C,
) -> Result<Option<NextRequest>, NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: Clock,
{
    // Between requests the standing write bound is the one armed.
    let replies = timeouts.replies(timeouts.standing_write).on_clock(clock);
    Ok(match message {
        ClientMessage::RenderRequest(r) => Some(NextRequest::Render(*r)),
        ClientMessage::TiltCurvesRequest(r) => Some(NextRequest::TiltCurves(*r)),
        ClientMessage::RiRangeRequest(r) => Some(NextRequest::RiRange(*r)),
        ClientMessage::PatternScore(r) => Some(NextRequest::PatternScore(*r)),
        ClientMessage::FinalImageRequest(r) => Some(NextRequest::FinalImage(*r)),
        ClientMessage::BatchRenderRequest(r) => Some(NextRequest::Batch(*r)),
        ClientMessage::Job(request) => Some(NextRequest::Job(request)),
        ClientMessage::LivePassRequest(request) => Some(NextRequest::LivePass(request)),
        ClientMessage::Ping { nonce } => {
            replies.pong(stream, nonce)?;
            None
        }
        // The zones of the request that follows: kept for it.
        ClientMessage::ZoningPayload(payload) => {
            crate::serve::zoning::stash(*payload);
            None
        }
        // An asset nobody asked for, or a stray contribution (e.g. arriving after its
        // request's own DONE): consume its payload frame to stay in sync.
        unrequested @ (ClientMessage::Asset(_) | ClientMessage::Contribution(_)) => {
            replies.discard(stream, &unrequested)?;
            None
        }
        other @ (ClientMessage::Cancel(_) | ClientMessage::Library(_)) => {
            handle_non_render_message(stream, &other, db, &replies)?;
            None
        }
    })
}

/// Reads the next message off `stream`: blocking, or -- on a coordinator viewer
/// connection (`watch`) -- polling so capacity changes go out while it waits (see
/// [`coordinator::read_message_watching`]). Dispatches `Cancel`/`Library`/`Ping` inline
/// and keeps reading; only a request ends the wait (see [`NextRequest`]).
///
/// Every wait starts with the connection's standing write bound re-armed
/// (`timeouts.standing_write`): the request served before it may have restored a
/// blocking one, and the replies written here (a `PONG`, a library answer) must not hang on a
/// peer that stopped reading. A connection with a library idles for `timeouts.idle_read`.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure (including a connection that ends
/// inside a frame, or a joined worker's connection that heard nothing from its coordinator for
/// [`crate::join::JOIN_IDLE_TIMEOUT`]: that one was lost, not closed). `Ok(None)` (not an error)
/// for a clean EOF between messages, and for a connection with a library that sent nothing for
/// `timeouts.idle_read`, which is closed with a logged reason.
pub(super) fn read_next_message<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    db: Option<&LibraryHandle>,
    mut watch: Option<&mut CapabilityWatch>,
    timeouts: &ConnectionTimeouts,
) -> Result<Option<NextRequest>, NetError> {
    let idle = idle_deadline(db.is_some(), timeouts);
    loop {
        timeouts.arm_standing_write(stream);
        let msg = match wait_for_message(
            stream,
            idle,
            db.is_some(),
            watch.as_deref_mut(),
            &timeouts.standing_replies(),
        )? {
            Arrived::Message(msg) => msg,
            Arrived::Closed => return Ok(None),
            Arrived::Idle => {
                tracing::info!(
                    "closing a connection that sent nothing for {} s (idle timeout)",
                    idle.as_secs()
                );
                return idle_end(db.is_some(), idle);
            }
        };
        if let Some(next) = classify_message(stream, msg, db, timeouts)? {
            return Ok(Some(next));
        }
    }
}

/// The deadline a wait for the next message is armed with: `timeouts.idle_read` on a connection
/// with a library; on a `join`ed worker's, which has none, the shorter coordinator-liveness
/// deadline of its own stream ([`crate::join::JOIN_IDLE_TIMEOUT`]).
pub(super) const fn idle_deadline(has_library: bool, timeouts: &ConnectionTimeouts) -> Duration {
    if has_library {
        timeouts.idle_read
    } else {
        crate::join::JOIN_IDLE_TIMEOUT
    }
}

/// What came of one wait for the next message.
enum Arrived {
    Message(ClientMessage),
    /// The peer closed the connection between two messages.
    Closed,
    /// Nothing arrived within the idle deadline.
    Idle,
}

/// How a connection ends when the idle deadline passed: a connection with a library closes
/// cleanly; a joined worker's was lost (the coordinator stopped answering), which is an error so
/// the join loop reports it as such and not as the coordinator closing the connection.
fn idle_end(has_library: bool, idle: Duration) -> Result<Option<NextRequest>, NetError> {
    if has_library {
        return Ok(None);
    }
    Err(NetError::Framing(FramingError::Io(io::Error::new(
        io::ErrorKind::TimedOut,
        format!("the coordinator sent nothing for {} s", idle.as_secs()),
    ))))
}

/// Waits for the peer's next message for at most `idle` before its first byte.
///
/// On a coordinator viewer connection (`watch`) it polls so capacity changes go out meanwhile
/// ([`coordinator::read_message_watching`]). The wait begins on `idle` and a frame that has begun
/// is read under [`crate::stream_emit::FRAME_REMAINDER_TIMEOUT`]: a timeout inside a frame is an
/// error, never an idle close. The read timeout is left as a payload reader expects it: `idle` on
/// a connection with a library, the stream's own deadline on a joined worker's.
fn wait_for_message<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    idle: Duration,
    has_library: bool,
    watch: Option<&mut CapabilityWatch>,
    replies: &crate::serve::ReplyWrites,
) -> Result<Arrived, NetError> {
    let read = if let Some(watch) = watch {
        coordinator::read_message_watching(stream, watch, idle, replies)
            .map(|message| message.map_or(Arrived::Closed, Arrived::Message))
    } else {
        let frame = crate::poll::poll_control_frame(
            stream,
            replies,
            idle,
            crate::stream_emit::FRAME_REMAINDER_TIMEOUT,
            TimeoutRead::set_read_timeout,
        );
        // A joined worker's stream maps "no timeout" to its own liveness deadline, which must
        // stay in force; a library connection stays on the idle one.
        let _ = stream.set_read_timeout(has_library.then_some(idle));
        match frame {
            Ok(None) => Ok(Arrived::Idle),
            Ok(Some(payload)) => {
                pleochroma_net::messages::decode_control_frame(&payload).map(Arrived::Message)
            }
            Err(e) => Err(NetError::Framing(e)),
        }
    };
    match read {
        Err(NetError::Framing(FramingError::Io(e))) if e.kind() == io::ErrorKind::UnexpectedEof => {
            Ok(Arrived::Closed)
        }
        Err(NetError::Framing(FramingError::Io(e))) if coordinator::is_idle_timeout(&e) => {
            Ok(Arrived::Idle)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::discard::{DISCARD_BASE, DISCARD_MIN_RATE},
        *,
    };
    use pleochroma_net::{
        framing::IDLE_READ_TIMEOUT,
        messages::{AssetHeader, Cancel},
    };
    use std::io::Cursor;

    /// A scripted connection: reads what `input` holds, then reports a stalled peer
    /// (`WouldBlock`) or end of file, and records every timeout armed on it.
    struct Scripted {
        input: Cursor<Vec<u8>>,
        stalls: bool,
        read_timeouts: Vec<Option<Duration>>,
        write_timeouts: Vec<Option<Duration>>,
        /// The read timeout in force at each read.
        reads_under: Vec<Option<Duration>>,
    }

    impl Scripted {
        fn new(input: Vec<u8>, stalls: bool) -> Self {
            Self {
                input: Cursor::new(input),
                stalls,
                read_timeouts: Vec::new(),
                write_timeouts: Vec::new(),
                reads_under: Vec::new(),
            }
        }
    }

    impl Read for Scripted {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads_under
                .push(self.read_timeouts.last().copied().flatten());
            match self.input.read(buf)? {
                0 if self.stalls && !buf.is_empty() => Err(io::ErrorKind::WouldBlock.into()),
                n => Ok(n),
            }
        }
    }

    impl Write for Scripted {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutRead for Scripted {
        fn set_read_timeout(&mut self, duration: Option<Duration>) -> io::Result<()> {
            self.read_timeouts.push(duration);
            Ok(())
        }
    }

    impl TimeoutWrite for Scripted {
        fn set_write_timeout(&mut self, duration: Option<Duration>) -> io::Result<()> {
            self.write_timeouts.push(duration);
            Ok(())
        }
    }

    /// The payload of an `ASSET` nobody asked for is read under a deadline the discard arms
    /// itself: a viewer that stalls after the header gets a `TimedOut` error and the socket
    /// was never left on whatever the previous reader armed (a blocking read).
    #[test]
    fn an_unrequested_payload_is_read_under_a_deadline_it_arms_itself() {
        let mut wire = Scripted::new(Vec::new(), true);
        let header = AssetHeader {
            content_hash: [0; 32],
            len: 4096,
        };

        let result = classify_message(
            &mut wire,
            ClientMessage::Asset(header),
            None,
            &ConnectionTimeouts::default(),
        );

        let error = match result {
            Err(NetError::Framing(FramingError::Io(e))) => e,
            Err(other) => panic!("a stalled payload is an I/O error, got {other:?}"),
            Ok(_) => panic!("a stalled payload must fail"),
        };
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(
            !wire.read_timeouts.is_empty(),
            "the discard armed a read timeout before it read"
        );
        let limit = DISCARD_BASE + Duration::from_secs(1);
        assert!(
            wire.read_timeouts
                .iter()
                .all(|armed| armed.is_some_and(|armed| armed <= limit)),
            "every read of a small payload is bounded by its exchange budget: {:?}",
            wire.read_timeouts
        );
    }

    /// The budget of a payload grows with its size at [`DISCARD_MIN_RATE`], so a legitimate slow
    /// link is not cut off while a trickle is.
    #[test]
    fn the_discard_budget_grows_with_the_payload() {
        let mut wire = Scripted::new(Vec::new(), true);
        let header = AssetHeader {
            content_hash: [0; 32],
            len: u32::try_from(DISCARD_MIN_RATE * 600).expect("fits"),
        };

        let _ = classify_message(
            &mut wire,
            ClientMessage::Asset(header),
            None,
            &ConnectionTimeouts::default(),
        );

        let first = wire.read_timeouts[0].expect("a timeout is armed");
        assert!(
            first > DISCARD_BASE + Duration::from_secs(500),
            "600 s of payload time were granted, got {first:?}"
        );
    }

    /// The deadline a wait is armed with is the one the connection's stream applies: the library
    /// connection's idle deadline, the joined worker's coordinator-liveness one.
    #[test]
    fn the_idle_deadline_logged_is_the_one_armed_for_the_connection() {
        let timeouts = ConnectionTimeouts::default();
        assert_eq!(idle_deadline(true, &timeouts), IDLE_READ_TIMEOUT);
        assert_eq!(
            idle_deadline(false, &timeouts),
            crate::join::JOIN_IDLE_TIMEOUT
        );
        let short = ConnectionTimeouts::default().with_idle_read(Duration::from_millis(5));
        assert_eq!(idle_deadline(true, &short), Duration::from_millis(5));
        let mut wire = Scripted::new(Vec::new(), true);
        let _ = read_next_message(&mut wire, None, None, &timeouts);
        assert_eq!(
            wire.read_timeouts.first(),
            Some(&Some(crate::join::JOIN_IDLE_TIMEOUT)),
            "the wait of a joined worker is armed with its own deadline"
        );
    }

    /// The line that reports an idle close names the seconds that were armed for that
    /// connection. Fails when the log prints another deadline than the wait used.
    #[test]
    fn the_idle_close_logs_the_seconds_it_armed() {
        let dir = crate::test_support::TempDir::new("idle-log");
        let path = dir.path().join("library.sqlite");
        let database =
            pleochroma_vault::db::sqlite::Database::new(Some(path.to_str().unwrap())).unwrap();
        let library = LibraryHandle::open(database);
        let timeouts = ConnectionTimeouts::default().with_idle_read(Duration::from_secs(7));
        let mut wire = Scripted::new(Vec::new(), true);

        let ((), log) = crate::test_support::log_capture::captured(|| {
            let next = read_next_message(&mut wire, Some(&library), None, &timeouts);
            assert!(next.expect("a clean end").is_none());
        });

        assert!(log.contains("sent nothing for 7 s"), "{log}");
        assert_eq!(
            wire.read_timeouts.first(),
            Some(&Some(Duration::from_secs(7)))
        );
    }

    /// A joined worker whose coordinator goes silent has lost the connection: the end is an
    /// error (the join loop reports "lost"), not the `Ok(None)` of a clean close.
    #[test]
    fn a_joined_workers_idle_deadline_ends_as_an_error_not_a_clean_close() {
        let mut wire = Scripted::new(Vec::new(), true);

        let result = read_next_message(&mut wire, None, None, &ConnectionTimeouts::default());

        match result {
            Err(NetError::Framing(FramingError::Io(e))) => {
                assert_eq!(e.kind(), io::ErrorKind::TimedOut);
            }
            Err(other) => panic!("an idle deadline is a timed-out I/O error, got {other:?}"),
            Ok(_) => panic!("a silent coordinator must not read as a clean close"),
        }
    }

    /// A connection with a library that sends nothing is closed cleanly.
    #[test]
    fn a_library_connection_that_sends_nothing_is_closed_cleanly() {
        let dir = crate::test_support::TempDir::new("idle-library");
        let path = dir.path().join("library.sqlite");
        let database =
            pleochroma_vault::db::sqlite::Database::new(Some(path.to_str().unwrap())).unwrap();
        let library = LibraryHandle::open(database);
        let mut wire = Scripted::new(Vec::new(), true);

        let next = read_next_message(
            &mut wire,
            Some(&library),
            None,
            &ConnectionTimeouts::default(),
        )
        .expect("a clean end");

        assert!(next.is_none());
    }

    /// A timeout in the middle of a frame is a failure, not an idle close.
    #[test]
    fn a_timeout_inside_a_frame_is_an_error_not_an_idle_close() {
        let mut bytes = Vec::new();
        pleochroma_net::messages::write_message(
            &mut bytes,
            &ClientMessage::Cancel(Cancel { request_id: 1 }),
        )
        .expect("a cancel is written");
        bytes.truncate(bytes.len() - 1);
        let mut wire = Scripted::new(bytes, true);

        let result = read_next_message(&mut wire, None, None, &ConnectionTimeouts::default());

        assert!(
            matches!(result, Err(NetError::Framing(FramingError::Io(_)))),
            "a frame that stalls half way is an I/O error, not Ok(None)"
        );
    }

    /// A request handler may leave a short read timeout behind (the `CANCEL` poll of an
    /// analysis does): the next wait replaces it before it reads, with the idle deadline of a
    /// library connection or of a joined worker, and leaves the latter on the stream's own
    /// deadline (`None`) afterwards.
    #[test]
    fn a_short_read_timeout_left_behind_is_replaced_before_the_next_read() {
        let left_behind = Some(Duration::from_millis(5));
        let timeouts = ConnectionTimeouts::default().with_idle_read(Duration::from_secs(7));
        let dir = crate::test_support::TempDir::new("left-behind");
        let path = dir.path().join("library.sqlite");
        let database =
            pleochroma_vault::db::sqlite::Database::new(Some(path.to_str().unwrap())).unwrap();
        let library = LibraryHandle::open(database);

        let mut wire = Scripted::new(Vec::new(), true);
        wire.set_read_timeout(left_behind).expect("armed");
        let next = read_next_message(&mut wire, Some(&library), None, &timeouts);
        assert!(next.expect("a clean end").is_none());
        assert_eq!(wire.reads_under.first(), Some(&Some(timeouts.idle_read)));
        assert_eq!(wire.read_timeouts.last(), Some(&Some(timeouts.idle_read)));

        let mut wire = Scripted::new(Vec::new(), true);
        wire.set_read_timeout(left_behind).expect("armed");
        assert!(read_next_message(&mut wire, None, None, &timeouts).is_err());
        assert_eq!(
            wire.reads_under.first(),
            Some(&Some(crate::join::JOIN_IDLE_TIMEOUT))
        );
        assert_eq!(wire.read_timeouts.last(), Some(&None));
    }

    /// Every wait for the next message re-arms the standing write bound, so the replies written
    /// meanwhile (`PONG`, a library answer) cannot hang on a peer that stopped reading.
    #[test]
    fn every_wait_for_a_message_arms_the_standing_write_timeout() {
        let mut input = Vec::new();
        pleochroma_net::messages::write_message(
            &mut input,
            &ClientMessage::Cancel(Cancel { request_id: 1 }),
        )
        .expect("a cancel is written");
        let mut wire = Scripted::new(input, false);

        let timeouts = ConnectionTimeouts::default().with_standing_write(Duration::from_secs(7));

        let next = read_next_message(&mut wire, None, None, &timeouts).expect("a clean end");

        assert!(next.is_none(), "end of file ends the loop");
        assert!(
            wire.write_timeouts.len() >= 2,
            "armed once per wait: {:?}",
            wire.write_timeouts
        );
        assert!(
            wire.write_timeouts
                .iter()
                .all(|armed| *armed == Some(timeouts.standing_write)),
            "never blocking: {:?}",
            wire.write_timeouts
        );
    }
}
