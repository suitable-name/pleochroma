//! The socket under a connection while it has not said `HELLO` yet.
//!
//! A TLS stream reads whole records: one `read` on a `rustls::StreamOwned` loops over socket reads
//! until a record has produced plaintext, and a peer that sends a record header and then one byte
//! per socket-timeout window keeps that single `read` inside the loop for days. A deadline checked
//! once before the `read` (above the TLS stream) never fires. So the deadline lives *under* the TLS
//! stream: [`PreHelloSocket`] is the socket of the `StreamOwned`, holds one absolute deadline for
//! the whole pre-protocol phase (the TLS handshake and the `HELLO`, or the enrollment request) and
//! re-arms the socket's timeout to the time that is left before every read and write
//! ([`crate::blocks::deadline_stream::DeadlineStream`]).
//!
//! The deadline ends when the owner of the stream takes over the timeouts: the first
//! [`PreHelloSocket::set_read_timeout`] or [`PreHelloSocket::set_write_timeout`] (what the
//! connection handler does as soon as the `HELLO` is in) clears it, and the socket reads and writes
//! as a plain `TcpStream` from then on, with one difference: a write whose write timeout elapsed
//! fails with `TimedOut` on every platform
//! ([`crate::blocks::deadline_stream::write_bound_elapsed_as_timed_out`]), so the TLS stream above
//! ends that `write` at the connection's write bound instead of reading on under the read timeout.

use crate::blocks::{
    clock::{Clock, SystemClock},
    deadline_stream::{DeadlineStream, write_bound_elapsed_as_timed_out},
};
use std::{
    fmt,
    io::{self, Read, Write},
    net::TcpStream,
    ops::Deref,
    sync::Arc,
    time::{Duration, Instant},
};

/// Names the phase in the `TimedOut` message.
const PHASE: &str = "pre-HELLO phase";

/// The clock a [`PreHelloSocket`] measures its deadline on.
pub type SharedClock = Arc<dyn Clock + Send + Sync>;

/// A `TcpStream` with an optional deadline for everything the owner has not yet taken over.
pub struct PreHelloSocket {
    tcp: TcpStream,
    deadline: Option<Instant>,
    clock: SharedClock,
}

impl fmt::Debug for PreHelloSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreHelloSocket")
            .field("tcp", &self.tcp)
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

impl PreHelloSocket {
    /// `tcp` with no deadline (a connection that is past its first message).
    #[must_use]
    pub fn new(tcp: TcpStream) -> Self {
        Self {
            tcp,
            deadline: None,
            clock: Arc::new(SystemClock),
        }
    }

    /// `tcp` that must finish the pre-protocol phase by `deadline`.
    #[must_use]
    pub fn until(tcp: TcpStream, deadline: Instant) -> Self {
        Self::with_clock(tcp, deadline, Arc::new(SystemClock))
    }

    /// `tcp` that must finish the pre-protocol phase by `deadline` on `clock` (tests move the
    /// clock by hand instead of waiting).
    #[must_use]
    pub fn with_clock(tcp: TcpStream, deadline: Instant, clock: SharedClock) -> Self {
        Self {
            tcp,
            deadline: Some(deadline),
            clock,
        }
    }

    /// `tcp` that must finish the pre-protocol phase within `budget` from now.
    #[must_use]
    pub fn within(tcp: TcpStream, budget: Duration) -> Self {
        let now = Instant::now();
        // A budget too large to represent means no deadline in practice.
        let deadline = now
            .checked_add(budget)
            .or_else(|| now.checked_add(Duration::from_hours(365 * 24)));
        Self::until(tcp, deadline.unwrap_or(now))
    }

    /// The current time on this socket's clock.
    #[must_use]
    pub fn now(&self) -> Instant {
        self.clock.now()
    }

    /// The deadline in force, if any.
    #[must_use]
    pub const fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Replaces the deadline (a later phase of the same connection that has a budget of its own).
    pub const fn set_deadline(&mut self, deadline: Instant) {
        self.deadline = Some(deadline);
    }

    /// Ends the deadline: the owner sets the timeouts itself from here on.
    pub const fn end_deadline(&mut self) {
        self.deadline = None;
    }

    /// Sets the read timeout of the socket and ends the deadline: whoever sets a timeout of its
    /// own has taken the pre-protocol phase over.
    ///
    /// # Errors
    ///
    /// The error of the socket.
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.deadline = None;
        self.tcp.set_read_timeout(timeout)
    }

    /// Sets the write timeout of the socket and ends the deadline (see
    /// [`Self::set_read_timeout`]).
    ///
    /// # Errors
    ///
    /// The error of the socket.
    pub fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.deadline = None;
        self.tcp.set_write_timeout(timeout)
    }

    /// The socket underneath.
    #[must_use]
    pub fn into_inner(self) -> TcpStream {
        self.tcp
    }
}

impl Deref for PreHelloSocket {
    type Target = TcpStream;

    fn deref(&self) -> &TcpStream {
        &self.tcp
    }
}

impl PreHelloSocket {
    /// The socket under the deadline in force, on this socket's clock.
    fn guarded(&self, deadline: Instant) -> DeadlineStream<&TcpStream, &(dyn Clock + Send + Sync)> {
        DeadlineStream::with_clock(&self.tcp, deadline, &*self.clock).labelled(PHASE)
    }
}

impl Read for PreHelloSocket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.deadline {
            Some(deadline) => self.guarded(deadline).read(buf),
            None => (&self.tcp).read(buf),
        }
    }
}

