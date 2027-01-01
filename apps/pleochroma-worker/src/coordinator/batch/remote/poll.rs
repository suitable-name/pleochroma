//! Reading one stream event from a held connection without ever stopping inside a frame.
//!
//! [`ConnIo`] lends a `dyn WorkerConn` to the framing helpers (it is `Read`, `Write` and
//! `TimeoutRead`); [`poll_event`] waits a short time for the first byte only and then reads the
//! whole event and its payload frame under a longer bound, with the same
//! `pleochroma_net::messages::read_stream_event` the other coordinator readers use.

use super::bound::read_within_budget;
use crate::{
    coordinator::WorkerConn,
    stream_emit::{TimeoutCache, TimeoutRead},
};
use pleochroma_net::messages::StreamEvent;
use std::{
    io::{self, ErrorKind, Read, Write},
    time::{Duration, Instant},
};

/// One event with the raw payload frame that goes with it.
pub(super) type Polled = (StreamEvent, Option<Vec<u8>>);

/// A held connection as a byte stream whose read timeout [`TimeoutCache`] can set.
///
/// Every timeout change also sets the write timeout, so a write never blocks longer than that.
pub(super) struct ConnIo<'a> {
    conn: &'a mut dyn WorkerConn,
    write: Duration,
}

impl<'a> ConnIo<'a> {
    /// Wraps `conn`; every write is bounded by `write`.
    pub(super) const fn new(conn: &'a mut dyn WorkerConn, write: Duration) -> Self {
        Self { conn, write }
    }
}

impl Read for ConnIo<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.conn.read(buf)
    }
}

impl Write for ConnIo<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.conn.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.conn.flush()
    }
}

impl TimeoutRead for ConnIo<'_> {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> io::Result<()> {
        self.conn.set_timeouts(duration, Some(self.write))
    }
}

