//! What the requests that run on a helper thread share: the write bound they set for
//! themselves, the error reply, and [`serve_while_watching`], which serves the helper while
//! the connection thread watches the socket.
//!
//! A batch session and a live pass each own the connection while they run. The
//! helper's result arrives on a channel the connection thread waits on, so it is seen at once; the
//! socket is looked at only for a short bound in between, as the batch session does. Anything that
//! arrives meanwhile is answered ([`answer_in_flight`]), never dropped.

use pleochroma_net::messages::{ErrorMsg, NetError, StreamEvent};
use std::io::Write;

#[cfg(feature = "adaptive-sampling")]
use super::{LibraryMode, answer_in_flight};
#[cfg(feature = "adaptive-sampling")]
use crate::{
    blocks::thread_start::{ScopedThreadStarter, SystemThreads},
    serve::ReplyWrites,
    stream_emit::{
        HEARTBEAT_INTERVAL, RawPoll, TimeoutCache, TimeoutRead, TimeoutWrite,
        poll_raw_client_message,
    },
};
#[cfg(feature = "adaptive-sampling")]
use pleochroma_net::messages::{ClientMessage, Done, Progress, Stats};
#[cfg(feature = "adaptive-sampling")]
use std::{
    io::Read,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

// The write bound of these requests is `ConnectionTimeouts::request_write`: tighter than the
// connection's standing bound, so a peer that stops reading ends the connection instead of
// hanging it (the bound `stream_emit` applies to a streaming request too). The request puts the
// standing bound back when it ends.

/// How long the connection thread waits for the helper's result before it looks at the socket.
#[cfg(feature = "adaptive-sampling")]
const RESULT_WAIT: Duration = Duration::from_millis(20);

/// How long one look at the socket for a `CANCEL` may block.
#[cfg(feature = "adaptive-sampling")]
const SOCKET_POLL: Duration = Duration::from_millis(5);

impl<C: crate::blocks::clock::Clock> crate::serve::ReplyWrites<C> {
    /// Writes a single event and its payload under one deadline.
    pub(crate) fn event<S: Write + crate::stream_emit::TimeoutWrite>(
        &self,
        stream: &mut S,
        event: &StreamEvent,
        payload: Option<&[u8]>,
    ) -> Result<(), NetError> {
        self.write_event(stream, "event reply", |mut out| {
            pleochroma_net::messages::write_stream_event(&mut out, event, payload)
        })
    }

    /// Writes `StreamEvent::Error` naming `request_id`.
    ///
    /// # Errors
    ///
    /// [`NetError`] when the event cannot be written.
    pub(crate) fn write_error<S: Write + crate::stream_emit::TimeoutWrite>(
        &self,
        stream: &mut S,
        code: u32,
        message: String,
        request_id: u32,
    ) -> Result<(), NetError> {
        self.event(
            stream,
            &StreamEvent::Error(ErrorMsg {
                code,
                message,
                request_id: Some(request_id),
            }),
            None,
        )
    }

    /// The reply to a request that was cancelled: `DONE { cancelled: true }`.
    ///
    /// # Errors
    ///
    /// [`NetError`] when the event cannot be written.
    #[cfg(feature = "adaptive-sampling")]
    pub(super) fn write_cancelled<S: Write + crate::stream_emit::TimeoutWrite>(
        &self,
        stream: &mut S,
        request_id: u32,
    ) -> Result<(), NetError> {
        self.event(
            stream,
            &StreamEvent::Done(Done {
                request_id,
                cancelled: true,
                stats: Stats {
                    samples_done: 0,
                    requested_cadence_ms: 0,
                    effective_cadence_ms: 0,
                    reclaimed_samples: 0,
                },
            }),
            None,
        )
    }
}

/// How [`serve_while_watching`] ended.
#[cfg(feature = "adaptive-sampling")]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Watched<T> {
    /// The helper returned this.
    Done(T),
    /// The helper panicked.
    Panicked,
    /// The peer closed the connection; the helper was cancelled and joined, and nothing is to be
    /// written to the closed connection.
    PeerClosed,
    /// The system refused the helper's thread; the helper has not run.
    NotStarted(String),
}

