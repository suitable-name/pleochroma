//! Client for the read-only design-library protocol (`pleochroma_net::library`): a
//! one-shot [`request`] that connects, sends exactly one [`LibraryRequest`], reads
//! exactly one [`LibraryResponse`], and disconnects; and [`LibrarySession`], which
//! connects once and holds that connection open across many requests.
//!
//! Unlike [`crate::bridge::remote::remote_render`], the library protocol is plain
//! request/response, not streamed: a reply is read with one budget that follows the bytes
//! received (`reply_reader`). Both forms here reuse the dial and `HELLO`/`WELCOME`
//! of [`crate::bridge::remote::remote_render`] rather than duplicating it.
//!
//! # One-shot vs. one held session
//!
//! [`request`] is for a genuinely single call -- the interactive remote-browse path
//! uses it: a user types a query, gets one page of results back. Reconnecting per call
//! is a non-issue with no tight loop of them.
//!
//! [`LibrarySession`] exists for the opposite shape: `bridge::library::mirror`'s sync
//! issues thousands of requests for a real catalogue. Paying a full connect+handshake
//! for every one turns a sync into minutes of pure handshaking before any data moves.
//! A [`LibrarySession`] connects and handshakes once, then reuses that stream for
//! every request -- see its own doc comment for what happens if it drops mid-sync.
//!
//! # Always off the UI thread
//!
//! Every function here (and every [`LibrarySession::request`] call) is a blocking
//! network call. Callers MUST run them on their own thread and marshal the result back
//! via `Weak::upgrade_in_event_loop`.

use crate::{
    bridge::{
        library::reply_reader::{Limits, ReadWait, ReplyReader},
        remote::remote_render::{
            RemoteError, RemoteStream, connect_and_handshake, connect_interruptible,
        },
    },
    settings::WorkerSettings,
};
use pleochroma_library_mirror::MirrorHandle;
use pleochroma_net::{
    client::{self, ClientError, ConnectionInfo},
    framing::FramingError,
    library::{LibraryRequest, LibraryResponse},
    messages::{self, NetError},
};
use std::{
    io::{Read, Write},
    sync::{Mutex, PoisonError},
    time::Instant,
};

/// Everything that can go wrong making one library request against a remote worker.
#[derive(Debug)]
pub enum LibraryClientError {
    /// Connecting or handshaking failed -- see [`RemoteError`]'s variants (TLS, I/O,
    /// handshake refusal/incompatibility, a malformed worker address).
    Connect(RemoteError),
    /// The worker connected and authenticated fine but advertises no library capacity
    /// (`Welcome::library` is `false`) -- the same posture [`RemoteError::NoRenderCapacity`]
    /// takes for rendering: nothing is broken, the server just doesn't serve a library.
    NoLibraryCapacity,
    /// Sending the request or reading the reply frame failed at the transport level.
    Client(ClientError),
    /// The worker replied [`LibraryResponse::Error`] -- a request-level failure it
    /// could still form a normal reply for. Carries the worker's message.
    WorkerError(String),
    /// The caller cancelled while the request ran.
    Cancelled,
}

impl std::fmt::Display for LibraryClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect(e) => write!(f, "{e}"),
            Self::NoLibraryCapacity => f.write_str("the coordinator shares no design library"),
            Self::Client(e) => write!(f, "{e}"),
            Self::WorkerError(msg) => write!(f, "{msg}"),
            Self::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for LibraryClientError {}

impl From<ClientError> for LibraryClientError {
    fn from(e: ClientError) -> Self {
        Self::Client(e)
    }
}

impl From<messages::NetError> for LibraryClientError {
    fn from(e: messages::NetError) -> Self {
        Self::Client(e.into())
    }
}

/// Connects to `worker` and checks it actually advertises library capacity
/// (`Welcome::library`) without sending any [`LibraryRequest`] -- the "is this worker
/// reachable and does it serve a library at all" check a source-switch UI action runs
/// before committing to it.
///
/// # Errors
///
/// See [`LibraryClientError`]'s variants ([`LibraryClientError::WorkerError`] is never
/// returned here -- no request is sent).
pub fn probe(worker: &WorkerSettings) -> Result<ConnectionInfo, LibraryClientError> {
    let (_stream, welcome) = connect_and_handshake(worker).map_err(LibraryClientError::Connect)?;
    if !welcome.library {
        return Err(LibraryClientError::NoLibraryCapacity);
    }
    Ok(welcome.into())
}

