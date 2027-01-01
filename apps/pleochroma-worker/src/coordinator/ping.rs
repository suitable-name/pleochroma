//! One `PING`/`PONG` exchange with a joined worker under one absolute deadline.
//!
//! The registry's liveness thread (idle connections) and a lane's heartbeat (a connection held
//! between chunks) both ping a worker and wait for the matching `PONG`. Both go through
//! [`ping`], so both have the same three bounds:
//!
//! - the deadline is absolute: [`Bounded`] re-arms the socket's timeouts to the time left before
//!   every read and write, so a worker that sends something every few seconds, or one byte of a
//!   frame at a time, cannot stretch the exchange past it;
//! - every event is read as a control message (at most `MAX_CONTROL_FRAME_LEN`), and one that
//!   announces a payload frame is refused: an idle worker has no business sending one, and the
//!   payload would otherwise be buffered outside every memory budget;
//! - anything else an idle worker sends is logged and skipped until the `PONG` with this nonce.

use super::registry::WorkerConn;
use pleochroma_net::{
    framing::is_read_timeout,
    messages::{ClientMessage, StreamEvent, read_control_message, write_message},
};
use std::{
    io::{self, Read, Write},
    time::{Duration, Instant},
};

/// A worker connection whose every call ends at one absolute deadline.
struct Bounded<'a> {
    conn: &'a mut dyn WorkerConn,
    deadline: Instant,
    /// The clock the deadline is read against; [`Instant::now`] except in a test.
    now: fn() -> Instant,
}

impl Bounded<'_> {
    /// The time left, or `TimedOut` when none is.
    fn left(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_duration_since((self.now)());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the ping deadline passed",
            ));
        }
        Ok(left)
    }

    /// A timeout of the socket is the deadline armed on it: one error kind on every platform.
    fn normalize<T>(result: io::Result<T>) -> io::Result<T> {
        result.map_err(|e| {
            if is_read_timeout(&e) {
                io::Error::new(io::ErrorKind::TimedOut, "the ping deadline passed")
            } else {
                e
            }
        })
    }
}

impl Read for Bounded<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.left()?;
        self.conn.arm_until(self.deadline, left)?;
        Self::normalize(self.conn.read(buf))
    }
}

impl Write for Bounded<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let left = self.left()?;
        self.conn.arm_until(self.deadline, left)?;
        Self::normalize(self.conn.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        let left = self.left()?;
        self.conn.arm_until(self.deadline, left)?;
        Self::normalize(self.conn.flush())
    }
}

/// Sends `PING { nonce }` on `conn` and reads until the matching `PONG`, all before `deadline`.
/// On success the connection's timeouts are cleared again.
///
/// # Errors
///
/// Why the worker counts as dead: a write or read failure, EOF, a payload frame, or no `PONG`
/// before the deadline.
pub(super) fn ping(conn: &mut dyn WorkerConn, nonce: u64, deadline: Instant) -> Result<(), String> {
    ping_on(conn, nonce, deadline, Instant::now)
}

