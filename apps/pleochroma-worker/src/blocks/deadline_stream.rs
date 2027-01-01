//! One absolute deadline for a whole exchange on a socket.
//!
//! A per-read timeout restarts with every read, so a peer that sends one byte per interval keeps
//! an exchange alive for ever. [`DeadlineStream`] holds one absolute deadline and re-arms the
//! read or write timeout of the socket underneath to the time left before every call. When the
//! time is used up the call fails with `TimedOut` without touching the socket.
//!
//! The wrapper is a plain `Read + Write`, so it goes under a TLS stream
//! (`rustls::StreamOwned::new(connection, DeadlineStream::new(socket, deadline))`): the reads
//! and writes rustls performs inside the handshake and inside later calls all go through it.
//! The timeouts stay armed at the last value when the wrapper is taken apart with
//! [`DeadlineStream::into_inner`]; the caller sets the timeout its next phase needs.

use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

use super::clock::{Clock, SystemClock};

/// A socket whose read and write timeouts can be set.
pub trait SocketTimeouts {
    /// Sets the timeout of one read (`None` blocks).
    ///
    /// # Errors
    ///
    /// The error of the socket, and for a zero duration.
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()>;

    /// Sets the timeout of one write (`None` blocks).
    ///
    /// # Errors
    ///
    /// The error of the socket, and for a zero duration.
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()>;
}

impl SocketTimeouts for TcpStream {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        Self::set_read_timeout(&*self, timeout)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        Self::set_write_timeout(&*self, timeout)
    }
}

impl SocketTimeouts for &TcpStream {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }
}

impl<S: SocketTimeouts + ?Sized> SocketTimeouts for &mut S {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_read_timeout(timeout)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_write_timeout(timeout)
    }
}

/// A write on a blocking socket whose write timeout elapsed, as `TimedOut` on every platform.
///
/// The socket reports an elapsed write timeout as `WouldBlock` on Unix and as `TimedOut` on
/// Windows. Under a TLS stream the two kinds do different things: rustls reads a `WouldBlock`
/// from a socket write as "not now", and the same `write` call goes on to read the socket under
/// its *read* timeout (none at all while a coordinator relays a reply). The write then outlasts
/// its bound by that read timeout and the peer that stopped reading keeps its connection. A
/// `TimedOut` ends the call at the bound. Every socket that sits under a TLS stream for longer
/// than a deadline passes its writes and flushes through this.
///
/// # Errors
///
/// `result`'s error, a `WouldBlock` turned into `TimedOut`.
pub fn write_bound_elapsed_as_timed_out<T>(result: io::Result<T>) -> io::Result<T> {
    result.map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "the write bound elapsed: the peer stopped reading",
            )
        } else {
            error
        }
    })
}

/// A stream that can have a short read timeout applied, so `run_stream`'s emitter loop
/// can poll for an incoming `CANCEL` without ever blocking longer than the timeout.
///
/// Implemented for the real transports (`TcpStream`, and `rustls::StreamOwned` wrapping
/// one) by delegating to the underlying socket. A test double can implement this to
/// toggle its own "exhausted input means `WouldBlock`, not EOF" behavior -- see
/// `serve::tests::fixtures::DuplexHalf`.
pub trait TimeoutRead {
    /// # Errors
    ///
    /// Returns whatever the underlying transport's own timeout-setting call returns.
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()>;

    /// Supplies a deadline to a socket beneath TLS while one payload read is in progress.
    /// A plain transport only needs the ordinary per-call timeout.
    fn set_payload_deadline(&mut self, _deadline: Option<Instant>) {}

    /// A second handle on the raw socket under this stream, so a watcher thread can block in
    /// `peek` until the peer sends something (or closes) while the emitter waits on its one
    /// channel (see `emitter::watch`). Every real transport returns one (a `TcpStream` clones
    /// itself, TLS and the wrappers hand on the socket underneath). `None` is for test doubles
    /// that have no socket: the emitter then falls back to the old timed poll of the stream.
    fn readiness_socket(&self) -> Option<std::net::TcpStream> {
        None
    }

    /// Whether the next read would return bytes without waiting on the socket: input the
    /// transport already holds (TLS plaintext decrypted from bytes read earlier). Such input is
    /// invisible to `peek` on the raw socket, so the emitter asks before it waits.
    fn has_buffered_input(&mut self) -> bool {
        false
    }
}