/// Connects to `worker`, handshakes, and checks `welcome.library` -- the shared guts of
/// both [`request`]'s one-shot connect and [`LibrarySession`]'s (re)connect step. Unlike
/// [`probe`], the `Welcome` itself is discarded once checked: neither caller needs
/// anything from it beyond the capability bit.
///
/// The dial asks `cancelled` while it waits; a dial that was cancelled is
/// [`LibraryClientError::Cancelled`], whatever it failed with.
fn connect_checked(
    worker: &WorkerSettings,
    cancelled: &dyn Fn() -> bool,
) -> Result<RemoteStream, LibraryClientError> {
    let (stream, welcome) = connect_interruptible(worker, || !cancelled(), &|_| {}).map_err(
        |error| {
            if cancelled() {
                LibraryClientError::Cancelled
            } else {
                LibraryClientError::Connect(error)
            }
        },
    )?;
    if !welcome.library {
        return Err(LibraryClientError::NoLibraryCapacity);
    }
    Ok(stream)
}

/// Sends exactly one [`LibraryRequest`] to `worker` and returns the design-library
/// data it carries back, over a fresh connection made and torn down just for this
/// call. See the module doc comment's "One-shot vs. one held session" section for
/// when to reach for this instead of [`LibrarySession`].
///
/// [`LibraryResponse::Error`] is unwrapped into [`LibraryClientError::WorkerError`]
/// rather than returned as `Ok`, so every caller handles "the worker said no" through
/// the same `Result::Err` path as a transport failure.
///
/// # Errors
///
/// See [`LibraryClientError`]'s variants.
pub fn request(
    worker: &WorkerSettings,
    req: &LibraryRequest,
) -> Result<LibraryResponse, LibraryClientError> {
    let mut stream = connect_checked(worker, &|| false)?;
    let limits = Limits {
        now: &Instant::now,
        cancelled: &|| false,
    };
    send_and_read(&mut stream, req, limits)
}

/// Writes `req` and reads back exactly one reply, over any `Read + Write`.
///
/// Generic rather than tied to [`RemoteStream`] specifically so
/// [`request_with_reconnect`]'s retry decision is unit-testable against an in-memory
/// duplex buffer standing in for a dropped connection, with no live socket.
fn send_and_read<S: Read + Write + ReadWait>(
    stream: &mut S,
    req: &LibraryRequest,
    limits: Limits<'_>,
) -> Result<LibraryResponse, LibraryClientError> {
    client::send_library_request(stream, req)?;
    let response = client::recv_library_response(&mut ReplyReader::new(stream, limits))?;
    match response {
        LibraryResponse::Error(e) => Err(LibraryClientError::WorkerError(e.message)),
        other => Ok(other),
    }
}

/// Whether `error` means the connection itself was lost (a dropped socket, a reply that ran
/// out of its budget, a timed-out write). A reply that is too large, breaks a limit or does not
/// decode is this reply's fault. A retry sends the whole request again, so it is made only when
/// the connection itself was lost.
pub(in crate::bridge::library) const fn connection_lost(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Net(NetError::Framing(
            FramingError::Io(_) | FramingError::TruncatedFrame
        ))
    )
}

/// One request and its reply on `stream`, which goes into `held` when it is still good.
///
/// A good reply and a refusal of the worker keep the stream. Any other error drops it, because
/// the rest of a reply may still be in it, and is [`LibraryClientError::Cancelled`] when the
/// caller cancelled.
fn exchange<S: Read + Write + ReadWait>(
    held: &mut Option<S>,
    mut stream: S,
    req: &LibraryRequest,
    limits: Limits<'_>,
) -> Result<LibraryResponse, LibraryClientError> {
    let result = send_and_read(&mut stream, req, limits);
    match result {
        Ok(_) | Err(LibraryClientError::WorkerError(_)) => {
            *held = Some(stream);
            result
        }
        Err(_) if (limits.cancelled)() => Err(LibraryClientError::Cancelled),
        Err(_) => result,
    }
}