/// Waits up to `poll` for the first byte of a stream event and reads the rest of it, and its
/// payload frame, under `rest` per read and one total budget for the whole event (see
/// `bound`): `rest` plus the time a link at the floor rate needs for the bytes.
///
/// `waits` is `(poll, rest)`; `now` is the clock the total budget reads (`Instant::now` outside
/// a test).
///
/// `Ok(None)` means nothing arrived and the stream is intact. A timeout can only land before the
/// first byte; after it, a stall or a drip is an error.
///
/// # Errors
///
/// The reason (for the lane's `Lost`) when the peer closed, the socket failed, or the bytes were
/// not a whole, valid event; the connection must then be discarded.
pub(super) fn poll_event(
    io: &mut ConnIo<'_>,
    cache: &mut TimeoutCache,
    (poll, rest): (Duration, Duration),
    now: impl FnMut() -> Instant,
) -> Result<Option<Polled>, String> {
    cache
        .apply(io, Some(poll))
        .map_err(|e| format!("the read timeout could not be set: {e}"))?;
    let mut first = [0_u8; 1];
    loop {
        match io.read(&mut first) {
            Ok(0) => return Err("the worker closed the connection".to_owned()),
            Ok(_) => break,
            Err(e) if pleochroma_net::framing::is_read_timeout(&e) => return Ok(None),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("reading from the worker failed: {e}")),
        }
    }
    cache
        .apply(io, Some(rest))
        .map_err(|e| format!("the read timeout could not be set: {e}"))?;
    read_within_budget(first[0], io, rest, now)
        .map(Some)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::messages::{BatchDone, write_stream_event};
    use std::collections::VecDeque;

    /// A held connection that reads from a script and records its timeouts.
    struct FakeConn {
        reads: VecDeque<io::Result<Vec<u8>>>,
        timeouts: Vec<Option<Duration>>,
    }

    impl FakeConn {
        fn new(reads: Vec<io::Result<Vec<u8>>>) -> Self {
            Self {
                reads: reads.into(),
                timeouts: Vec::new(),
            }
        }
    }

    impl Read for FakeConn {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.reads.pop_front() {
                None => Err(ErrorKind::WouldBlock.into()),
                Some(Err(e)) => Err(e),
                Some(Ok(mut bytes)) => {
                    let n = bytes.len().min(buf.len());
                    buf[..n].copy_from_slice(&bytes[..n]);
                    if n < bytes.len() {
                        self.reads.push_front(Ok(bytes.split_off(n)));
                    }
                    Ok(n)
                }
            }
        }
    }

    impl Write for FakeConn {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl WorkerConn for FakeConn {
        fn set_timeouts(&mut self, read: Option<Duration>, _: Option<Duration>) -> io::Result<()> {
            self.timeouts.push(read);
            Ok(())
        }
    }

    const POLL: Duration = Duration::from_millis(20);
    const REST: Duration = Duration::from_secs(5);

    fn poll(conn: &mut FakeConn) -> Result<Option<Polled>, String> {
        let mut io = ConnIo::new(conn, REST);
        poll_event(
            &mut io,
            &mut TimeoutCache::new(),
            (POLL, REST),
            Instant::now,
        )
    }

    fn done_bytes() -> Vec<u8> {
        let event = StreamEvent::BatchDone(BatchDone {
            request_id: 3,
            cancelled: false,
        });
        let mut bytes = Vec::new();
        write_stream_event(&mut bytes, &event, None).expect("a batch end encodes");
        bytes
    }

    /// Nothing within the poll wait is no event and no error, and only the short poll
    /// timeout was set.
    #[test]
    fn a_quiet_connection_polls_to_nothing() {
        let mut conn = FakeConn::new(vec![]);
        assert!(matches!(poll(&mut conn), Ok(None)));
        assert_eq!(conn.timeouts, [Some(POLL)]);
    }

    /// A closed connection is an error with its reason.
    #[test]
    fn a_closed_connection_is_an_error() {
        let mut conn = FakeConn::new(vec![Ok(Vec::new())]);
        let why = poll(&mut conn).expect_err("a closed connection is lost");
        assert!(why.contains("closed the connection"), "{why}");
    }

    /// A whole event is returned; the poll timeout is replaced by the longer one once
    /// the first byte is in.
    #[test]
    fn a_whole_event_is_read_under_the_longer_timeout() {
        let mut conn = FakeConn::new(vec![Ok(done_bytes())]);
        let Ok(Some((event, payload))) = poll(&mut conn) else {
            panic!("a whole event is read");
        };
        assert!(matches!(event, StreamEvent::BatchDone(d) if d.request_id == 3));
        assert!(payload.is_none());
        assert_eq!(conn.timeouts, [Some(POLL), Some(REST)]);
    }

    /// A connection that delivers one byte per read and moves a fake clock by `step` on each.
    struct Dripping {
        data: Vec<u8>,
        pos: usize,
        step: Duration,
        clock: std::sync::Arc<std::sync::Mutex<Instant>>,
    }

    impl Read for Dripping {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            *self.clock.lock().unwrap() += self.step;
            let n = usize::from(self.pos < self.data.len() && !buf.is_empty());
            if n == 1 {
                buf[0] = self.data[self.pos];
                self.pos += 1;
            }
            Ok(n)
        }
    }

    impl Write for Dripping {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl WorkerConn for Dripping {
        fn set_timeouts(&mut self, _: Option<Duration>, _: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    /// Through `poll_event` itself, an event that drips one byte every few seconds is cut
    /// off by the total budget after a few bytes, never read to its end. Each read moves the made-up
    /// clock by 3 s against a 5 s budget.
    #[test]
    fn an_event_that_drips_is_cut_off_by_the_total_budget() {
        let clock = std::sync::Arc::new(std::sync::Mutex::new(Instant::now()));
        let mut conn = Dripping {
            data: done_bytes(),
            pos: 0,
            step: Duration::from_secs(3),
            clock: std::sync::Arc::clone(&clock),
        };
        let why = {
            let mut io = ConnIo::new(&mut conn, REST);
            let reading = std::sync::Arc::clone(&clock);
            poll_event(&mut io, &mut TimeoutCache::new(), (POLL, REST), move || {
                *reading.lock().unwrap()
            })
            .expect_err("a dripping event runs out of its budget")
        };
        assert!(why.contains("not complete within its budget"), "{why}");
        assert!(conn.pos <= 4, "read {} bytes before the cut", conn.pos);
    }

    /// A stall after the first byte is an error: the stream is no longer on an event
    /// boundary.
    #[test]
    fn a_stall_after_the_first_byte_is_an_error() {
        let bytes = done_bytes();
        let mut conn = FakeConn::new(vec![Ok(bytes[..1].to_vec())]);
        assert!(poll(&mut conn).is_err());
    }
}