impl Write for PreHelloSocket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.deadline {
            Some(deadline) => self.guarded(deadline).write(buf),
            None => write_bound_elapsed_as_timed_out((&self.tcp).write(buf)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.deadline {
            Some(deadline) => self.guarded(deadline).flush(),
            None => write_bound_elapsed_as_timed_out((&self.tcp).flush()),
        }
    }
}

impl crate::blocks::deadline_stream::TimeoutRead for PreHelloSocket {
    fn set_payload_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    fn set_read_timeout(&mut self, duration: Option<Duration>) -> io::Result<()> {
        Self::set_read_timeout(self, duration)
    }

    fn readiness_socket(&self) -> Option<std::net::TcpStream> {
        self.tcp.try_clone().ok()
    }
}

impl crate::blocks::deadline_stream::TimeoutWrite for PreHelloSocket {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> io::Result<()> {
        Self::set_write_timeout(self, duration)
    }

    fn set_reply_timeout(
        &mut self,
        deadline: Instant,
        _remaining: Option<Duration>,
    ) -> io::Result<()> {
        // A pre-HELLO refusal must not extend the handshake deadline. Every raw write that
        // rustls makes is guarded by the earlier deadline until the standing bound is restored.
        self.set_deadline(
            self.deadline
                .map_or(deadline, |active| active.min(deadline)),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::PreHelloSocket;
    use std::{
        io::{self, Read, Write},
        net::{TcpListener, TcpStream},
        time::{Duration, Instant},
    };

    /// A connected pair: (server side, client side).
    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let client = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
        let (server, _) = listener.accept().expect("accept");
        (server, client)
    }

    /// One outer write must not restart the lower socket's pre-HELLO deadline.
    #[test]
    fn a_reply_cannot_extend_the_deadline_of_the_socket_under_tls() {
        use crate::{
            blocks::{clock::Clock, deadline_stream::write_within},
            test_support::clock::ManualClock,
        };
        use std::sync::Arc;
        let (server, _peer) = pair();
        let clock = Arc::new(ManualClock::new());
        let mut socket = PreHelloSocket::with_clock(server, clock.now(), clock.clone());
        let later = clock.now() + Duration::from_secs(8);
        let result = write_within(
            &mut socket,
            later,
            clock.as_ref(),
            "handshake refusal",
            Duration::from_secs(6),
            |out| out.write_all(b"refusal"),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(socket.deadline().is_none(), "the ordinary bound is back");
        socket.write_all(b"ok").unwrap();
    }

    /// A peer that says nothing is let go with `TimedOut` at the deadline, whatever
    /// socket timeout was armed before (here none: the read would block for ever).
    #[test]
    fn a_silent_peer_ends_with_timed_out_at_the_deadline() {
        let (server, _client) = pair();
        let mut socket = PreHelloSocket::within(server, Duration::from_millis(50));
        let mut byte = [0_u8; 1];
        let error = socket.read(&mut byte).expect_err("the peer says nothing");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("pre-HELLO phase"), "{error}");
    }

    /// A deadline that has passed refuses at once, for reads and for writes.
    #[test]
    fn a_passed_deadline_refuses_every_call_without_touching_the_socket() {
        let (server, mut client) = pair();
        client.write_all(b"x").expect("the peer sends one byte");
        let mut socket = PreHelloSocket::until(server, Instant::now());
        let mut byte = [0_u8; 1];
        assert_eq!(
            socket.read(&mut byte).expect_err("no time left").kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(
            socket.write(b"y").expect_err("no time left").kind(),
            io::ErrorKind::TimedOut
        );
    }

    /// Taking over the timeouts ends the deadline, and the socket is a plain one again.
    #[test]
    fn setting_a_timeout_ends_the_deadline() {
        let (server, mut client) = pair();
        client.write_all(b"x").expect("the peer sends one byte");
        let mut socket = PreHelloSocket::until(server, Instant::now());
        assert!(socket.deadline().is_some());
        socket
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("the timeout is set");
        assert!(socket.deadline().is_none());
        let mut byte = [0_u8; 1];
        assert_eq!(socket.read(&mut byte).expect("the byte is read"), 1);
        assert_eq!(byte[0], b'x');
    }

    /// The other timeout ends it too, and a socket made without a deadline has none.
    #[test]
    fn the_write_timeout_ends_the_deadline_and_a_plain_socket_has_none() {
        let (server, _client) = pair();
        let mut socket = PreHelloSocket::until(server, Instant::now());
        socket
            .set_write_timeout(Some(Duration::from_secs(30)))
            .expect("the timeout is set");
        assert!(socket.deadline().is_none());
        let (plain, _peer) = pair();
        assert!(PreHelloSocket::new(plain).deadline().is_none());
    }

    /// Past the deadline, a write to a peer that stopped reading ends at the write timeout with
    /// `TimedOut`, also where the platform reports `WouldBlock` (Linux). rustls takes a
    /// `WouldBlock` from the socket as "not now" and reads on under the read timeout, armed to none
    /// here: the write would then block for ever. Fails if the kind is left as the platform's.
    #[test]
    fn a_write_past_its_bound_is_timed_out_after_the_deadline_ended() {
        let (server, _never_reads) = pair();
        let mut socket = PreHelloSocket::new(server);
        socket
            .set_write_timeout(Some(Duration::from_millis(50)))
            .expect("the timeout is set");
        socket.set_read_timeout(None).expect("no read timeout");
        let chunk = vec![0_u8; 1 << 16];
        let error = loop {
            if let Err(error) = socket.write(&chunk) {
                break error;
            }
        };
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
    }
}
