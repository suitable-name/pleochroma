//! A TCP stream whose reads and writes share one absolute deadline: the clock of one
//! enrollment exchange.

use super::CLAIM_IO_TIMEOUT;
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

/// A TCP stream whose every read and write waits at most until one absolute deadline (and
/// never longer than [`CLAIM_IO_TIMEOUT`] for one call).
///
/// The socket timeout is re-armed with the time left before each call, so a peer that
/// answers a byte at a time cannot keep a handshake or an exchange alive past the
/// deadline: once it has passed, every call fails with `TimedOut`.
pub(super) struct DeadlineTcp {
    tcp: TcpStream,
    deadline: Instant,
}

impl DeadlineTcp {
    pub(super) const fn new(tcp: TcpStream, deadline: Instant) -> Self {
        Self { tcp, deadline }
    }

    /// The timeout for the next call, or `TimedOut` if the deadline has passed.
    fn time_left(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the enrollment exchange took too long",
            ));
        }
        Ok(left.min(CLAIM_IO_TIMEOUT))
    }
}

impl Read for DeadlineTcp {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.tcp.set_read_timeout(Some(self.time_left()?))?;
        self.tcp.read(buf)
    }
}

impl Write for DeadlineTcp {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tcp.set_write_timeout(Some(self.time_left()?))?;
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}
