//! A total time budget for reading one event from a worker.
//!
//! The socket's read timeout bounds one read, not one event: a worker that delivers a large
//! event one byte at a time, each byte inside the timeout, would keep the lane thread inside the
//! read for as long as it likes, and the lane's commands, deadlines and shutdown would wait.
//! [`read_within_budget`] gives the whole event (header and payload frame) one budget: `budget`
//! plus the time a link of [`FLOOR_BYTES_PER_SEC`] needs for the bytes read so far. A link
//! slower than the floor is cut off; a fast one never notices.

use pleochroma_net::messages::{StreamEvent, read_stream_event};
use std::{
    io::{self, Cursor, Read},
    time::{Duration, Instant},
};

/// The slowest link, in bytes per second, whose events are still read in full.
pub(super) const FLOOR_BYTES_PER_SEC: u64 = 64 * 1024;

/// A reader that fails with `TimedOut` once more time passed since `started` than the budget
/// allows for the bytes read so far.
struct EventBound<R, N> {
    inner: R,
    started: Instant,
    budget: Duration,
    bytes: u64,
    now: N,
    /// Set when the budget ran out: the elapsed time and the bytes read by then.
    expired: Option<(Duration, u64)>,
}

/// Why [`read_within_budget`] failed.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum BudgetError {
    /// The event was not complete within its budget.
    OutOfTime {
        /// Time since the first byte.
        elapsed: Duration,
        /// Bytes read by then.
        bytes: u64,
    },
    /// The bytes were not a whole, valid event (or the socket failed).
    Unreadable(String),
}

impl std::fmt::Display for BudgetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OutOfTime { elapsed, bytes } => write!(
                f,
                "the worker's event was not complete within its budget ({elapsed:?}, {bytes} bytes)"
            ),
            Self::Unreadable(why) => write!(f, "the worker sent an unreadable event: {why}"),
        }
    }
}

impl<R: Read, N: FnMut() -> Instant> EventBound<R, N> {
    fn new(inner: R, budget: Duration, mut now: N) -> Self {
        let started = now();
        Self {
            inner,
            started,
            budget,
            bytes: 0,
            now,
            expired: None,
        }
    }

    /// The time the event may have taken after `self.bytes` bytes.
    const fn allowed(&self) -> Duration {
        let transfer_ms = self.bytes.saturating_mul(1000) / FLOOR_BYTES_PER_SEC;
        self.budget
            .saturating_add(Duration::from_millis(transfer_ms))
    }
}

impl<R: Read, N: FnMut() -> Instant> Read for EventBound<R, N> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let elapsed = (self.now)().saturating_duration_since(self.started);
        if elapsed > self.allowed() {
            self.expired = Some((elapsed, self.bytes));
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "the event was not complete after {elapsed:?} ({} bytes)",
                    self.bytes
                ),
            ));
        }
        let read = self.inner.read(buf)?;
        self.bytes = self
            .bytes
            .saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        Ok(read)
    }
}

