//! The relay of a viewer request that one joined worker answers whole: `LIVE_PASS_REQUEST` on a
//! coordinator without a render lane of its own.
//!
//! The request goes to ONE idle joined worker under a coordinator-local id and the worker's reply
//! is relayed under the viewer's `request_id`. What differs between relayed kinds is a [`Kind`]:
//! the words of its refusals and which event is its result.
//!
//! # Cancelled is not gone
//!
//! A viewer `CANCEL` is passed on as the worker's `CANCEL` and the viewer stays connected: it
//! receives the worker's terminal event (a cancelled `DONE`, or the finished result) and, if the
//! worker is lost meanwhile, `ALL_WORKERS_LOST`. Only a hang-up, a failed viewer poll or a viewer
//! write that fails or outlasts the viewer write bound makes the viewer gone, after which
//! nothing is written to it ([`ViewerLink`]).
//!
//! # Bounds
//!
//! The worker's frames are read under [`RELAY_PAYLOAD_BOUND`] (the viewer's own limit), every
//! write to the viewer under the viewer write bound, and one poll of the viewer for a `CANCEL`
//! under a total budget (`budget`): a viewer that trickles a control frame byte by byte cannot
//! hold the poll (and with it the worker's silence clock) for longer than that budget.

use super::{
    LaneNeed, LaneTimeouts, ViewerSession, WorkerConn, WorkerHandle,
    budget::budgeted,
    forward::wait_for_idle_worker,
    lanes::{POLL, PatientReader, WRITE_TIMEOUT},
};
use crate::{
    serve::{CancelPoll, LibraryMode, ReplyWrites, poll_for_cancel},
    stream_emit::{TimeoutRead, TimeoutWrite},
};
use pleochroma_net::{
    framing::FramingError,
    messages::{Done, ErrorMsg, NetError, Preparing, Progress, StreamEvent, error_codes},
};
use std::{
    cell::{Cell, RefCell},
    io::{Read, Write},
    time::Duration,
};

/// How long a request waits for an idle joined worker.
pub(super) const WORKER_WAIT: Duration = Duration::from_secs(5);

/// A joined worker's deadlines: it heartbeats at least every 2 s while tracing, so the silence
/// limit is the usual 8 s; the first reply may take longer (scene upload, a cold GPU).
pub(super) const RELAY_TIMEOUTS: LaneTimeouts = LaneTimeouts {
    first_event: Duration::from_secs(30),
    liveness: Duration::from_secs(8),
    cancel_wait: Duration::from_secs(10),
};

/// The most one relayed payload frame may carry: a `LIVE_PASS` frame is at most
/// 96 MiB, the limit the viewer reads it under.
pub(super) const RELAY_PAYLOAD_BOUND: u32 = 96 << 20;

/// What differs between the relayed request kinds.
pub(super) struct Kind {
    /// What the worker could not do, for the viewer's error: "trace the live pass".
    pub task: &'static str,
    /// What was lost with the worker, for the viewer's error: "the joined worker tracing the
    /// live pass".
    pub lost: &'static str,
    /// Relabels the kind's result event under `request_id`, or `None` when `event` is not this
    /// kind's result.
    pub result: fn(&StreamEvent, u32) -> Option<StreamEvent>,
}

/// The ids of one relayed request.
#[derive(Clone, Copy)]
pub(super) struct Ids {
    /// The viewer's `request_id`, which its events are relayed under.
    pub viewer: u32,
    /// The coordinator-local id the worker answers under.
    pub local: u32,
}

/// Whether the viewer can still be written to, and whether it asked to cancel.
#[derive(Default)]
pub(super) struct ViewerLink {
    /// A hang-up or a failed write: nothing more is written to the viewer.
    gone: Cell<bool>,
    /// The viewer sent `CANCEL` (passed on to the worker); it is still connected.
    cancelled: Cell<bool>,
    /// A write to the viewer failed or outlasted the write bound: the viewer is open but stopped
    /// reading, and its connection ends with the request.
    write_failed: Cell<bool>,
}

impl ViewerLink {
    pub(super) const fn is_gone(&self) -> bool {
        self.gone.get()
    }
}