/// The reconnect-on-dead-connection decision [`LibrarySession::request`] applies to its
/// real held [`RemoteStream`] -- factored out generic over any `Read + Write` stream and
/// a `connect` closure so the decision is unit-testable against a scripted in-memory
/// stream, with no live socket.
///
/// `held` starts (or ends up, after a failed request) as `None` -- `connect()` fills it. The
/// stream is kept after a good reply and after a refusal of the worker. Only a lost connection
/// is made again, once, and the request is sent again on it. A request that is already
/// cancelled connects and sends nothing.
fn request_with_reconnect<S: Read + Write + ReadWait>(
    held: &mut Option<S>,
    req: &LibraryRequest,
    limits: Limits<'_>,
    mut connect: impl FnMut() -> Result<S, LibraryClientError>,
) -> Result<LibraryResponse, LibraryClientError> {
    if (limits.cancelled)() {
        return Err(LibraryClientError::Cancelled);
    }
    let stream = match held.take() {
        Some(stream) => stream,
        None => connect()?,
    };
    match exchange(held, stream, req, limits) {
        Err(LibraryClientError::Client(error)) if connection_lost(&error) => {
            let fresh = connect()?;
            exchange(held, fresh, req, limits)
        }
        other => other,
    }
}

/// A held mutual-TLS connection to `worker`'s design-library protocol, reused across many
/// [`LibraryRequest`]s for the life of one `bridge::library::mirror` sync.
///
/// See the module doc comment's "One-shot vs. one held session" section for why this exists
/// alongside [`request`].
///
/// # Connecting, and the `welcome.library` check, happen once -- not per request
///
/// The first [`Self::request`] call connects, handshakes, and checks `welcome.library`;
/// every call after that reuses the same stream, unless it has to be re-established
/// after dropping (below), which re-runs the same check on the fresh connection.
///
/// # What happens when the held connection drops mid-sync: reconnect and retry once
///
/// Over a sync of thousands of designs the held connection will break at some point.
/// [`Self::request`] (via [`request_with_reconnect`]) drops the dead stream, connects fresh
/// exactly once, and retries the same request. This is transparent to the caller: a design is
/// written only after all its network calls succeed, so a reconnect never leaves a half-written
/// design.
///
/// If no connection can be made, the sync ends with `MirrorOutcome::Interrupted`; a reply that
/// is wrong in itself fails its design only.
pub struct LibrarySession {
    worker: WorkerSettings,
    /// The cancel flag of the sync: it ends a dial and a transfer.
    cancel: MirrorHandle,
    /// `None` before the first request, and again immediately after a dead connection
    /// is dropped -- see [`request_with_reconnect`]. Guarded by a [`Mutex`] purely so
    /// [`Self::request`] can take `&self`; nothing here is actually touched from more
    /// than one thread at a time.
    stream: Mutex<Option<RemoteStream>>,
}

impl LibrarySession {
    /// Creates an empty instance.
    #[must_use]
    pub const fn new(worker: WorkerSettings, cancel: MirrorHandle) -> Self {
        Self {
            worker,
            cancel,
            stream: Mutex::new(None),
        }
    }