impl TimeoutRead for std::net::TcpStream {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        Self::set_read_timeout(self, duration)
    }

    fn readiness_socket(&self) -> Option<std::net::TcpStream> {
        self.try_clone().ok()
    }
}

impl<C, T, S> TimeoutRead for rustls::StreamOwned<C, T>
where
    C: std::ops::DerefMut + std::ops::Deref<Target = rustls::ConnectionCommon<S>>,
    T: TimeoutRead + Read + Write,
    S: rustls::SideData,
{
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.sock.set_read_timeout(duration)
    }

    fn set_payload_deadline(&mut self, deadline: Option<Instant>) {
        self.sock.set_payload_deadline(deadline);
    }

    fn readiness_socket(&self) -> Option<std::net::TcpStream> {
        self.sock.readiness_socket()
    }

    /// Plaintext rustls has decrypted already. A TLS error counts as input: the read then
    /// surfaces it.
    fn has_buffered_input(&mut self) -> bool {
        self.conn
            .process_new_packets()
            .map_or(true, |state| state.plaintext_bytes_to_read() > 0)
    }
}

/// Mirrors `std::io::Read`/`Write`'s blanket impls for `&mut T`, so a test can drive
/// `run_stream` through a `&mut` test double and still inspect it afterward.
impl<T: TimeoutRead + ?Sized> TimeoutRead for &mut T {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        (**self).set_read_timeout(duration)
    }

    fn set_payload_deadline(&mut self, deadline: Option<Instant>) {
        (**self).set_payload_deadline(deadline);
    }

    fn readiness_socket(&self) -> Option<std::net::TcpStream> {
        (**self).readiness_socket()
    }

    fn has_buffered_input(&mut self) -> bool {
        (**self).has_buffered_input()
    }
}

/// A view of `S` with a read timeout to set and no write timeout, so a [`DeadlineStream`] can
/// bound the reads of a payload.
struct ReadTimeouts<'a, S>(&'a mut S, Instant);

impl<S: Read + TimeoutRead> Read for ReadTimeouts<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.set_payload_deadline(Some(self.1));
        let result = self.0.read(buf);
        self.0.set_payload_deadline(None);
        result
    }
}

impl<S: TimeoutRead> SocketTimeouts for ReadTimeouts<'_, S> {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        TimeoutRead::set_read_timeout(&mut *self.0, timeout)
    }

    fn set_write_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
        // Nothing is written while a payload is read.
        Ok(())
    }
}

/// Reads the complete payload under a single deadline. On TLS the socket also enforces
/// that deadline during the raw reads of a single TLS record.
pub fn read_payload_within<S: Read + TimeoutRead, C: Clock, T>(
    stream: &mut S,
    budget: Duration,
    clock: C,
    label: &'static str,
    read: impl FnOnce(&mut dyn Read) -> T,
) -> T {
    let now = clock.now();
    let deadline = now.checked_add(budget).unwrap_or(now);
    let mut bounded =
        DeadlineStream::with_clock(ReadTimeouts(stream, deadline), deadline, clock).labelled(label);
    read(&mut bounded)
}

/// A stream that can have a write timeout applied.
///
/// A per-write bound stops a writer from blocking on one `write()` to a peer that stopped
/// reading: the streaming emitter arms the connection's streaming write bound with it, and
/// [`write_within`] re-arms it with the time left before a reply's deadline. The timeout ends
/// the connection, since a partly written length-prefixed frame cannot be abandoned without
/// desyncing the peer.
pub trait TimeoutWrite {
    /// # Errors
    ///
    /// Returns whatever the underlying transport's own timeout-setting call returns.
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> io::Result<()>;

    /// Arms one write of a reply. A TLS transport also carries the absolute deadline down to
    /// the socket because a single TLS write can perform several socket writes.
    ///
    /// # Errors
    ///
    /// Returns the transport's timeout-setting error.
    fn set_reply_timeout(
        &mut self,
        _deadline: Instant,
        remaining: Option<Duration>,
    ) -> io::Result<()> {
        self.set_write_timeout(remaining)
    }
}

