//! The total time one poll of a viewer for a `CANCEL` may take.
//!
//! The coordinator polls its viewer between reads of a joined worker. A poll that returns
//! `Pending` takes at most one short read timeout, but a viewer that starts a control frame and
//! then sends it a byte at a time keeps `poll_for_cancel` inside its per-read remainder timeouts
//! for as long as it likes, and the worker's heartbeats wait unread meanwhile. [`Budgeted`] gives
//! the whole poll one deadline: past it a read fails with `TimedOut`, which the poll reports as an
//! error and the relay treats as a viewer that is gone.

use crate::stream_emit::TimeoutRead;
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

/// How long one poll of the viewer for a `CANCEL` may take in all, however slowly it sends.
pub(super) const VIEWER_POLL_BUDGET: Duration = Duration::from_secs(5);

/// A stream whose reads share one total deadline: past it a read fails with `TimedOut`, and a
/// read timeout asked for is cut to what is left.
pub(super) struct Budgeted<'a, S> {
    inner: &'a mut S,
    deadline: Instant,
    now: fn() -> Instant,
}

/// `stream` under one poll's budget ([`VIEWER_POLL_BUDGET`] from now).
pub(super) fn budgeted<S>(stream: &mut S) -> Budgeted<'_, S> {
    Budgeted::new(stream, Instant::now() + VIEWER_POLL_BUDGET, Instant::now)
}

impl<'a, S> Budgeted<'a, S> {
    pub(super) fn new(inner: &'a mut S, deadline: Instant, now: fn() -> Instant) -> Self {
        Self {
            inner,
            deadline,
            now,
        }
    }

    fn left(&self) -> Duration {
        self.deadline.saturating_duration_since((self.now)())
    }
}

impl<S: Read> Read for Budgeted<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left().is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the viewer took longer than its poll budget to send a message",
            ));
        }
        self.inner.read(buf)
    }
}

impl<S: Write> Write for Budgeted<'_, S> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<S: crate::stream_emit::TimeoutWrite> crate::stream_emit::TimeoutWrite for Budgeted<'_, S> {
    fn set_write_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.inner.set_write_timeout(duration)
    }

    fn set_reply_timeout(
        &mut self,
        deadline: Instant,
        remaining: Option<Duration>,
    ) -> std::io::Result<()> {
        self.inner.set_reply_timeout(deadline, remaining)
    }
}

impl<S: TimeoutRead> TimeoutRead for Budgeted<'_, S> {
    fn set_payload_deadline(&mut self, deadline: Option<Instant>) {
        self.inner
            .set_payload_deadline(deadline.map(|end| end.min(self.deadline)));
    }

    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        // A socket refuses a zero timeout: the least it takes is 1 ms (the next read fails the
        // budget check anyway).
        let left = self.left().max(Duration::from_millis(1));
        self.inner
            .set_read_timeout(Some(duration.map_or(left, |wanted| wanted.min(left))))
    }

    fn readiness_socket(&self) -> Option<std::net::TcpStream> {
        self.inner.readiness_socket()
    }

    fn has_buffered_input(&mut self) -> bool {
        self.inner.has_buffered_input()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, sync::OnceLock};

    thread_local! {
        static TICKS: Cell<u32> = const { Cell::new(0) };
    }

    /// The fake clock of these tests: an origin moved on by whole seconds.
    fn fake_now() -> Instant {
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        *ORIGIN.get_or_init(Instant::now) + Duration::from_secs(u64::from(TICKS.get()))
    }

    /// A viewer that sends one byte per read and takes 4 s of the fake clock to do it.
    struct Trickle {
        asked: Vec<Option<Duration>>,
    }

    impl Read for Trickle {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            TICKS.set(TICKS.get() + 4);
            buf[0] = 0;
            Ok(1)
        }
    }

    impl Write for Trickle {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutRead for Trickle {
        fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
            self.asked.push(duration);
            Ok(())
        }
    }

    /// One poll of the viewer has a total budget, however slowly the viewer sends.
    #[test]
    fn a_viewer_that_trickles_a_message_runs_out_of_the_poll_budget() {
        TICKS.set(0);
        let mut trickle = Trickle { asked: Vec::new() };
        let mut budgeted = Budgeted::new(&mut trickle, fake_now() + VIEWER_POLL_BUDGET, fake_now);
        let mut byte = [0_u8; 1];
        assert!(budgeted.read(&mut byte).is_ok(), "0 s into the budget");
        assert!(budgeted.read(&mut byte).is_ok(), "4 s into the budget");
        let error = budgeted.read(&mut byte).expect_err("8 s is past 5 s");
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }

    /// A read timeout asked for is cut to what is left of the budget.
    #[test]
    fn a_read_timeout_is_cut_to_what_is_left_of_the_budget() {
        TICKS.set(0);
        let mut trickle = Trickle { asked: Vec::new() };
        let short = Duration::from_millis(50);
        let mut budgeted = Budgeted::new(&mut trickle, fake_now() + VIEWER_POLL_BUDGET, fake_now);
        budgeted.set_read_timeout(Some(short)).expect("armed");
        budgeted
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("armed");
        budgeted.set_read_timeout(None).expect("armed");
        assert_eq!(
            trickle.asked,
            vec![
                Some(short),
                Some(VIEWER_POLL_BUDGET),
                Some(VIEWER_POLL_BUDGET)
            ]
        );
    }
}