    /// Sends `req` on the held connection, connecting first if this is the very first
    /// call on this session, and transparently reconnecting-and-retrying once if that
    /// connection turns out to be dead -- see this type's own doc comment for the full
    /// policy and why it preserves every safety guarantee a mirror sync depends on.
    ///
    /// # Errors
    ///
    /// See [`LibraryClientError`]'s variants; a [`LibraryClientError::Connect`] here may
    /// mean either the very first connect failed, or a reconnect attempt after a dropped
    /// connection did.
    pub fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, LibraryClientError> {
        let mut guard = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        let cancelled = || self.cancel.is_cancelled();
        let limits = Limits {
            now: &Instant::now,
            cancelled: &cancelled,
        };
        request_with_reconnect(&mut guard, req, limits, || {
            connect_checked(&self.worker, &cancelled)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::remote::scripted_peer::{ScriptedPeer, welcome_as};
    use pleochroma_net::{
        framing::write_frame,
        library::MAX_LIBRARY_REPLY_LEN,
        messages::Backend,
        tls::test_pki::loopback_mtls,
    };
    use std::{cell::Cell, net::TcpListener, rc::Rc, time::Duration};

    /// The real clock and no cancel.
    const fn no_limits() -> Limits<'static> {
        Limits {
            now: &Instant::now,
            cancelled: &|| false,
        }
    }

    #[test]
    fn library_client_error_display_is_human_readable() {
        let e = LibraryClientError::NoLibraryCapacity;
        assert_eq!(e.to_string(), "the coordinator shares no design library");

        let e = LibraryClientError::WorkerError("bad filter".to_string());
        assert_eq!(e.to_string(), "bad filter");
    }

    /// A `Read + Write` over two independent in-memory buffers, standing in for one
    /// held connection's stream, so [`request_with_reconnect`]'s retry decision is
    /// exercised with no live socket.
    struct FakeStream {
        input: std::io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl FakeStream {
        fn new(input: Vec<u8>) -> Self {
            Self {
                input: std::io::Cursor::new(input),
                output: Vec::new(),
            }
        }

        /// A stream with nothing left to read -- `send_and_read` writes the request fine
        /// but then hits an immediate EOF reading the reply frame, exactly how a
        /// dropped connection looks from this side.
        fn dead() -> Self {
            Self::new(Vec::new())
        }
    }

    impl Read for FakeStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for FakeStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl ReadWait for FakeStream {
        fn set_read_wait(&mut self, _wait: Duration) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn encoded_response(resp: &LibraryResponse) -> Vec<u8> {
        let mut buf = Vec::new();
        messages::write_message(&mut buf, resp).unwrap();
        buf
    }

    #[test]
    fn request_with_reconnect_reconnects_once_after_a_dead_connection_and_succeeds() {
        let good_reply = encoded_response(&LibraryResponse::NotFound);
        let mut remaining = vec![FakeStream::new(good_reply)];
        let connect_calls = std::cell::Cell::new(0);

        // The FIRST connect hands back an already-dead stream (nothing to read), so the
        // request against it fails and a reconnect is expected; the SECOND connect hands
        // back a stream with a real, decodable reply queued up.
        let mut held: Option<FakeStream> = Some(FakeStream::dead());
        let response = request_with_reconnect(
            &mut held,
            &LibraryRequest::FilterOptions,
            no_limits(),
            || {
                connect_calls.set(connect_calls.get() + 1);
                Ok(remaining.pop().expect("only one reconnect expected"))
            },
        )
        .unwrap();

        assert_eq!(response, LibraryResponse::NotFound);
        assert_eq!(
            connect_calls.get(),
            1,
            "exactly one reconnect after the held connection turned out dead"
        );
        assert!(
            held.is_some(),
            "the freshly reconnected stream is kept in `held` for the next request"
        );
    }

    #[test]
    fn request_with_reconnect_connects_lazily_on_the_first_call() {
        let good_reply = encoded_response(&LibraryResponse::NotFound);
        let mut held: Option<FakeStream> = None;
        let connect_calls = std::cell::Cell::new(0);

        let response = request_with_reconnect(
            &mut held,
            &LibraryRequest::FilterOptions,
            no_limits(),
            || {
                connect_calls.set(connect_calls.get() + 1);
                Ok(FakeStream::new(good_reply.clone()))
            },
        )
        .unwrap();

        assert_eq!(response, LibraryResponse::NotFound);
        assert_eq!(connect_calls.get(), 1);
    }

    #[test]
    fn request_with_reconnect_does_not_reconnect_for_a_worker_error_reply() {
        // LibraryResponse::Error is a reply the worker formed just fine -- request-level,
        // not a broken connection -- so this must never trigger a reconnect attempt.
        let error_reply = encoded_response(&LibraryResponse::Error(messages::ErrorMsg {
            code: 1,
            message: "bad filter".to_string(),
            request_id: None,
        }));
        let mut held = Some(FakeStream::new(error_reply));
        let connect_calls = std::cell::Cell::new(0);

        let result = request_with_reconnect(
            &mut held,
            &LibraryRequest::FilterOptions,
            no_limits(),
            || {
                connect_calls.set(connect_calls.get() + 1);
                Ok::<FakeStream, LibraryClientError>(FakeStream::dead())
            },
        );

        assert!(matches!(result, Err(LibraryClientError::WorkerError(_))));
        assert_eq!(
            connect_calls.get(),
            0,
            "a worker-level error reply must never trigger a reconnect"
        );
    }

    #[test]
    fn request_with_reconnect_propagates_the_error_when_reconnecting_also_fails() {
        // The held connection is dead and so is the reconnect: the error must surface, not loop.
        let mut held = Some(FakeStream::dead());
        let connect_calls = std::cell::Cell::new(0);

        let result = request_with_reconnect(
            &mut held,
            &LibraryRequest::FilterOptions,
            no_limits(),
            || {
                connect_calls.set(connect_calls.get() + 1);
                Err::<FakeStream, _>(LibraryClientError::Connect(RemoteError::Io(
                    std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused"),
                )))
            },
        );

        assert!(matches!(result, Err(LibraryClientError::Connect(_))));
        assert_eq!(
            connect_calls.get(),
            1,
            "exactly one reconnect attempt, not a retry loop"
        );
        assert!(
            held.is_none(),
            "a connection already known dead is never left in `held` after a failed reconnect"
        );
    }

    /// A stream whose every read fails with `TimedOut` -- stands in for a real `RemoteStream`
    /// whose peer sends nothing until the reply's budget is used up.
    struct TimingOutStream;

    impl ReadWait for TimingOutStream {
        fn set_read_wait(&mut self, _wait: Duration) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Read for TimingOutStream {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "timed out",
            ))
        }
    }

    impl Write for TimingOutStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn request_with_reconnect_treats_a_timed_out_read_as_a_dead_connection() {
        let mut held = Some(TimingOutStream);
        let connect_calls = std::cell::Cell::new(0);

        // Every look at the clock is 20 seconds later, so a reply is given up at the second
        // look and no real time passes.
        let clock = Cell::new(Instant::now());
        let now = || {
            clock.set(clock.get() + Duration::from_secs(20));
            clock.get()
        };
        let limits = Limits {
            now: &now,
            cancelled: &|| false,
        };
        let result = request_with_reconnect(
            &mut held,
            &LibraryRequest::FilterOptions,
            limits,
            || {
                connect_calls.set(connect_calls.get() + 1);
                Ok::<TimingOutStream, LibraryClientError>(TimingOutStream)
            },
        );

        assert!(
            matches!(result, Err(LibraryClientError::Client(ClientError::Net(_)))),
            "a TimedOut read must surface as a transport-level ClientError::Net"
        );
        assert_eq!(
            connect_calls.get(),
            1,
            "a timed-out read on the held connection must trigger exactly one reconnect \
             attempt, same as any other dead-connection error"
        );
    }

    /// One request on a held stream; a connect gives the stream `fresh` makes. Returns the
    /// result, the connects and whether a stream is held afterwards.
    fn on_held(
        held: FakeStream,
        fresh: impl Fn() -> FakeStream,
    ) -> (Result<LibraryResponse, LibraryClientError>, u32, bool) {
        let mut held = Some(held);
        let connects = Cell::new(0);
        let result = request_with_reconnect(
            &mut held,
            &LibraryRequest::FilterOptions,
            no_limits(),
            || {
                connects.set(connects.get() + 1);
                Ok(fresh())
            },
        );
        (result, connects.get(), held.is_some())
    }

    #[test]
    fn only_a_lost_connection_is_retried() {
        let not_found = || FakeStream::new(encoded_response(&LibraryResponse::NotFound));
        let long_name = encoded_response(&LibraryResponse::Attachment {
            name: "n".repeat(256),
            content: Vec::new(),
        });
        let too_long = (MAX_LIBRARY_REPLY_LEN + 1).to_le_bytes().to_vec();
        let mut garbled = Vec::new();
        write_frame(&mut garbled, &[0xff; 8]).unwrap();
        for wrong in [long_name, too_long, garbled] {
            let (result, connects, kept) = on_held(FakeStream::new(wrong), not_found);
            assert!(
                matches!(result, Err(LibraryClientError::Client(_))),
                "{result:?}"
            );
            assert_eq!((connects, kept), (0, false));
        }
        for lost in [FakeStream::new(vec![1, 0]), FakeStream::dead()] {
            let (result, connects, kept) = on_held(lost, not_found);
            assert_eq!(result.unwrap(), LibraryResponse::NotFound);
            assert_eq!((connects, kept), (1, true));
        }
        let refusal = || {
            FakeStream::new(encoded_response(&LibraryResponse::Error(
                messages::ErrorMsg {
                    code: 1,
                    message: "no".to_string(),
                    request_id: None,
                },
            )))
        };
        let (result, connects, kept) = on_held(FakeStream::dead(), refusal);
        assert!(matches!(result, Err(LibraryClientError::WorkerError(_))));
        assert_eq!((connects, kept), (1, true));

        let (result, connects, kept) = on_held(FakeStream::dead(), FakeStream::dead);
        assert!(
            matches!(&result, Err(LibraryClientError::Client(error)) if connection_lost(error)),
            "{result:?}"
        );
        assert_eq!((connects, kept), (1, false));
    }

    /// A stream that answers nothing and cancels its handle at the third read.
    struct Blocked {
        reads: Rc<Cell<u32>>,
        handle: MirrorHandle,
    }

    impl Read for Blocked {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            self.reads.set(self.reads.get() + 1);
            if self.reads.get() == 3 {
                self.handle.cancel();
            }
            Err(std::io::ErrorKind::WouldBlock.into())
        }
    }

    impl Write for Blocked {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl ReadWait for Blocked {
        fn set_read_wait(&mut self, _wait: Duration) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn cancel_ends_a_blocked_reply_and_is_not_retried() {
        let handle = MirrorHandle::new();
        let reads = Rc::new(Cell::new(0));
        let stream = || Blocked {
            reads: Rc::clone(&reads),
            handle: handle.clone(),
        };
        let started = Instant::now();
        let now = || started;
        let cancelled = || handle.is_cancelled();
        let limits = Limits {
            now: &now,
            cancelled: &cancelled,
        };
        let connects = Cell::new(0);
        let connect = || {
            connects.set(connects.get() + 1);
            Ok(stream())
        };

        let mut held = Some(stream());
        let result =
            request_with_reconnect(&mut held, &LibraryRequest::FilterOptions, limits, connect);
        assert!(matches!(result, Err(LibraryClientError::Cancelled)));
        assert_eq!((reads.get(), connects.get()), (3, 0));
        assert!(held.is_none());

        let result =
            request_with_reconnect(&mut held, &LibraryRequest::FilterOptions, limits, connect);
        assert!(matches!(result, Err(LibraryClientError::Cancelled)));
        assert_eq!(connects.get(), 0);
        assert_eq!(LibraryClientError::Cancelled.to_string(), "cancelled");
    }

    #[test]
    fn cancel_ends_a_dial_that_hangs() {
        let dir = tempfile::tempdir().unwrap();
        let _server = loopback_mtls(dir.path());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = |address: String| WorkerSettings {
            address,
            cert_dir: dir.path().to_str().unwrap().to_string(),
            ..WorkerSettings::default()
        };
        let silent = at(listener.local_addr().unwrap().to_string());
        let dial = |worker: &WorkerSettings, cancelled: &dyn Fn() -> bool| {
            connect_checked(worker, cancelled).map(|_: RemoteStream| ())
        };

        let asked = Cell::new(0_u32);
        let hanging = dial(&silent, &|| {
            asked.set(asked.get() + 1);
            asked.get() > 5
        });
        assert!(
            matches!(hanging, Err(LibraryClientError::Cancelled)),
            "{hanging:?}"
        );

        listener.set_nonblocking(true).unwrap();
        while listener.accept().is_ok() {}
        let before = dial(&silent, &|| true);
        assert!(
            matches!(before, Err(LibraryClientError::Cancelled)),
            "{before:?}"
        );
        assert!(listener.accept().is_err(), "nothing was dialed");

        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string();
        let refused = dial(&at(closed), &|| false);
        assert!(
            matches!(refused, Err(LibraryClientError::Connect(_))),
            "{refused:?}"
        );

        let peer = ScriptedPeer::start(
            |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
            |_, _| {},
        );
        let bare = dial(peer.worker(), &|| false);
        assert!(
            matches!(bare, Err(LibraryClientError::NoLibraryCapacity)),
            "{bare:?}"
        );
    }
}