#[cfg(test)]
impl TimeoutWrite for Vec<u8> {
    fn set_write_timeout(&mut self, _: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for TcpStream {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> io::Result<()> {
        Self::set_write_timeout(self, duration)
    }
}

impl<C, T: TimeoutWrite + Read + Write> TimeoutWrite for rustls::StreamOwned<C, T> {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> io::Result<()> {
        self.sock.set_write_timeout(duration)
    }

    fn set_reply_timeout(
        &mut self,
        deadline: Instant,
        remaining: Option<Duration>,
    ) -> io::Result<()> {
        self.sock.set_reply_timeout(deadline, remaining)
    }
}

impl<T: TimeoutWrite + ?Sized> TimeoutWrite for &mut T {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> io::Result<()> {
        (**self).set_write_timeout(duration)
    }

    fn set_reply_timeout(
        &mut self,
        deadline: Instant,
        remaining: Option<Duration>,
    ) -> io::Result<()> {
        (**self).set_reply_timeout(deadline, remaining)
    }
}

/// A view of a connection stream for its write side only: it forwards writes and sets only the
/// write timeout, so a [`DeadlineStream`] can bound a whole reply written to it.
struct WriteTimeouts<'a, S>(&'a mut S, Instant);

impl<S: Write> Write for WriteTimeouts<'_, S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl<S: TimeoutWrite> SocketTimeouts for WriteTimeouts<'_, S> {
    fn set_read_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
        // Nothing is read while a reply is written.
        Ok(())
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_reply_timeout(self.1, timeout)
    }
}

/// Runs `write` on `stream` under one absolute `deadline` for the whole reply, then puts the
/// per-write bound `restore` (the connection's standing one) back on the stream.
///
/// A per-write timeout restarts with every write, so a peer that takes one byte per interval
/// keeps a multi-megabyte reply alive for ever; here every write is armed with the time left
/// until `deadline` and ends `TimedOut` when none is left. Every non-streaming reply of a
/// connection goes through this.
pub fn write_within<S, C, T>(
    stream: &mut S,
    deadline: Instant,
    clock: C,
    label: &'static str,
    restore: Duration,
    write: impl FnOnce(&mut dyn Write) -> T,
) -> T
where
    S: Write + TimeoutWrite,
    C: Clock,
{
    let result = {
        let mut bounded =
            DeadlineStream::with_clock(WriteTimeouts(&mut *stream, deadline), deadline, clock)
                .labelled(label);
        write(&mut bounded)
    };
    if let Err(error) = TimeoutWrite::set_write_timeout(stream, Some(restore)) {
        tracing::debug!("could not put the write bound back after a reply: {error}");
    }
    result
}

/// A `Read + Write` over `S` that ends every call at one absolute deadline.
pub struct DeadlineStream<S, C = SystemClock> {
    inner: S,
    deadline: Instant,
    clock: C,
    label: &'static str,
}

impl<S> DeadlineStream<S> {
    /// Wraps `inner` with the absolute `deadline`, on the real clock.
    pub const fn new(inner: S, deadline: Instant) -> Self {
        Self::with_clock(inner, deadline, SystemClock)
    }

    /// Wraps `inner` with a deadline `budget` from now, on the real clock.
    ///
    /// A budget too large to represent as an instant means no deadline in practice: it is
    /// capped at one year.
    pub fn within(inner: S, budget: Duration) -> Self {
        let now = Instant::now();
        let deadline = now
            .checked_add(budget)
            .or_else(|| now.checked_add(Duration::from_hours(365 * 24)))
            .unwrap_or(now);
        Self::new(inner, deadline)
    }
}

impl<S, C: Clock> DeadlineStream<S, C> {
    /// Wraps `inner` with the absolute `deadline`, read against `clock`.
    pub const fn with_clock(inner: S, deadline: Instant, clock: C) -> Self {
        Self {
            inner,
            deadline,
            clock,
            label: "exchange",
        }
    }

    /// Names the exchange in the `TimedOut` message ("pre-HELLO handshake", "reply write").
    #[must_use]
    pub const fn labelled(mut self, label: &'static str) -> Self {
        self.label = label;
        self
    }

    /// The absolute deadline.
    pub const fn deadline(&self) -> Instant {
        self.deadline
    }

