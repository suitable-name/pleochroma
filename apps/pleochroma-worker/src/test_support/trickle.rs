//! A peer that reads one byte per interval, on a hand-driven clock.
//!
//! A per-write timeout restarts with every write, so a peer that takes one byte per interval
//! keeps a whole reply alive for ever. [`TricklePeer`] is that peer without a real socket: each
//! byte it takes moves a [`ManualClock`] on by one interval, and a write timeout shorter than the
//! interval ends the write with `WouldBlock` after the time that timeout allows, as a socket
//! does. A reply written under one absolute deadline ends at it; one written under a per-write
//! timeout never does.

use super::clock::ManualClock;
use crate::blocks::deadline_stream::TimeoutWrite;
use std::{
    io::{self, Cursor, Read, Write},
    time::Duration,
};

/// A connection that sends `input`, takes one byte per `interval` and keeps the write timeout
/// armed on it.
pub struct TricklePeer<'a> {
    clock: &'a ManualClock,
    interval: Duration,
    input: Cursor<Vec<u8>>,
    /// The write timeout armed last (`None` before any).
    pub write_timeout: Option<Duration>,
    /// The bytes taken so far.
    pub taken: usize,
    /// Exact prefix accepted before the deadline.
    pub bytes: Vec<u8>,
}

impl<'a> TricklePeer<'a> {
    /// A peer that takes one byte per `interval` of `clock` time and sends `input`.
    #[must_use]
    pub const fn new(clock: &'a ManualClock, interval: Duration, input: Vec<u8>) -> Self {
        Self {
            clock,
            interval,
            input: Cursor::new(input),
            write_timeout: None,
            taken: 0,
            bytes: Vec::new(),
        }
    }
}

impl Read for TricklePeer<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for TricklePeer<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(&byte) = buf.first() else {
            return Ok(0);
        };
        if let Some(bound) = self.write_timeout.filter(|bound| *bound < self.interval) {
            self.clock.advance(bound);
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.clock.advance(self.interval);
        self.bytes.push(byte);
        self.taken += 1;
        Ok(1)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl crate::blocks::deadline_stream::TimeoutRead for TricklePeer<'_> {
    fn set_read_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for TricklePeer<'_> {
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout = timeout;
        Ok(())
    }
}
