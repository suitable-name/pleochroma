//! A transport whose reads and writes share one absolute deadline: the clock of one
//! handshake or exchange. The transport and the clock are injected, so the deadline can be
//! tested without waiting for it.

use crate::framing;
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    sync::Arc,
    time::{Duration, Instant},
};

/// The time since a fixed origin. Production reads a monotonic clock; a test scripts it.
pub type Clock = Arc<dyn Fn() -> Duration + Send + Sync>;

/// The clock of production: the time since this call.
#[must_use]
pub fn real_clock() -> Clock {
    let origin = Instant::now();
    Arc::new(move || origin.elapsed())
}

/// A byte transport whose next read and next write can each be given a time limit.
pub trait TimedIo: Read + Write {
    /// Limits how long one read waits.
    ///
    /// # Errors
    ///
    /// The transport refuses the limit (a zero limit is refused by a socket).
    fn set_read_limit(&mut self, limit: Duration) -> io::Result<()>;

    /// Limits how long one write waits.
    ///
    /// # Errors
    ///
    /// The transport refuses the limit (a zero limit is refused by a socket).
    fn set_write_limit(&mut self, limit: Duration) -> io::Result<()>;
}

impl TimedIo for TcpStream {
    fn set_read_limit(&mut self, limit: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(limit))
    }

    fn set_write_limit(&mut self, limit: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(limit))
    }
}

/// A transport whose every read and write waits at most until one absolute deadline.
///
/// The limit is re-armed with the time left before each call, so a peer that answers a
/// byte at a time cannot keep a handshake or an exchange alive past the deadline: once it
/// has passed, every call fails with `TimedOut` before the transport is touched.
/// [`Self::capped`] also bounds one call, and [`Self::while_wanted`] ends a wait that
/// nobody needs any more.
///
/// No error of this type's own has the kind `Interrupted`, because `rustls` repeats a read
/// after that kind without end.
pub struct DeadlineIo<'a, S: TimedIo> {
    io: S,
    clock: Clock,
    deadline: Duration,
    what: &'static str,
    longest_call: Option<Duration>,
    wanted: Option<(Duration, &'a dyn Fn() -> bool)>,
}

impl<'a, S: TimedIo> DeadlineIo<'a, S> {
    /// `deadline` is a time on `clock`; `what` is the subject of the `TimedOut` text.
    #[must_use]
    pub const fn new(io: S, clock: Clock, deadline: Duration, what: &'static str) -> Self {
        Self {
            io,
            clock,
            deadline,
            what,
            longest_call: None,
            wanted: None,
        }
    }

    /// Lets no single read or write wait longer than `longest_call`.
    #[must_use]
    pub const fn capped(mut self, longest_call: Duration) -> Self {
        self.longest_call = Some(longest_call);
        self
    }

    /// Makes a read wait in slices of at most `slice`. After a slice without data `wanted`
    /// is asked; on `false` the read fails with `ConnectionAborted`.
    #[must_use]
    pub const fn while_wanted(mut self, slice: Duration, wanted: &'a dyn Fn() -> bool) -> Self {
        self.wanted = Some((slice, wanted));
        self
    }

    /// The transport. The limits of the last call stay set on it.
    #[must_use]
    pub fn into_inner(self) -> S {
        self.io
    }

    /// The limit for the next call, or `TimedOut` if the deadline has passed.
    fn time_left(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_sub((self.clock)());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{} took too long", self.what),
            ));
        }
        Ok(self.longest_call.map_or(left, |longest| left.min(longest)))
    }
}

impl<S: TimedIo> Read for DeadlineIo<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let left = self.time_left()?;
            let limit = self.wanted.map_or(left, |(slice, _)| left.min(slice));
            self.io.set_read_limit(limit)?;
            let result = self.io.read(buf);
            match (&result, self.wanted) {
                (Err(error), Some((_, wanted))) if framing::is_read_timeout(error) => {
                    if !wanted() {
                        return Err(io::Error::new(
                            io::ErrorKind::ConnectionAborted,
                            "the connection is no longer wanted",
                        ));
                    }
                }
                _ => return result,
            }
        }
    }
}