    /// The time left, zero once the deadline has passed.
    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(self.clock.now())
    }

    /// The socket underneath.
    pub const fn get_ref(&self) -> &S {
        &self.inner
    }

    /// The socket underneath, mutable.
    pub const fn get_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    /// Takes the wrapper apart. The timeouts stay armed at their last value.
    pub fn into_inner(self) -> S {
        self.inner
    }

    /// The time left, or `TimedOut` when none is.
    fn left(&self) -> io::Result<Duration> {
        let left = self.remaining();
        if left.is_zero() {
            Err(self.timed_out())
        } else {
            Ok(left)
        }
    }

    fn timed_out(&self) -> io::Error {
        io::Error::new(
            io::ErrorKind::TimedOut,
            format!("{} deadline exceeded", self.label),
        )
    }

    /// A timeout of the socket is the deadline we armed: report it as `TimedOut` on every
    /// platform (Unix reports `WouldBlock`).
    fn normalize<T>(&self, result: io::Result<T>) -> io::Result<T> {
        result.map_err(|error| match error.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => self.timed_out(),
            _ => error,
        })
    }
}

impl<S: Read + SocketTimeouts, C: Clock> Read for DeadlineStream<S, C> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.left()?;
        self.inner.set_read_timeout(Some(left))?;
        let result = self.inner.read(buf);
        self.normalize(result)
    }
}