/// Handles one message that arrived while the helper runs: a `CANCEL` for this request raises
/// the flag; everything else is answered like any message that arrives while a request is in
/// flight ([`answer_in_flight`]: a `PONG`, a refusal naming the request, no silent drop).
#[cfg(feature = "adaptive-sampling")]
fn absorb<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    message: ClientMessage,
    (request_id, cancel): (u32, &AtomicBool),
    replies: &ReplyWrites,
) -> Result<(), NetError> {
    match message {
        ClientMessage::Cancel(cancelled) => {
            if cancelled.request_id == request_id {
                cancel.store(true, Ordering::Relaxed);
            }
            Ok(())
        }
        other => answer_in_flight(stream, other, LibraryMode::Refuse, replies),
    }
}

/// Why the watch loop stopped before the helper finished.
#[cfg(feature = "adaptive-sampling")]
enum Stop {
    Closed,
    Failed(NetError),
}

/// Runs `helper` on its own thread and keeps the connection alive meanwhile: waits on the
/// helper's result, heartbeats `PROGRESS` every [`HEARTBEAT_INTERVAL`] and looks at the socket
/// for a `CANCEL` of `request_id` (which raises `cancel`) or anything else to answer.
///
/// The helper is cancelled (`cancel` raised) and joined before an early end is returned. A
/// thread the system refuses is [`Watched::NotStarted`].
///
/// # Errors
///
/// The transport error that ended the wait (a failed heartbeat, answer or read). A `PONG` or
/// another answer is written through `replies`: one deadline for the whole answer.
#[cfg(feature = "adaptive-sampling")]
pub(super) fn serve_while_watching<S, T, F>(
    stream: &mut S,
    request_id: u32,
    cancel: &AtomicBool,
    helper: F,
    replies: &ReplyWrites,
) -> Result<Watched<T>, NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    T: Send,
    F: FnOnce() -> T + Send,
{
    serve_while_watching_with(&SystemThreads, stream, request_id, cancel, helper, replies)
}