impl<S: TimedIo> Write for DeadlineIo<'_, S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let limit = self.time_left()?;
        self.io.set_write_limit(limit)?;
        self.io.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.io.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        sync::{Mutex, PoisonError},
    };

    const SECOND: Duration = Duration::from_secs(1);
    const SLICE: Duration = Duration::from_millis(100);
    const WHAT: &str = "the enrollment exchange";

    /// A transport whose read notes its limit, moves the clock by `step` and gives one
    /// byte, or fails with `answer`.
    struct Trickle {
        clock: Arc<Mutex<Duration>>,
        step: Duration,
        limits: Vec<Duration>,
        writes: usize,
        answer: Option<io::ErrorKind>,
    }

    impl Read for Trickle {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            *self.clock.lock().unwrap_or_else(PoisonError::into_inner) += self.step;
            if let Some(kind) = self.answer {
                return Err(kind.into());
            }
            buf[0] = 1;
            Ok(1)
        }
    }

    impl Write for Trickle {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl TimedIo for Trickle {
        fn set_read_limit(&mut self, limit: Duration) -> io::Result<()> {
            self.limits.push(limit);
            Ok(())
        }

        fn set_write_limit(&mut self, _limit: Duration) -> io::Result<()> {
            Ok(())
        }
    }

    /// A trickle and its clock, with a deadline of ten seconds.
    fn deadline_io<'a>(step: Duration, answer: Option<io::ErrorKind>) -> DeadlineIo<'a, Trickle> {
        let time = Arc::new(Mutex::new(Duration::ZERO));
        let shared = Arc::clone(&time);
        let clock: Clock =
            Arc::new(move || *shared.lock().unwrap_or_else(PoisonError::into_inner));
        let trickle = Trickle {
            clock: time,
            step,
            limits: Vec::new(),
            writes: 0,
            answer,
        };
        DeadlineIo::new(trickle, clock, 10 * SECOND, WHAT)
    }

    fn read_until_it_fails(io: &mut DeadlineIo<'_, Trickle>) -> io::Error {
        let mut byte = [0_u8; 1];
        loop {
            match io.read(&mut byte) {
                Ok(read) => assert_eq!(read, 1),
                Err(error) => return error,
            }
        }
    }

    #[test]
    fn a_peer_that_trickles_bytes_is_cut_off_at_the_one_deadline() {
        let mut io = deadline_io(4 * SECOND, None);
        let error = read_until_it_fails(&mut io);
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(error.to_string(), "the enrollment exchange took too long");
        let write = io.write(&[1]).expect_err("the deadline has passed");
        assert_eq!(write.kind(), io::ErrorKind::TimedOut);
        let trickle = io.into_inner();
        assert_eq!(trickle.limits, [10 * SECOND, 6 * SECOND, 2 * SECOND]);
        assert_eq!(trickle.writes, 0);

        let mut capped = deadline_io(4 * SECOND, None).capped(5 * SECOND);
        assert_eq!(
            read_until_it_fails(&mut capped).kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(
            capped.into_inner().limits,
            [5 * SECOND, 5 * SECOND, 2 * SECOND]
        );
    }

    #[test]
    fn an_unwanted_dial_ends_at_the_next_slice() {
        let asked = Cell::new(0_u32);
        let twice = || {
            asked.set(asked.get() + 1);
            asked.get() <= 2
        };
        let mut io = deadline_io(Duration::ZERO, Some(io::ErrorKind::WouldBlock))
            .while_wanted(SLICE, &twice);
        let error = read_until_it_fails(&mut io);
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
        assert_eq!(io.into_inner().limits, [SLICE; 3]);

        let always = || true;
        let mut io = deadline_io(4 * SECOND, Some(io::ErrorKind::WouldBlock))
            .while_wanted(SLICE, &always);
        assert_eq!(read_until_it_fails(&mut io).kind(), io::ErrorKind::TimedOut);
        assert_eq!(io.into_inner().limits.len(), 3);

        let asked = Cell::new(0_u32);
        let never = || {
            asked.set(asked.get() + 1);
            false
        };
        let mut io = deadline_io(Duration::ZERO, None).while_wanted(SLICE, &never);
        let mut byte = [0_u8; 1];
        assert_eq!(io.read(&mut byte).expect("the byte"), 1);
        assert_eq!(asked.get(), 0);

        let mut io = deadline_io(Duration::ZERO, Some(io::ErrorKind::ConnectionReset))
            .while_wanted(SLICE, &never);
        assert_eq!(
            read_until_it_fails(&mut io).kind(),
            io::ErrorKind::ConnectionReset
        );
    }
}