impl<S: Write + SocketTimeouts, C: Clock> Write for DeadlineStream<S, C> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let left = self.left()?;
        self.inner.set_write_timeout(Some(left))?;
        let result = self.inner.write(buf);
        self.normalize(result)
    }

    fn flush(&mut self) -> io::Result<()> {
        let left = self.left()?;
        self.inner.set_write_timeout(Some(left))?;
        let result = self.inner.flush();
        self.normalize(result)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        io::{self, Read, Write},
        net::{TcpListener, TcpStream},
        time::{Duration, Instant},
    };

    use super::{DeadlineStream, SocketTimeouts, write_bound_elapsed_as_timed_out};
    use crate::blocks::clock::Clock;

    /// A write timeout that elapsed reads `TimedOut` whatever the platform reported, so a TLS
    /// stream above the socket ends its `write` instead of reading on; every other outcome
    /// passes unchanged. Fails if `WouldBlock` gets through or another kind is rewritten.
    #[test]
    fn an_elapsed_write_bound_is_timed_out_and_nothing_else_changes() {
        let would_block: io::Result<usize> = Err(io::ErrorKind::WouldBlock.into());
        let error = write_bound_elapsed_as_timed_out(would_block).expect_err("still an error");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("stopped reading"), "{error}");
        for kind in [
            io::ErrorKind::TimedOut,
            io::ErrorKind::BrokenPipe,
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::Interrupted,
        ] {
            let other: io::Result<usize> = Err(kind.into());
            assert_eq!(
                write_bound_elapsed_as_timed_out(other)
                    .expect_err("still an error")
                    .kind(),
                kind
            );
        }
        assert_eq!(
            write_bound_elapsed_as_timed_out(Ok(7_usize)).expect("passes"),
            7
        );
    }

    /// A real socket to a peer that never reads: once the buffers are full the next write ends at
    /// its write timeout, as `TimedOut` (Linux itself reports `WouldBlock`). Fails if the kind
    /// is left as the platform's.
    #[test]
    fn a_full_socket_write_ends_timed_out_at_its_write_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let writer = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
        let (_never_reads, _) = listener.accept().expect("accept");
        writer
            .set_write_timeout(Some(Duration::from_millis(50)))
            .expect("a write timeout");
        let chunk = vec![0_u8; 1 << 16];
        let error = loop {
            if let Err(error) = write_bound_elapsed_as_timed_out((&writer).write(&chunk)) {
                break error;
            }
        };
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
    }

    struct FakeClock {
        base: Instant,
        elapsed: Cell<Duration>,
    }

    impl FakeClock {
        fn new() -> Self {
            Self {
                base: Instant::now(),
                elapsed: Cell::new(Duration::ZERO),
            }
        }

        fn advance(&self, by: Duration) {
            self.elapsed.set(self.elapsed.get() + by);
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Instant {
            self.base + self.elapsed.get()
        }
    }

    /// A peer that hands over one byte per `interval` of fake time (read) or takes one byte
    /// per `interval` (write), and honours the timeout armed on it like a socket does.
    struct Trickle<'a> {
        clock: &'a FakeClock,
        interval: Duration,
        read_timeout: Option<Duration>,
        write_timeout: Option<Duration>,
        transferred: usize,
        armed: RefCell<Vec<Duration>>,
    }

    impl<'a> Trickle<'a> {
        fn new(clock: &'a FakeClock, interval: Duration) -> Self {
            Self {
                clock,
                interval,
                read_timeout: None,
                write_timeout: None,
                transferred: 0,
                armed: RefCell::new(Vec::new()),
            }
        }

        /// Spends one interval, or only the armed timeout when that is shorter.
        fn spend(&self, timeout: Option<Duration>) -> io::Result<()> {
            let timeout = timeout.expect("the wrapper always arms a timeout");
            self.armed.borrow_mut().push(timeout);
            if timeout < self.interval {
                self.clock.advance(timeout);
                return Err(io::ErrorKind::WouldBlock.into());
            }
            self.clock.advance(self.interval);
            Ok(())
        }
    }

    impl SocketTimeouts for Trickle<'_> {
        fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
            self.read_timeout = timeout;
            Ok(())
        }

        fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
            self.write_timeout = timeout;
            Ok(())
        }
    }

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.spend(self.read_timeout)?;
            buf[0] = b'x';
            self.transferred += 1;
            Ok(1)
        }
    }

    impl Write for Trickle<'_> {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            self.spend(self.write_timeout)?;
            self.transferred += 1;
            Ok(1)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_peer_that_trickles_one_byte_per_interval_is_cut_off_at_the_deadline() {
        let clock = FakeClock::new();
        let deadline = clock.now() + Duration::from_millis(3500);
        let peer = Trickle::new(&clock, Duration::from_secs(1));
        let mut stream = DeadlineStream::with_clock(peer, deadline, &clock);
        // 100 bytes would take 100 intervals; each single read is well inside a per-read
        // timeout of one interval, so only the whole-exchange deadline can end this.
        let mut buf = [0_u8; 100];
        let error = stream
            .read_exact(&mut buf)
            .expect_err("the deadline ends it");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        let peer = stream.into_inner();
        assert_eq!(peer.transferred, 3);
        // The last read was armed with the 0.5 s that were left, not with a whole interval.
        assert_eq!(
            peer.armed.borrow().last().copied(),
            Some(Duration::from_millis(500))
        );
    }

    #[test]
    fn every_call_is_armed_with_the_time_that_is_left() {
        let clock = FakeClock::new();
        let deadline = clock.now() + Duration::from_secs(10);
        let peer = Trickle::new(&clock, Duration::from_secs(1));
        let mut stream = DeadlineStream::with_clock(peer, deadline, &clock);
        let mut byte = [0_u8; 1];
        stream.read_exact(&mut byte).expect("first read");
        stream.read_exact(&mut byte).expect("second read");
        let armed: Vec<Duration> = stream.get_ref().armed.borrow().clone();
        assert_eq!(armed, vec![Duration::from_secs(10), Duration::from_secs(9)]);
    }

    #[test]
    fn a_write_that_trickles_is_cut_off_at_the_deadline_too() {
        let clock = FakeClock::new();
        let deadline = clock.now() + Duration::from_millis(2500);
        let peer = Trickle::new(&clock, Duration::from_secs(1));
        let mut stream = DeadlineStream::with_clock(peer, deadline, &clock);
        let error = stream
            .write_all(&[0_u8; 100])
            .expect_err("the deadline ends it");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(stream.into_inner().transferred, 2);
    }

    #[test]
    fn a_passed_deadline_fails_without_touching_the_socket() {
        let clock = FakeClock::new();
        let deadline = clock.now();
        let peer = Trickle::new(&clock, Duration::from_secs(1));
        let mut stream =
            DeadlineStream::with_clock(peer, deadline, &clock).labelled("pre-HELLO phase");
        let mut byte = [0_u8; 1];
        let error = stream.read(&mut byte).expect_err("no time left");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("pre-HELLO phase"));
        assert_eq!(
            stream.write(&[1]).expect_err("no time left").kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(
            stream.flush().expect_err("no time left").kind(),
            io::ErrorKind::TimedOut
        );
        let peer = stream.into_inner();
        assert!(peer.armed.borrow().is_empty());
        assert_eq!(peer.transferred, 0);
    }

    #[test]
    fn a_silent_tcp_peer_ends_with_timed_out_at_the_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        let client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        let (_silent_peer, _) = listener.accept().expect("accept");
        let mut stream = DeadlineStream::within(client, Duration::from_millis(50));
        let mut byte = [0_u8; 1];
        let error = stream.read(&mut byte).expect_err("the peer says nothing");
        // `WouldBlock` on Unix, `TimedOut` on Windows: the wrapper reports one kind.
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }
}