/// [`serve_while_watching`] with the helper's thread started by `starter`.
#[cfg(feature = "adaptive-sampling")]
pub(super) fn serve_while_watching_with<S, T, F>(
    starter: &impl ScopedThreadStarter,
    stream: &mut S,
    request_id: u32,
    cancel: &AtomicBool,
    helper: F,
    replies: &ReplyWrites,
) -> Result<Watched<T>, NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    T: Send,
    F: FnOnce() -> T + Send,
{
    // A test's injected solve failure holds on the thread that traces for it.
    #[cfg(test)]
    let injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::current();
    thread::scope(|scope| {
        let (done, result) = mpsc::channel();
        let traced = move || {
            #[cfg(test)]
            let _injected =
                pleochroma::optics::raytracer::InjectedFieldSolveFailure::inherit(injected);
            let _ = done.send(catch_unwind(AssertUnwindSafe(helper)));
        };
        if let Err(error) = starter.start_scoped(scope, "live-pass", traced) {
            return Ok(Watched::NotStarted(error.to_string()));
        }
        let mut timeouts = TimeoutCache::new();
        let mut last_write = Instant::now();
        let stop = loop {
            match result.recv_timeout(RESULT_WAIT) {
                Ok(Ok(value)) => return Ok(Watched::Done(value)),
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return Ok(Watched::Panicked),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if last_write.elapsed() >= HEARTBEAT_INTERVAL {
                let beat = pleochroma_net::messages::write_stream_event(
                    stream,
                    &StreamEvent::Progress(Progress {
                        request_id,
                        samples_done: 0,
                        rows_done: 0,
                    }),
                    None,
                );
                if let Err(e) = beat {
                    break Stop::Failed(e);
                }
                last_write = Instant::now();
            }
            match poll_raw_client_message(stream, replies, SOCKET_POLL, &mut timeouts) {
                Ok(RawPoll::Pending) => {}
                Ok(RawPoll::Closed) => break Stop::Closed,
                Ok(RawPoll::Message(message)) => {
                    if let Err(e) = absorb(stream, message, (request_id, cancel), replies) {
                        break Stop::Failed(e);
                    }
                }
                Err(e) => break Stop::Failed(e),
            }
        };
        // The helper stops at its next check; the scope joins it before this returns.
        cancel.store(true, Ordering::Relaxed);
        match stop {
            Stop::Closed => Ok(Watched::PeerClosed),
            Stop::Failed(e) => Err(e),
        }
    })
}

/// Allow the complete control frame, the raw frame prefix, then exactly nine pixel bytes.
/// A fresh deadline at the start of the payload would accept more than that.
#[cfg(all(test, feature = "adaptive-sampling"))]
pub(super) fn assert_payload_deadline(
    event: &StreamEvent,
    payload: &[u8],
    write: impl FnOnce(
        &mut crate::test_support::trickle::TricklePeer<'_>,
        &ReplyWrites<&crate::test_support::clock::ManualClock>,
    ) -> Result<(), NetError>,
) {
    use crate::{
        blocks::clock::Clock,
        test_support::{clock::ManualClock, trickle::TricklePeer},
    };
    let mut expected = Vec::new();
    pleochroma_net::messages::write_stream_event(&mut expected, event, Some(payload)).unwrap();
    let payload_start = expected.len() - payload.len();
    let stop = payload_start + 9;
    assert!(stop < expected.len());
    let bound = Duration::from_millis(u64::try_from(stop).unwrap());
    let clock = ManualClock::new();
    let start = clock.now();
    let mut peer = TricklePeer::new(&clock, Duration::from_millis(1), Vec::new());
    let replies = crate::serve::ConnectionTimeouts::default()
        .replies(bound)
        .on_clock(&clock);
    let error = write(&mut peer, &replies).expect_err("the payload cannot finish");
    let NetError::Framing(pleochroma_net::framing::FramingError::Io(error)) = error else {
        panic!("expected a transport error, got {error}");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(clock.now() - start, bound);
    assert_eq!(peer.taken, stop);
    assert_eq!(peer.bytes, expected[..stop]);
    assert_eq!(peer.write_timeout, Some(bound));
}

#[cfg(all(test, feature = "adaptive-sampling"))]
mod tests {
    use super::*;
    use pleochroma_net::messages::Cancel;
    use std::{
        cell::Cell,
        io::{self, Cursor},
        sync::mpsc::Sender,
    };

    /// A scripted peer: reads `input`, then reports "nothing yet" or, when `closes`, the end of
    /// the stream; counts every read and keeps what was written.
    struct Peer {
        input: Cursor<Vec<u8>>,
        closes: bool,
        reads: Cell<u32>,
        out: Vec<u8>,
    }

    impl Peer {
        fn new(messages: &[ClientMessage], closes: bool) -> Self {
            let mut input = Vec::new();
            for message in messages {
                pleochroma_net::messages::write_message(&mut input, message).unwrap();
            }
            Self {
                input: Cursor::new(input),
                closes,
                reads: Cell::new(0),
                out: Vec::new(),
            }
        }
    }

    impl Read for Peer {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads.set(self.reads.get() + 1);
            match self.input.read(buf)? {
                0 if !self.closes && !buf.is_empty() => Err(io::ErrorKind::WouldBlock.into()),
                n => Ok(n),
            }
        }
    }

    impl Write for Peer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.out.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutRead for Peer {
        fn set_read_timeout(&mut self, _duration: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for Peer {
        fn set_write_timeout(&mut self, _duration: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    /// [`super::serve_while_watching`] under the production request write bound.
    fn serve_while_watching<S, T, F>(
        stream: &mut S,
        request_id: u32,
        cancel: &AtomicBool,
        helper: F,
    ) -> Result<Watched<T>, NetError>
    where
        S: Read + Write + TimeoutRead + TimeoutWrite,
        T: Send,
        F: FnOnce() -> T + Send,
    {
        let timeouts = crate::serve::ConnectionTimeouts::default();
        super::serve_while_watching(
            stream,
            request_id,
            cancel,
            helper,
            &timeouts.replies(timeouts.request_write),
        )
    }

    /// A helper that finishes only when told to (or when `cancel` is raised), so a test decides
    /// what the connection thread sees first without any sleeping.
    fn helper_ended_by(
        release: mpsc::Receiver<()>,
        cancel: &AtomicBool,
    ) -> impl FnOnce() -> bool + Send + '_ {
        move || loop {
            if cancel.load(Ordering::Relaxed) {
                return true;
            }
            if release.recv_timeout(Duration::from_millis(1)).is_ok() {
                return false;
            }
        }
    }

    /// A release channel nobody sends on: the helper ends by its `cancel` flag only.
    fn release_now() -> (Sender<()>, mpsc::Receiver<()>) {
        mpsc::channel()
    }

    /// The helper's result is taken from the channel before the socket is looked at: a helper that
    /// has finished costs no socket poll, so a short pass is not delayed by one.
    #[test]
    fn a_finished_helper_is_seen_without_polling_the_socket() {
        let mut peer = Peer::new(&[], false);
        let cancel = AtomicBool::new(false);

        let watched = serve_while_watching(&mut peer, 1, &cancel, || 7_u32).unwrap();

        assert_eq!(watched, Watched::Done(7));
        assert_eq!(peer.reads.get(), 0, "the socket was not read");
    }

    /// A helper panic is reported, not propagated.
    #[test]
    fn a_helper_panic_is_reported_as_panicked() {
        let mut peer = Peer::new(&[], false);
        let cancel = AtomicBool::new(false);

        let watched = serve_while_watching(&mut peer, 1, &cancel, || -> u32 {
            panic!("the tracer failed")
        })
        .unwrap();

        assert_eq!(watched, Watched::Panicked);
    }

    /// A `CANCEL` of this request raises the flag the helper watches; one of another request
    /// does not.
    #[test]
    fn a_cancel_of_this_request_raises_the_flag_and_another_does_not() {
        let (_keep, release) = release_now();
        let cancel = AtomicBool::new(false);
        let mut peer = Peer::new(
            &[
                ClientMessage::Cancel(Cancel { request_id: 99 }),
                ClientMessage::Cancel(Cancel { request_id: 5 }),
            ],
            false,
        );

        let watched =
            serve_while_watching(&mut peer, 5, &cancel, helper_ended_by(release, &cancel)).unwrap();

        assert_eq!(watched, Watched::Done(true), "the helper saw the flag");
        assert!(peer.out.is_empty(), "a cancel needs no reply");
    }

    /// A message that is not a `CANCEL` is answered while the helper runs: a `PING` gets its
    /// `PONG`. The helper ends only on the `CANCEL` behind the ping, so the ping was read first.
    #[test]
    fn a_ping_while_the_helper_runs_gets_its_pong() {
        let (_keep, release) = release_now();
        let cancel = AtomicBool::new(false);
        let mut peer = Peer::new(
            &[
                ClientMessage::Ping { nonce: 4 },
                ClientMessage::Cancel(Cancel { request_id: 5 }),
            ],
            false,
        );

        let watched =
            serve_while_watching(&mut peer, 5, &cancel, helper_ended_by(release, &cancel)).unwrap();

        assert_eq!(watched, Watched::Done(true));
        let (event, _) =
            pleochroma_net::messages::read_stream_event(&mut Cursor::new(peer.out)).unwrap();
        assert_eq!(event, StreamEvent::Pong { nonce: 4 });
    }

    /// A request pipelined behind the one the helper works on is refused at once, in its own
    /// reply family with its id, not queued and not dropped. The helper ends only on the
    /// `CANCEL` behind it, so the request was read first.
    #[test]
    fn a_request_pipelined_while_the_helper_runs_is_refused_with_its_id() {
        use pleochroma_net::messages::{TiltCurvesRequest, TiltCurvesResponse, error_codes};
        let (_keep, release) = release_now();
        let cancel = AtomicBool::new(false);
        let tilt = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
            request_id: 88,
            scene: crate::test_support::tiny_scene(),
            model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        }));
        let mut peer = Peer::new(
            &[tilt, ClientMessage::Cancel(Cancel { request_id: 5 })],
            false,
        );

        let watched =
            serve_while_watching(&mut peer, 5, &cancel, helper_ended_by(release, &cancel)).unwrap();

        assert_eq!(watched, Watched::Done(true));
        let response: TiltCurvesResponse =
            crate::test_support::wire::read_reply(&mut Cursor::new(peer.out));
        let TiltCurvesResponse::Error(error) = response else {
            panic!("expected the tilt envelope's error, got {response:?}");
        };
        assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
        assert_eq!(error.request_id, Some(88));
    }

    /// A peer that closes ends the wait: the helper is cancelled and joined, nothing is written.
    #[test]
    fn a_peer_that_closes_cancels_the_helper_and_nothing_is_written() {
        let (_keep, release) = release_now();
        let cancel = AtomicBool::new(false);
        let mut peer = Peer::new(&[], true);

        let watched =
            serve_while_watching(&mut peer, 5, &cancel, helper_ended_by(release, &cancel)).unwrap();

        assert_eq!(watched, Watched::PeerClosed);
        assert!(cancel.load(Ordering::Relaxed), "the helper was cancelled");
        assert_eq!(peer.out, [] as [u8; 0]);
    }
}

/// Every refusal of the batch, request, HDR and live-pass paths is written by
/// the one `ReplyWrites::write_error`, so they all carry the same bytes.
#[cfg(test)]
mod one_error_writer_tests {
    use pleochroma_net::messages::{ErrorMsg, StreamEvent};

    /// The reply of `write_error` is the `StreamEvent::Error` naming the request, byte for byte
    /// what the direct encoding of that event is. Fails when the writer changes the code, the
    /// text or the request id, or adds a frame.
    #[test]
    fn the_error_reply_is_the_stream_error_event_naming_the_request() {
        let mut written = Vec::new();
        crate::serve::ConnectionTimeouts::default()
            .standing_replies()
            .write_error(&mut written, 7, "no".to_owned(), 41)
            .expect("a vector takes it");
        let mut direct = Vec::new();
        pleochroma_net::messages::write_stream_event(
            &mut direct,
            &StreamEvent::Error(ErrorMsg {
                code: 7,
                message: "no".to_owned(),
                request_id: Some(41),
            }),
            None,
        )
        .expect("a vector takes it");
        assert_eq!(written, direct);
    }

    /// The other connection files build no error event of their own and keep no write bound of
    /// their own: a copy made again would be found here. Fails when one of them constructs the
    /// error message itself or declares a write-timeout constant.
    #[test]
    fn the_connection_files_have_no_error_writer_or_write_bound_of_their_own() {
        let builds = concat!("StreamEvent::Error(", "ErrorMsg");
        let bound = concat!("const WRITE", "_TIMEOUT");
        for (file, source) in [
            ("batch.rs", include_str!("batch.rs")),
            ("requests.rs", include_str!("requests.rs")),
            ("hdr_prepare.rs", include_str!("hdr_prepare.rs")),
            ("live_pass.rs", include_str!("live_pass.rs")),
        ] {
            assert!(
                !source.contains(builds),
                "{file} builds its own error event"
            );
            assert!(!source.contains(bound), "{file} has its own write bound");
        }
        let fn_name = concat!("fn write", "_error");
        for (file, source) in [
            ("batch.rs", include_str!("batch.rs")),
            ("live_pass.rs", include_str!("live_pass.rs")),
        ] {
            assert!(
                !source.contains(fn_name),
                "{file} defines its own error writer"
            );
        }
    }
}