/// Checks out an idle worker that takes the request, waiting up to [`WORKER_WAIT`]. With none,
/// the viewer is told (`NO_RENDER_CAPACITY`) and `Ok(None)` comes back.
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection while answering the refusal.
pub(super) fn checkout_or_refuse<S: Write + TimeoutWrite>(
    stream: &mut S,
    session: &ViewerSession,
    need: LaneNeed,
    request_id: u32,
    what: &str,
) -> Result<Option<WorkerHandle>, NetError> {
    let handle = session.coordinator.registry().and_then(|registry| {
        wait_for_idle_worker(registry, WORKER_WAIT, |info| need.accepts(info))
    });
    if handle.is_none() {
        session.timeouts.standing_replies().write_error(
            stream,
            error_codes::NO_RENDER_CAPACITY,
            format!(
                "no idle joined worker to {what}, and this coordinator has no own render lane \
                 (--render)"
            ),
            request_id,
        )?;
    }
    Ok(handle)
}

/// Write side of the checked-out worker. The request, including the zones sent before it,
/// shares one deadline. Once it is sent the reader polls for cancellation again.
struct Upload<'a>(&'a mut dyn WorkerConn);

impl Write for Upload<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl TimeoutWrite for Upload<'_> {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.0.set_timeouts(Some(POLL), duration)
    }

    fn set_reply_timeout(
        &mut self,
        deadline: std::time::Instant,
        left: Option<Duration>,
    ) -> std::io::Result<()> {
        self.0.arm_until(deadline, left.unwrap_or_default())
    }
}

fn send_to_worker<C: crate::blocks::clock::Clock>(
    conn: &mut dyn WorkerConn,
    replies: &ReplyWrites<C>,
    send: impl FnOnce(&mut dyn Write) -> Result<(), String>,
) -> Result<(), String> {
    replies.write_event(&mut Upload(conn), "relayed request", send)?;
    conn.set_timeouts(Some(POLL), Some(WRITE_TIMEOUT))
        .map_err(|e| e.to_string())
}

/// Sends the request to `handle`'s worker (`send` writes it) and relays the reply to the viewer;
/// a viewer `CANCEL` or hang-up is passed on as the worker's `CANCEL`.
///
/// Every write to the viewer is bounded by the write bound `replies` restores (the connection's
/// request write bound, `ConnectionTimeouts::request_write`), and a message the viewer sends
/// meanwhile is answered through `replies`. Leaves the viewer's write timeout at that bound and its
/// read timeout short: the caller puts the standing write bound back, and the request loop arms its
/// own read timeout before its next wait.
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection while reporting the loss, and
/// once the exchange is over, a timed-out I/O error when a write to the viewer failed or
/// outlasted that bound: that viewer stopped reading and its connection ends.
pub(super) fn forward<S, Sender>(
    stream: &mut S,
    kind: &Kind,
    ids: Ids,
    send: Sender,
    mut handle: WorkerHandle,
    replies: &ReplyWrites,
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    Sender: FnOnce(&mut dyn Write) -> Result<(), String>,
{
    let worker_id = handle.info().worker_id;
    let link = ViewerLink::default();
    // Bounds every downstream write like the direct worker connection, so a viewer that stops
    // reading cannot hold the checked-out worker (the write then fails and the viewer is gone).
    let _ = stream.set_write_timeout(Some(replies.restore()));
    let viewer = RefCell::new(&mut *stream);
    let exchange = {
        let conn = handle.stream();
        send_to_worker(conn, replies, send).and_then(|()| {
            let mut reader = PatientReader::new(conn, ids.local, RELAY_TIMEOUTS, || {
                poll_viewer(&viewer, &link, ids.viewer, replies)
            })
            .with_payload_bound(RELAY_PAYLOAD_BOUND);
            relay_events(&mut reader, &viewer, replies, &link, kind, ids, worker_id)
        })
    };
    match exchange {
        Ok(()) => {
            let _ = handle.stream().set_timeouts(None, None);
            drop(handle);
            if link.write_failed.get() {
                return Err(viewer_stopped_reading());
            }
            Ok(())
        }
        Err(why) => {
            handle.discard(&format!("{} request failed: {why}", kind.task));
            if link.is_gone() {
                return if link.write_failed.get() {
                    Err(viewer_stopped_reading())
                } else {
                    Ok(())
                };
            }
            let mut viewer = viewer.borrow_mut();
            replies.write_error(
                &mut **viewer,
                error_codes::ALL_WORKERS_LOST,
                format!("{} was lost ({why})", kind.lost),
                ids.viewer,
            )
        }
    }
}

/// The error that ends the connection of a viewer that stopped reading: it ends at the write
/// bound instead of holding its slot until it is idle.
fn viewer_stopped_reading() -> NetError {
    NetError::Framing(FramingError::Io(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        "the viewer stopped reading; a write to it failed or outlasted the write bound",
    )))
}