/// [`ping`] on the clock `now`.
fn ping_on(
    conn: &mut dyn WorkerConn,
    nonce: u64,
    deadline: Instant,
    now: fn() -> Instant,
) -> Result<(), String> {
    let mut link = Bounded {
        conn,
        deadline,
        now,
    };
    write_message(&mut link, &ClientMessage::Ping { nonce })
        .map_err(|e| format!("PING failed: {e}"))?;
    loop {
        let event: StreamEvent =
            read_control_message(&mut link).map_err(|e| format!("no PONG ({e})"))?;
        if event.payload_len().is_some() {
            return Err("sent a payload frame in answer to a PING".to_string());
        }
        match event {
            StreamEvent::Pong { nonce: answered } if answered == nonce => {
                let _ = link.conn.set_timeouts(None, None);
                return Ok(());
            }
            other => tracing::debug!("coordinator: ignoring {other:?} from an idle worker"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::messages::{FrameHeader, Progress, write_stream_event};
    use std::cell::Cell;

    thread_local! {
        static T0: Instant = Instant::now();
        static OFFSET: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    }

    fn fake_now() -> Instant {
        T0.with(|t0| *t0 + OFFSET.get())
    }

    /// A worker that plays its bytes over and over, each read taking `per_read` of made-up time,
    /// and writes the nothing it is sent into the void.
    struct Chatty {
        bytes: Vec<u8>,
        at: usize,
        per_read: Duration,
        armed: Vec<Option<Duration>>,
    }

    impl Chatty {
        fn new(bytes: Vec<u8>, per_read: Duration) -> Self {
            OFFSET.set(Duration::ZERO);
            Self {
                bytes,
                at: 0,
                per_read,
                armed: Vec::new(),
            }
        }
    }

    impl Read for Chatty {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            OFFSET.set(OFFSET.get() + self.per_read);
            let n = buf.len().min(self.bytes.len() - self.at).min(16);
            buf[..n].copy_from_slice(&self.bytes[self.at..self.at + n]);
            self.at = (self.at + n) % self.bytes.len();
            Ok(n)
        }
    }

    impl Write for Chatty {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl WorkerConn for Chatty {
        fn set_timeouts(&mut self, read: Option<Duration>, _: Option<Duration>) -> io::Result<()> {
            self.armed.push(read);
            Ok(())
        }
    }

    fn event_bytes(event: &StreamEvent, payload: Option<&[u8]>) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_stream_event(&mut bytes, event, payload).expect("the event encodes");
        bytes
    }

    fn heartbeat() -> StreamEvent {
        StreamEvent::Progress(Progress {
            request_id: 1,
            samples_done: 0,
            rows_done: 0,
        })
    }

    /// A worker that keeps sending events other than the `PONG`, a few bytes every 2 s,
    /// is cut off at the absolute deadline: the exchange ends however much it sends.
    #[test]
    fn a_worker_that_never_answers_is_cut_off_at_the_absolute_deadline() {
        let mut conn = Chatty::new(event_bytes(&heartbeat(), None), Duration::from_secs(2));
        let deadline = fake_now() + Duration::from_secs(5);
        let why = ping_on(&mut conn, 7, deadline, fake_now).expect_err("no PONG ever comes");
        assert!(why.contains("no PONG"), "{why}");
        assert!(
            fake_now() <= deadline + Duration::from_secs(2),
            "{:?}",
            OFFSET.get()
        );
        assert!(
            conn.armed
                .iter()
                .flatten()
                .all(|left| *left <= Duration::from_secs(5)),
            "every read was armed with the time left: {:?}",
            conn.armed
        );
    }

    /// The matching `PONG` ends the exchange at once and clears the timeouts.
    #[test]
    fn the_matching_pong_ends_the_exchange_and_clears_the_timeouts() {
        let mut bytes = event_bytes(&heartbeat(), None);
        bytes.extend(event_bytes(&StreamEvent::Pong { nonce: 3 }, None));
        bytes.extend(event_bytes(&StreamEvent::Pong { nonce: 7 }, None));
        let mut conn = Chatty::new(bytes, Duration::from_millis(1));
        let deadline = fake_now() + Duration::from_secs(5);
        assert_eq!(ping_on(&mut conn, 7, deadline, fake_now), Ok(()));
        assert_eq!(conn.armed.last(), Some(&None));
    }

    /// An idle worker that answers with an event that carries a payload frame is
    /// refused, and the payload is never read.
    #[test]
    fn a_payload_frame_in_answer_to_a_ping_is_refused() {
        let payload = [0_u8; 64];
        let header = FrameHeader::for_payload_sized(1, 0, 4, (2, 2), &payload);
        let bytes = event_bytes(&StreamEvent::Frame(header), Some(&payload));
        let mut conn = Chatty::new(bytes, Duration::from_millis(1));
        let deadline = fake_now() + Duration::from_secs(5);
        let why = ping_on(&mut conn, 7, deadline, fake_now).expect_err("a payload is refused");
        assert!(why.contains("payload frame"), "{why}");
    }

    /// Both deadlines of a registry ping. The ping is due an interval after the
    /// connection's last byte and carries the time `dead_after` past that byte; the exchange
    /// that waits for the `PONG` ends at its deadline. Fails when the drop deadline is counted
    /// from the time the ping is taken or the wait ignores its deadline.
    #[test]
    fn a_due_ping_and_its_pong_wait_both_end_at_their_deadlines() {
        use crate::coordinator::{LivenessConfig, Registry, lanes::fixtures::insert_worker};

        let config = LivenessConfig::default();
        let registry = Registry::new(config);
        let (_, _far) = insert_worker(&registry, None);
        let mut handle = Registry::checkout(&registry, |_| true).expect("the worker is idle");
        let stamp = Instant::now() + Duration::from_secs(30);
        handle.track_traffic();
        handle.set_last_traffic(stamp);
        drop(handle);
        let due = registry.take_due_pings(stamp + config.ping_interval);
        let deadlines: Vec<Instant> = due.iter().map(|(_, _, deadline)| *deadline).collect();
        assert_eq!(deadlines, [stamp + config.dead_after]);

        let mut conn = Chatty::new(event_bytes(&heartbeat(), None), Duration::from_secs(2));
        let deadline = fake_now() + Duration::from_secs(5);
        let why = ping_on(&mut conn, 7, deadline, fake_now).expect_err("no PONG ever comes");
        assert!(why.contains("no PONG"), "{why}");
    }
}
