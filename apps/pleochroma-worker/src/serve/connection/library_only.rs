//! The library-only build's connection handler: the `HELLO`/`WELCOME` handshake and the loop that
//! dispatches every library message until the peer closes. Every reply it writes (the `WELCOME`,
//! each library reply, a refusal) goes through [`ReplyWrites`], so a peer that takes one byte per
//! interval ends its connection at the deadline of the reply, as on a `worker` build.

use super::{handle_non_render_message, read_library_message};
use crate::{
    blocks::{
        clock::Clock,
        deadline_stream::{TimeoutRead, TimeoutWrite},
    },
    serve::{ConnectionTimeouts, ReplyWrites, library::LibraryHandle},
};
use pleochroma_net::messages::{NetError, PayloadEncoding, PeerRole, Welcome};
use std::{
    io::{Read, Write},
    net::SocketAddr,
    time::Duration,
};

/// Dispatches every message the peer sends after a library-only `WELCOME` through
/// [`handle_non_render_message`] until the peer closes the connection. Each read is bounded in
/// size ([`pleochroma_net::messages::read_control_message`]) and in time (the
/// idle read bound that [`ClearHandshakeTimeout`] arms, `idle`); each reply is written through
/// `replies`.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure. `Ok(())` (not an error) for a clean EOF,
/// and for a connection that sent nothing for the idle timeout, which is closed with a logged
/// reason.
fn serve_library_until_closed<S, C>(
    stream: &mut S,
    db: &LibraryHandle,
    idle: Duration,
    replies: &ReplyWrites<C>,
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: Clock,
{
    loop {
        let Some(msg) = read_library_message(stream, replies, "a library-only connection", idle)?
        else {
            return Ok(());
        };
        handle_non_render_message(stream, &msg, Some(db), replies)?;
    }
}

/// Ends the pre-`HELLO` deadline once `HELLO` has arrived.
///
/// It swaps the accept loop's deadline
/// on the raw socket for the connection's idle read bound
/// ([`ConnectionTimeouts::idle_read`]), so a silent peer
/// cannot hold a connection slot forever, and bounds every write by
/// [`ConnectionTimeouts::standing_write`]. Both a plain `TcpStream` and the mutual TLS
/// transport implement the same [`TimeoutRead`] and [`TimeoutWrite`] traits in either build.
pub trait ClearHandshakeTimeout: TimeoutRead + TimeoutWrite {
    /// Best-effort, like `serve::tune_accepted_socket`: a failed `set_*_timeout` call is
    /// swallowed rather than turned into a connection-ending error, since the loop ahead
    /// works fine either way -- it would just keep the previous deadline.
    fn clear_handshake_timeout(&mut self, timeouts: &ConnectionTimeouts);
}

impl ClearHandshakeTimeout for std::net::TcpStream {
    fn clear_handshake_timeout(&mut self, timeouts: &ConnectionTimeouts) {
        let _ = self.set_read_timeout(Some(timeouts.idle_read));
        let _ = self.set_write_timeout(Some(timeouts.standing_write));
    }
}

impl ClearHandshakeTimeout for crate::serve::TlsStream {
    fn clear_handshake_timeout(&mut self, timeouts: &ConnectionTimeouts) {
        let _ = self.sock.set_read_timeout(Some(timeouts.idle_read));
        let _ = self.sock.set_write_timeout(Some(timeouts.standing_write));
    }
}

/// Handles one viewer connection end to end on a library-only build (no `worker`
/// feature).
///
/// `HELLO`/`WELCOME` (`WELCOME::render` always `None`, so no build-compatibility check
/// runs), then a loop dispatching every message through [`handle_non_render_message`] until
/// the peer closes the connection. Only a `HELLO` protocol-version mismatch or a role this
/// viewer port does not serve (claimed, or certified by `cert_role` -- see `super::handshake`)
/// is refused. No radiance ever flows, so `payload_encoding` is always `Raw`.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure, `TimedOut` at the deadline of a reply.
pub fn handle_connection<S: Read + Write + ClearHandshakeTimeout>(
    stream: S,
    db: &LibraryHandle,
    cert_role: Option<PeerRole>,
    peer: Option<SocketAddr>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    let replies = timeouts.replies(timeouts.standing_write);
    serve_connection(stream, (db, cert_role, peer), timeouts, &replies)
}

/// [`handle_connection`] with the replies of the connection given (a test passes its own clock).
fn serve_connection<S, C>(
    mut stream: S,
    (db, cert_role, peer): (&LibraryHandle, Option<PeerRole>, Option<SocketAddr>),
    timeouts: &ConnectionTimeouts,
    replies: &ReplyWrites<C>,
) -> Result<(), NetError>
where
    S: Read + Write + ClearHandshakeTimeout,
    C: Clock,
{
    let check = super::super::handshake::read_and_check_hello_within(
        &mut stream,
        PeerRole::Viewer,
        cert_role,
        timeouts.handshake,
    )?;
    // HELLO has arrived -- the pre-protocol deadline (`timeouts.handshake`) has
    // done its job. Swap it for the idle read deadline before anything below relies on it.
    stream.clear_handshake_timeout(timeouts);

    match check {
        super::super::handshake::HelloCheck::Accepted(hello) => tracing::debug!(
            "library-only pairing; the viewer's payload encodings {:?} are moot here \
             (no radiance ever flows)",
            hello.accept_encodings
        ),
        super::super::handshake::HelloCheck::Refused(refusal) => {
            super::super::handshake::send_refusal_to(&mut stream, replies, peer, &refusal);
            return Ok(());
        }
    }

    let welcome = Welcome::new(
        pleochroma_net::handshake::UNKNOWN_BUILD_HASH,
        pleochroma_net::handshake::UNKNOWN_BUILD_HASH,
        None,
        true,
        false,
        None,
        PayloadEncoding::Raw,
    );
    replies.message(&mut stream, "WELCOME", &welcome)?;

    serve_library_until_closed(&mut stream, db, timeouts.idle_read, replies)
}

/// The library-only build's loop: idle before a frame is a clean close, a timeout inside a frame
/// an error. (A build with the `worker` feature tests its own loop in `worker.rs`.)
#[cfg(test)]
mod library_loop_tests {
    use super::*;
    use pleochroma_net::messages::{ClientMessage, ErrorMsg, error_codes};
    use std::io::{Cursor, ErrorKind};

    /// Reads `bytes`, then fails every read with `end` (a close when `None`).
    struct Ending(Cursor<Vec<u8>>, Option<ErrorKind>);

    impl Read for Ending {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buf)? {
                0 => self.1.map_or(Ok(0), |kind| Err(kind.into())),
                n => Ok(n),
            }
        }
    }

    impl Write for Ending {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl crate::blocks::deadline_stream::TimeoutRead for Ending {
        fn set_read_timeout(&mut self, _: Option<std::time::Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for Ending {
        fn set_write_timeout(&mut self, _timeout: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn serve(bytes: Vec<u8>, end: Option<ErrorKind>) -> Result<(), NetError> {
        let db = LibraryHandle::absent(None);
        let timeouts = ConnectionTimeouts::default();
        serve_library_until_closed(
            &mut Ending(Cursor::new(bytes), end),
            &db,
            timeouts.idle_read,
            &timeouts.replies(timeouts.standing_write),
        )
    }

    /// The library-only build arms both bounds on the socket once `HELLO` is in: a peer that
    /// stops reading loses the connection at the standing write bound. Fails when
    /// `clear_handshake_timeout` stops setting one of them.
    #[test]
    fn ending_the_hello_deadline_arms_the_idle_and_standing_write_bounds() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut socket = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let timeouts = ConnectionTimeouts::default();

        socket.clear_handshake_timeout(&timeouts);

        assert_eq!(
            socket.write_timeout().unwrap(),
            Some(timeouts.standing_write)
        );
        assert_eq!(socket.read_timeout().unwrap(), Some(timeouts.idle_read));
    }

    /// Fails if the idle deadline or a close becomes an error, or a mid-frame timeout a close
    /// (the first-byte wait is `framing::poll_frame`).
    #[test]
    fn idle_or_closed_ends_cleanly_but_a_timeout_inside_a_frame_is_an_error() {
        assert!(serve(Vec::new(), Some(ErrorKind::TimedOut)).is_ok());
        assert!(serve(Vec::new(), None).is_ok());
        assert!(serve(vec![9, 0], Some(ErrorKind::TimedOut)).is_err());
        let mut partial = 10_u32.to_le_bytes().to_vec();
        partial.extend_from_slice(&[1, 2, 3]);
        assert!(serve(partial, Some(ErrorKind::TimedOut)).is_err());
    }

    /// A connection over memory for [`handle_connection`]: reads `input`, keeps what is written,
    /// and records the call that ends the pre-`HELLO` deadline.
    struct Memory {
        input: Cursor<Vec<u8>>,
        out: Vec<u8>,
        cleared: bool,
    }

    /// Writes one message into a [`Memory`]'s input.
    type Say<'a> = &'a dyn Fn(&mut Vec<u8>);

    impl Memory {
        fn new(messages: &[Say<'_>]) -> Self {
            let mut input = Vec::new();
            for write in messages {
                write(&mut input);
            }
            Self {
                input: Cursor::new(input),
                out: Vec::new(),
                cleared: false,
            }
        }
    }

    impl Read for Memory {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for Memory {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.out.write(buf)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl crate::blocks::deadline_stream::TimeoutRead for Memory {
        fn set_read_timeout(&mut self, _: Option<std::time::Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for Memory {
        fn set_write_timeout(&mut self, _timeout: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl ClearHandshakeTimeout for &mut Memory {
        fn clear_handshake_timeout(&mut self, _timeouts: &ConnectionTimeouts) {
            self.cleared = true;
        }
    }

    /// A viewer `HELLO` of this protocol version. `handshake::local_hello` is `render`-only, and a
    /// library-only build skips the build-hash check, so the hashes are zero.
    fn viewer_hello() -> pleochroma_net::messages::Hello {
        pleochroma_net::messages::Hello::viewer(
            pleochroma_net::messages::PROTOCOL_VERSION,
            [0; 8],
            [0; 8],
        )
    }

    fn say_hello(into: &mut Vec<u8>) {
        pleochroma_net::messages::write_message(into, &viewer_hello()).unwrap();
    }

    fn say(message: ClientMessage) -> impl Fn(&mut Vec<u8>) {
        move |into| pleochroma_net::messages::write_message(into, &message).unwrap()
    }

    /// The library-only handler end to end, over memory (run by `cargo test` of a build without
    /// the `worker` feature, `--no-default-features`: this module exists only there): the `HELLO`
    /// gate ends the pre-`HELLO` deadline, the `WELCOME` advertises no render capability, a
    /// library request is answered, and the peer's close ends the connection cleanly. `PING` and
    /// `PONG` are `render`-feature variants of pleochroma-net (only render-capable peers join a
    /// coordinator), so this build neither names nor answers them.
    /// Fails when the handler stops answering the request, advertises a render capacity, or
    /// turns the close into an error.
    #[test]
    fn a_library_only_connection_pairs_answers_and_ends_cleanly() {
        let mut memory = Memory::new(&[
            &say_hello,
            &say(ClientMessage::Library(Box::new(
                pleochroma_net::library::LibraryRequest::FilterOptions,
            ))),
        ]);

        let result = handle_connection(
            &mut memory,
            &LibraryHandle::absent(None),
            None,
            None,
            &ConnectionTimeouts::default(),
        );

        assert!(result.is_ok(), "{result:?}");
        assert!(memory.cleared, "the pre-HELLO deadline was ended");
        let mut out = Cursor::new(memory.out);
        let welcome: Welcome = pleochroma_net::messages::read_message(&mut out).unwrap();
        assert!(
            welcome.render.is_none(),
            "a library-only worker offers no render capacity"
        );
        let response: pleochroma_net::library::LibraryResponse =
            pleochroma_net::messages::read_message(&mut out).unwrap();
        assert!(
            matches!(response, pleochroma_net::library::LibraryResponse::Error(_)),
            "an absent library answers with its plain error: {response:?}"
        );
        assert_eq!(
            usize::try_from(out.position()).unwrap(),
            out.get_ref().len(),
            "nothing else was written"
        );
    }

    /// A `HELLO` of another protocol version is refused with the build-mismatch code before any
    /// `WELCOME`, on the library-only handler too.
    #[test]
    fn a_library_only_connection_refuses_another_protocol_version() {
        let mut hello = viewer_hello();
        hello.protocol_version += 1;
        let mut memory = Memory::new(&[&move |into: &mut Vec<u8>| {
            pleochroma_net::messages::write_message(into, &hello).unwrap();
        }]);

        let result = handle_connection(
            &mut memory,
            &LibraryHandle::absent(None),
            None,
            None,
            &ConnectionTimeouts::default(),
        );

        assert!(result.is_ok(), "{result:?}");
        let mut out = Cursor::new(memory.out);
        let refusal: ErrorMsg = pleochroma_net::messages::read_message(&mut out).unwrap();
        assert_eq!(refusal.code, error_codes::BUILD_MISMATCH);
        assert_eq!(
            usize::try_from(out.position()).unwrap(),
            out.get_ref().len(),
            "no WELCOME follows the refusal"
        );
    }
}

/// The replies of the library-only handler are bound by one deadline for the whole reply.
#[cfg(test)]
mod reply_deadline_tests {
    use super::*;
    use crate::test_support::{clock::ManualClock, trickle::TricklePeer};
    use pleochroma_net::messages::ClientMessage;

    /// A [`TricklePeer`] that is a connection of the handler: it sends `HELLO` (and then the
    /// requests of the test) and has no handshake deadline to end.
    struct Paced<'a>(TricklePeer<'a>);

    impl Read for Paced<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Paced<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.write(buf)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }

    impl crate::blocks::deadline_stream::TimeoutRead for Paced<'_> {
        fn set_read_timeout(&mut self, _: Option<std::time::Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for Paced<'_> {
        fn set_write_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
            self.0.set_write_timeout(timeout)
        }
    }

    impl ClearHandshakeTimeout for &mut Paced<'_> {
        fn clear_handshake_timeout(&mut self, _timeouts: &ConnectionTimeouts) {}
    }

    fn framed(message: &impl serde::Serialize) -> Vec<u8> {
        let mut bytes = Vec::new();
        pleochroma_net::messages::write_message(&mut bytes, message).unwrap();
        bytes
    }

    fn library_request() -> ClientMessage {
        ClientMessage::Library(Box::new(
            pleochroma_net::library::LibraryRequest::FilterOptions,
        ))
    }

    /// The library reply of the loop, written to a peer that takes one byte per second under a
    /// bound of 5 s, ends `TimedOut` at the one deadline of the whole reply, after the bytes the
    /// deadline allows, and the standing bound is put back. Fails when
    /// `serve_library_until_closed` answers through a plain write: no reply deadline, the whole
    /// reply is taken.
    #[test]
    fn a_library_reply_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
        let clock = ManualClock::new();
        let started = clock.now();
        let bound = Duration::from_secs(5);
        let replies = ConnectionTimeouts::all(bound)
            .replies(bound)
            .on_clock(&clock);
        let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), framed(&library_request()));

        let Err(error) =
            serve_library_until_closed(&mut peer, &LibraryHandle::absent(None), bound, &replies)
        else {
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
            Some(bound),
            "the standing bound is back"
        );
    }

    #[test]
    fn a_refusal_after_clearing_the_handshake_timeout_has_its_own_deadline() {
        let clock = ManualClock::new();
        let start = clock.now();
        let timeouts = ConnectionTimeouts::all(Duration::from_secs(5));
        let hello = pleochroma_net::messages::Hello::viewer(
            pleochroma_net::messages::PROTOCOL_VERSION + 1,
            [0; 8],
            [0; 8],
        );
        let mut peer = Paced(TricklePeer::new(
            &clock,
            Duration::from_secs(1),
            framed(&hello),
        ));
        serve_connection(
            &mut peer,
            (&LibraryHandle::absent(None), None, None),
            &timeouts,
            &timeouts.standing_replies().on_clock(&clock),
        )
        .expect("the refusal is best effort");
        assert_eq!(clock.now() - start, timeouts.standing_write);
        assert_eq!(peer.0.taken, 5);
        assert_eq!(peer.0.write_timeout, Some(timeouts.standing_write));
    }

    /// The `WELCOME` of the handler, written to a peer that takes one byte per second under a
    /// bound of 5 s, ends at the deadline of the whole reply. Fails when `serve_connection`
    /// writes the `WELCOME` straight to the stream.
    #[test]
    fn a_welcome_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
        let clock = ManualClock::new();
        let started = clock.now();
        let bound = Duration::from_secs(5);
        let timeouts = ConnectionTimeouts::all(bound);
        let replies = timeouts.replies(bound).on_clock(&clock);
        let hello = pleochroma_net::messages::Hello::viewer(
            pleochroma_net::messages::PROTOCOL_VERSION,
            [0; 8],
            [0; 8],
        );
        let mut peer = Paced(TricklePeer::new(
            &clock,
            Duration::from_secs(1),
            framed(&hello),
        ));

        let Err(error) = serve_connection(
            &mut peer,
            (&LibraryHandle::absent(None), None, None),
            &timeouts,
            &replies,
        ) else {
            panic!("the deadline of the reply ends the write");
        };

        assert!(error.to_string().contains("deadline exceeded"), "{error}");
        assert_eq!(
            clock.now() - started,
            bound,
            "ended at the deadline, no later"
        );
        assert_eq!(peer.0.taken, 5, "one byte per second until the deadline");
    }
}