/// One check of the viewer for a `CANCEL`, under [`VIEWER_POLL_BUDGET`]. `true` once the worker
/// should be cancelled: the viewer cancelled (it stays connected) or is gone.
fn poll_viewer<S: Read + Write + TimeoutRead + TimeoutWrite>(
    viewer: &RefCell<&mut S>,
    link: &ViewerLink,
    request_id: u32,
    replies: &ReplyWrites,
) -> bool {
    if link.gone.get() || link.cancelled.get() {
        return true;
    }
    let mut viewer = viewer.borrow_mut();
    match poll_for_cancel(
        &mut budgeted(&mut **viewer),
        request_id,
        LibraryMode::Refuse,
        replies,
    ) {
        Ok(CancelPoll::Pending) => false,
        Ok(CancelPoll::Cancelled) => {
            link.cancelled.set(true);
            true
        }
        Ok(CancelPoll::Closed) | Err(_) => {
            link.gone.set(true);
            true
        }
    }
}

/// Reads the worker's events until the request ends and relays each to the viewer under the
/// viewer's `request_id`.
///
/// `Ok` means the exchange ended cleanly (the kind's result, a cancelled `DONE` or an `ERROR`,
/// all relayed) and the connection is in sync; `Err` is why the connection can no longer be
/// used. A write that fails marks the viewer gone (the worker is then cancelled by the reader's
/// next idle tick and drained to its end).
pub(super) fn relay_events<
    F: FnMut() -> bool,
    S: Write + TimeoutWrite,
    C: crate::blocks::clock::Clock,