/// Reads the rest of the event whose first byte `first` arrived, and its payload frame, from
/// `rest` within the budget described in the module docs. `now` is the clock.
///
/// # Errors
///
/// The reason (for the lane's `Lost`) when the bytes are not a whole, valid event or the budget
/// ran out.
pub(super) fn read_within_budget<R: Read>(
    first: u8,
    rest: R,
    budget: Duration,
    now: impl FnMut() -> Instant,
) -> Result<(StreamEvent, Option<Vec<u8>>), BudgetError> {
    let mut whole = EventBound::new(Cursor::new([first]).chain(rest), budget, now);
    read_stream_event(&mut whole).map_err(|e| match whole.expired {
        Some((elapsed, bytes)) => BudgetError::OutOfTime { elapsed, bytes },
        None => BudgetError::Unreadable(e.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::messages::{BatchItemDoneHeader, write_stream_event};
    use std::cell::Cell;

    /// A reader that hands out `chunk` bytes per read and moves a fake clock by `step` on each.
    struct Drip<'a> {
        data: Vec<u8>,
        pos: usize,
        chunk: usize,
        step: Duration,
        clock: &'a Cell<Instant>,
    }

    impl Read for Drip<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.chunk.min(buf.len()).min(self.data.len() - self.pos);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            self.clock.set(self.clock.get() + self.step);
            Ok(n)
        }
    }

    /// The bytes of one `BatchItemDone` with a `len` byte picture.
    fn picture_event(len: usize) -> Vec<u8> {
        let header = BatchItemDoneHeader {
            request_id: 1,
            item_id: 0,
            samples_done: 8,
            payload_len: u32::try_from(len).expect("a test picture fits u32"),
            lost: pleochroma_net::messages::LostLight::NONE,
        };
        let mut bytes = Vec::new();
        write_stream_event(
            &mut bytes,
            &StreamEvent::BatchItemDone(header),
            Some(&vec![7_u8; len]),
        )
        .expect("the event encodes");
        bytes
    }

    fn drip_of<'a>(
        event: &[u8],
        chunk: usize,
        step: Duration,
        clock: &'a Cell<Instant>,
    ) -> (u8, Drip<'a>) {
        let data = event[1..].to_vec();
        (
            event[0],
            Drip {
                data,
                pos: 0,
                chunk,
                step,
                clock,
            },
        )
    }

    /// A worker that delivers one byte every few seconds is cut off after the budget,
    /// not after the whole event.
    #[test]
    fn one_event_has_a_total_deadline_however_slowly_it_drips() {
        let clock = Cell::new(Instant::now());
        let event = picture_event(4096);
        let (first, mut drip) = drip_of(&event, 1, Duration::from_secs(3), &clock);
        let budget = Duration::from_secs(8);
        let result = read_within_budget(first, &mut drip, budget, || clock.get());
        let why = result.expect_err("a dripping event runs out of its budget");
        assert!(
            matches!(why, BudgetError::OutOfTime { bytes, .. } if bytes <= 4),
            "not cut off by the budget: {why:?}"
        );
        assert!(drip.pos <= 4, "read {} bytes before the cut", drip.pos);
    }

    /// A link above the floor delivers a payload far past the base budget.
    #[test]
    fn a_slow_link_above_the_floor_is_not_cut_off() {
        let clock = Cell::new(Instant::now());
        let event = picture_event(200_000);
        // 8192 bytes per 100 ms is 80 KiB/s, above the floor; the whole event takes 2.5 s.
        let (first, mut drip) = drip_of(&event, 8192, Duration::from_millis(100), &clock);
        let budget = Duration::from_secs(1);
        let begin = clock.get();
        let (_, payload) = read_within_budget(first, &mut drip, budget, || clock.get())
            .expect("a link above the floor delivers the event");
        assert_eq!(payload.map(|p| p.len()), Some(200_000));
        assert!(
            clock.get().saturating_duration_since(begin) > budget,
            "the event took longer than the base budget alone"
        );
    }

    /// The same event over a link below the floor is cut off.
    #[test]
    fn a_link_below_the_floor_is_cut_off() {
        let clock = Cell::new(Instant::now());
        let event = picture_event(200_000);
        // 1024 bytes per 100 ms is 10 KiB/s, below the floor.
        let (first, mut drip) = drip_of(&event, 1024, Duration::from_millis(100), &clock);
        let budget = Duration::from_secs(1);
        let result = read_within_budget(first, &mut drip, budget, || clock.get());
        assert!(
            matches!(result, Err(BudgetError::OutOfTime { .. })),
            "10 KiB/s is below the floor: {result:?}"
        );
    }

    /// Bytes that are no event are `Unreadable`, never taken for a budget failure.
    #[test]
    fn a_decoding_error_is_not_a_budget_failure() {
        let clock = Cell::new(Instant::now());
        let mut drip = Drip {
            data: vec![0xff; 64],
            pos: 0,
            chunk: 64,
            step: Duration::ZERO,
            clock: &clock,
        };
        let result = read_within_budget(0xff, &mut drip, Duration::from_secs(8), || clock.get());
        assert!(
            matches!(result, Err(BudgetError::Unreadable(_))),
            "{result:?}"
        );
    }
}