>(
    reader: &mut PatientReader<'_, F>,
    viewer: &RefCell<&mut S>,
    replies: &ReplyWrites<C>,
    link: &ViewerLink,
    kind: &Kind,
    ids: Ids,
    worker_id: u32,
) -> Result<(), String> {
    let request_id = ids.viewer;
    let relay = |event: &StreamEvent, payload: Option<&[u8]>| {
        if link.gone.get() {
            return;
        }
        let mut viewer = viewer.borrow_mut();
        if replies.event(&mut **viewer, event, payload).is_err() {
            link.gone.set(true);
            link.write_failed.set(true);
        }
    };
    loop {
        let (event, payload) = reader
            .read_event()
            .map_err(|e| format!("worker #{worker_id}: {e}"))?;
        if event.request_id().is_some_and(|id| id != ids.local) {
            continue; // a late event of an earlier request on this connection
        }
        if let Some(result) = (kind.result)(&event, request_id) {
            relay(&result, payload.as_deref());
            return Ok(());
        }
        match event {
            StreamEvent::Progress(progress) => relay(
                &StreamEvent::Progress(Progress {
                    request_id,
                    ..progress
                }),
                None,
            ),
            StreamEvent::Preparing(preparing) => relay(
                &StreamEvent::Preparing(Preparing {
                    request_id,
                    ..preparing
                }),
                None,
            ),
            StreamEvent::Done(done) => {
                relay(&StreamEvent::Done(Done { request_id, ..done }), None);
                return Ok(());
            }
            StreamEvent::Error(error) => {
                relay(
                    &StreamEvent::Error(ErrorMsg {
                        code: error.code,
                        // The code only: a peer-written string never goes on to another peer.
                        message: format!(
                            "joined worker #{worker_id} could not {} (worker error code {})",
                            kind.task, error.code
                        ),
                        request_id: Some(request_id),
                    }),
                    None,
                );
                return Ok(());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        blocks::thread_start::spawn_named, coordinator::lanes::fixtures::checked_out_handle,
    };
    use pleochroma_net::messages::{
        Cancel, ClientMessage, Stats, read_message, read_stream_event, write_message,
        write_stream_event,
    };
    use std::{
        io::Cursor,
        net::{TcpListener, TcpStream},
    };

    /// A viewer write bound no production default equals, so the test sees the caller's value.
    ///
    /// It is a whole number of seconds: the kernel keeps a socket timeout in clock ticks, and a
    /// value with a part of a tick reads back rounded up to the next tick (1.234 s reads back as
    /// 1.236 s on a 250 Hz Linux kernel). A whole second is a whole number of ticks at any tick
    /// rate, so the value read back is the value set.
    const VIEWER_BOUND: Duration = Duration::from_secs(7);
    const VIEWER_ID: u32 = 9;
    const LOCAL_ID: u32 = 5;

    /// [`super::forward`] with the viewer's write bound `viewer_write` restored after a reply.
    fn forward<S, Sender>(
        stream: &mut S,
        kind: &Kind,
        ids: Ids,
        send: Sender,
        handle: WorkerHandle,
        viewer_write: Duration,
    ) -> Result<(), NetError>
    where
        S: Read + Write + TimeoutRead + TimeoutWrite,
        Sender: FnOnce(&mut dyn Write) -> Result<(), String>,
    {
        let replies = crate::serve::ConnectionTimeouts::default().replies(viewer_write);
        super::forward(stream, kind, ids, send, handle, &replies)
    }
    const IDS: Ids = Ids {
        viewer: VIEWER_ID,
        local: LOCAL_ID,
    };

    /// A kind whose only result is none: every test ends on `DONE` or `ERROR`.
    const KIND: Kind = Kind {
        task: "trace the test pass",
        lost: "the joined worker tracing the test pass",
        result: |_, _| None,
    };

    /// A worker connection that replays prepared bytes.
    struct Replay(Cursor<Vec<u8>>);

    impl Read for Replay {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Replay {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl WorkerConn for Replay {
        fn set_timeouts(
            &mut self,
            _: Option<Duration>,
            _: Option<Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A viewer whose every write hits the write deadline.
    struct Stalled;

    impl TimeoutWrite for Stalled {
        fn set_write_timeout(&mut self, _: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Write for Stalled {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::TimedOut.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn done_event(cancelled: bool) -> StreamEvent {
        StreamEvent::Done(Done {
            request_id: LOCAL_ID,
            cancelled,
            stats: Stats {
                samples_done: 0,
                requested_cadence_ms: 0,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        })
    }

    fn replayed(events: &[StreamEvent]) -> Replay {
        let mut bytes = Vec::new();
        for event in events {
            write_stream_event(&mut bytes, event, None).expect("an event encodes");
        }
        Replay(Cursor::new(bytes))
    }

    #[test]
    fn relayed_zones_and_request_share_one_worker_write_deadline() {
        use crate::{
            blocks::clock::Clock,
            test_support::{clock::ManualClock, trickle::TricklePeer},
        };
        let clock = ManualClock::new();
        let start = clock.now();
        let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());
        let replies = crate::serve::ConnectionTimeouts::default()
            .replies(VIEWER_BOUND)
            .on_clock(&clock);
        let err = send_to_worker(&mut peer, &replies, |writer| {
            writer.write_all(&[1; 4]).map_err(|e| e.to_string())?;
            writer.write_all(&[2; 4]).map_err(|e| e.to_string())
        })
        .unwrap_err();
        assert!(err.contains("deadline exceeded"), "{err}");
        assert_eq!(clock.now() - start, VIEWER_BOUND);
        assert_eq!(peer.taken, 7);
        assert_eq!(peer.write_timeout, Some(VIEWER_BOUND));
    }

    impl WorkerConn for crate::test_support::trickle::TricklePeer<'_> {
        fn set_timeouts(
            &mut self,
            _: Option<Duration>,
            write: Option<Duration>,
        ) -> std::io::Result<()> {
            self.set_write_timeout(write)
        }
    }

    /// A cancelled viewer is still connected and receives the terminal acknowledgement.
    #[test]
    fn a_connected_viewer_receives_the_terminal_acknowledgement() {
        let mut conn = replayed(&[done_event(true)]);
        let mut reader = PatientReader::new(&mut conn, LOCAL_ID, RELAY_TIMEOUTS, || false);
        let mut sink = Vec::new();
        let viewer = RefCell::new(&mut sink);
        let link = ViewerLink::default();
        relay_events(
            &mut reader,
            &viewer,
            &crate::serve::ConnectionTimeouts::default().replies(VIEWER_BOUND),
            &link,
            &KIND,
            IDS,
            1,
        )
        .expect("a clean exchange");
        assert!(!link.is_gone());
        let (event, _) = read_stream_event(&mut Cursor::new(sink)).expect("one event");
        assert!(matches!(
            event,
            StreamEvent::Done(Done {
                request_id: VIEWER_ID,
                cancelled: true,
                ..
            })
        ));
    }

    /// A viewer reading a byte per second makes progress on every call. The same
    /// deadline must nevertheless end the event and mark the viewer gone.
    #[test]
    fn a_trickling_viewer_ends_the_relay_at_the_request_write_deadline() {
        use crate::{
            blocks::clock::Clock,
            test_support::{clock::ManualClock, trickle::TricklePeer},
        };
        let clock = ManualClock::new();
        let start = clock.now();
        let mut conn = replayed(&[done_event(true)]);
        let mut reader = PatientReader::new(&mut conn, LOCAL_ID, RELAY_TIMEOUTS, || false);
        let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());
        let link = ViewerLink::default();
        let replies = crate::serve::ConnectionTimeouts::default()
            .replies(VIEWER_BOUND)
            .on_clock(&clock);
        relay_events(
            &mut reader,
            &RefCell::new(&mut peer),
            &replies,
            &link,
            &KIND,
            IDS,
            1,
        )
        .expect("the worker's reply was drained");
        assert!(link.is_gone());
        assert!(link.write_failed.get());
        assert_eq!(clock.now() - start, VIEWER_BOUND);
        assert_eq!(peer.taken, 7);
        assert_eq!(peer.write_timeout, Some(VIEWER_BOUND));
    }

    /// A viewer write that hits its deadline ends the relay's writing and marks the viewer gone,
    /// so the failed write does not hold the worker.
    #[test]
    fn a_viewer_write_that_hits_its_deadline_marks_the_viewer_gone() {
        let mut conn = replayed(&[done_event(true)]);
        let mut reader = PatientReader::new(&mut conn, LOCAL_ID, RELAY_TIMEOUTS, || false);
        let mut stalled = Stalled;
        let viewer = RefCell::new(&mut stalled);
        let link = ViewerLink::default();
        relay_events(
            &mut reader,
            &viewer,
            &crate::serve::ConnectionTimeouts::default().replies(VIEWER_BOUND),
            &link,
            &KIND,
            IDS,
            1,
        )
        .expect("a clean exchange");
        assert!(link.is_gone(), "the failed write must not hold the worker");
    }

    /// A worker's `ERROR` reaches the viewer under its own id with the worker's code and words.
    #[test]
    fn a_worker_error_is_reworded_under_the_viewers_id() {
        let error = StreamEvent::Error(ErrorMsg {
            code: error_codes::NO_RENDER_CAPACITY,
            message: "the tracer broke".to_string(),
            request_id: Some(LOCAL_ID),
        });
        let mut conn = replayed(&[error]);
        let mut reader = PatientReader::new(&mut conn, LOCAL_ID, RELAY_TIMEOUTS, || false);
        let mut sink = Vec::new();
        let viewer = RefCell::new(&mut sink);
        let link = ViewerLink::default();
        relay_events(
            &mut reader,
            &viewer,
            &crate::serve::ConnectionTimeouts::default().replies(VIEWER_BOUND),
            &link,
            &KIND,
            IDS,
            3,
        )
        .expect("a clean exchange");
        let (event, _) = read_stream_event(&mut Cursor::new(sink)).expect("one event");
        let StreamEvent::Error(error) = event else {
            panic!("expected an ERROR, got {event:?}");
        };
        assert_eq!(error.request_id, Some(VIEWER_ID));
        assert_eq!(error.code, error_codes::NO_RENDER_CAPACITY);
        assert!(
            error.message.contains("trace the test pass"),
            "{}",
            error.message
        );
        // The worker's own words are not forwarded to the viewer.
        assert!(
            !error.message.contains("the tracer broke"),
            "{}",
            error.message
        );
    }

    /// A connected loopback pair: the coordinator's end of the viewer connection and the viewer's.
    fn viewer_pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
        let addr = listener
            .local_addr()
            .expect("a bound listener has an address");
        let client = TcpStream::connect(addr).expect("connect to our own listener");
        let server = listener.accept().expect("accept the viewer").0;
        (server, client)
    }

    /// A viewer that cancels the pass still gets the worker's cancelled `DONE`
    /// under its own id, the worker is sent the cancel under the local id, and the viewer's write
    /// is bounded while the answer is relayed.
    #[test]
    fn a_cancelling_viewer_still_gets_the_workers_terminal_answer() {
        let (handle, mut far, _registry) = checked_out_handle();
        let (mut server, mut client) = viewer_pair();
        write_message(
            &mut client,
            &ClientMessage::Cancel(Cancel {
                request_id: VIEWER_ID,
            }),
        )
        .expect("the viewer cancels");
        let worker = spawn_named("test-relay-worker", move || {
            let _request: ClientMessage = read_message(&mut far).expect("the request");
            let cancel: ClientMessage = read_message(&mut far).expect("the passed-on cancel");
            assert_eq!(
                cancel,
                ClientMessage::Cancel(Cancel {
                    request_id: LOCAL_ID
                })
            );
            write_stream_event(&mut far, &done_event(true), None).expect("the terminal answer");
        })
        .expect("the fake worker starts");
        forward(
            &mut server,
            &KIND,
            IDS,
            |conn| {
                let mut conn = conn;
                write_message(&mut conn, &ClientMessage::Ping { nonce: 1 })
                    .map_err(|e| e.to_string())
            },
            handle,
            VIEWER_BOUND,
        )
        .expect("the exchange ends cleanly");
        worker.join().expect("the fake worker ends");
        assert_eq!(
            server.write_timeout().expect("readable"),
            Some(VIEWER_BOUND),
            "every write to the viewer is bounded"
        );
        let (event, _) = read_stream_event(&mut client).expect("the acknowledgement");
        assert!(matches!(
            event,
            StreamEvent::Done(Done {
                request_id: VIEWER_ID,
                cancelled: true,
                ..
            })
        ));
    }

    /// A relayed payload frame is capped at 96 MiB, the viewer's own limit: a header that
    /// declares one byte more is refused before its payload is read (the far end sends none, so a
    /// reader that went on would fail as a truncated frame), the worker is dropped and the viewer
    /// is told. A frame header is bounded only by the 512 MiB framing cap otherwise.
    #[test]
    fn a_relayed_frame_over_the_viewers_limit_is_refused_unread() {
        use pleochroma_net::messages::FrameHeader;
        assert_eq!(RELAY_PAYLOAD_BOUND, 96 * 1024 * 1024);
        let (handle, mut far, _registry) = checked_out_handle();
        let (mut server, mut client) = viewer_pair();
        let header = FrameHeader {
            payload_len: RELAY_PAYLOAD_BOUND + 1,
            ..FrameHeader::for_payload_sized(LOCAL_ID, 0, 1, (1, 1), &[0; 12])
        };
        write_message(&mut far, &StreamEvent::Frame(header)).expect("the header is written");
        forward(&mut server, &KIND, IDS, |_| Ok(()), handle, VIEWER_BOUND)
            .expect("the loss is reported");
        let (event, _) = read_stream_event(&mut client).expect("the refusal");
        let StreamEvent::Error(error) = event else {
            panic!("expected an ERROR, got {event:?}");
        };
        assert_eq!(error.code, error_codes::ALL_WORKERS_LOST);
        assert_eq!(error.request_id, Some(VIEWER_ID));
        assert!(error.message.contains("exceeds max"), "{}", error.message);
    }

    /// A worker lost after the viewer cancelled still leaves the viewer its
    /// `ALL_WORKERS_LOST`; only a hang-up stays silent.
    #[test]
    fn a_worker_lost_after_a_cancel_is_reported_to_the_viewer() {
        let (handle, mut far, _registry) = checked_out_handle();
        let (mut server, mut client) = viewer_pair();
        // A relay that treats the cancel as a hang-up writes nothing: fail, do not hang.
        client
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("arm the viewer's read deadline");
        write_message(
            &mut client,
            &ClientMessage::Cancel(Cancel {
                request_id: VIEWER_ID,
            }),
        )
        .expect("the viewer cancels");
        // The worker is lost only once the cancel has reached it.
        let worker = spawn_named("test-relay-lost-worker", move || {
            let _request: ClientMessage = read_message(&mut far).expect("the request");
            let cancel: ClientMessage = read_message(&mut far).expect("the passed-on cancel");
            assert_eq!(
                cancel,
                ClientMessage::Cancel(Cancel {
                    request_id: LOCAL_ID
                })
            );
        })
        .expect("the fake worker starts");
        forward(
            &mut server,
            &KIND,
            IDS,
            |conn| {
                let mut conn = conn;
                write_message(&mut conn, &ClientMessage::Ping { nonce: 1 })
                    .map_err(|e| e.to_string())
            },
            handle,
            VIEWER_BOUND,
        )
        .expect("the loss is reported");
        worker.join().expect("the fake worker ends");
        let (event, _) = read_stream_event(&mut client).expect("the loss");
        let StreamEvent::Error(error) = event else {
            panic!("expected an ERROR, got {event:?}");
        };
        assert_eq!(error.code, error_codes::ALL_WORKERS_LOST);
        assert_eq!(error.request_id, Some(VIEWER_ID));
    }
}
