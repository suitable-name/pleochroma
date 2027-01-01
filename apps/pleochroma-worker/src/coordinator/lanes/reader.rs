//! How a coordinator reads one request's reply from a joined worker.
//!
//! # Reading with deadlines and cancellation on one socket
//!
//! [`PatientReader`] wraps the connection for the framing layer: the socket gets a short
//! read timeout ([`POLL`]) and every timeout is retried inside `read` -- a timed-out read
//! consumes nothing on a raw socket or a rustls stream, so the framing layer never sees
//! a torn frame. Between retries it writes the `CANCEL` once the job's cancel token is
//! raised, and it gives up with a `TimedOut` error once the applicable deadline has
//! passed with no byte received: [`LaneTimeouts::first_event`] before the first byte,
//! [`LaneTimeouts::liveness`] after it (a worker heartbeats at least every 2 s),
//! [`LaneTimeouts::cancel_wait`] once `CANCEL` went out. Any received byte counts as
//! traffic, so a large `FRAME` crossing a slow link never trips the liveness deadline
//! mid-transfer, and its payload bytes count as progress too (see below); a frame that
//! declares more than the request can produce is refused before its payload is read.
//!
//! # A request that heartbeats but never gets anywhere
//!
//! Traffic is not progress: a wedged tracer that keeps emitting `PROGRESS`, a shader warm-up
//! that keeps emitting `PREPARING` with the same count, or a worker that sends nothing but
//! events of another request would satisfy the liveness deadline for ever, since any received
//! byte resets it. The reader therefore keeps one [`StallClock`] per request, armed by the
//! first byte of the reply, and fails the request once it has sat still for
//! [`PROGRESS_STALL`], independent of the ordinary liveness deadline. What moves the clock:
//! a larger `samples_done`, a larger `rows_done` (the rows the worker's CPU tracer finished
//! inside a sub-batch that is still running), a larger `done` of `PREPARING` (the worker's
//! shader cache is really being built), and the payload bytes of a `FRAME` arriving. Nothing
//! else does: events the reader skips, a repeated heartbeat or a repeated `PREPARING` count
//! all run the clock down.
//!
//! # Forwarding an HDR map
//!
//! A worker that lacks the job's map answers the request with `NEED_ASSET { hash }`. If
//! `hash` is the job's map the coordinator writes `ASSET` from its held copy
//! ([`PatientReader::send_asset`]); any other hash (or a request whose scene names no
//! map) is a protocol violation and the connection is discarded. The payload goes out
//! in pieces of at most [`ASSET_WRITE_PIECE`] bytes: every piece written counts as
//! traffic (so the liveness deadline starts afresh once the transfer ends, however long
//! a 256 MiB map takes over a slow link), each socket write is still bounded by
//! [`WRITE_TIMEOUT`] (a link that stops moving fails), and the job's cancel flag is
//! checked between pieces (a cancel mid-transfer abandons the connection, which cannot
//! be resynchronised inside a frame).

use super::stall::StallClock;
use crate::coordinator::WorkerConn;
use pleochroma_net::{
    framing::{FramingError, MAX_FRAME_LEN, is_read_timeout},
    messages::{
        Cancel, ClientMessage, ContentHash, NetError, StreamEvent, read_stream_event_within,
        write_asset_message_with_hash,
    },
};
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

/// The socket read timeout while a request is in flight: how often the reader re-checks
/// cancellation and its deadline.
pub(in crate::coordinator) const POLL: Duration = Duration::from_millis(50);

/// How long one `write()` to a worker may block.
pub(in crate::coordinator) const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a request may sit still, while the connection stays alive with heartbeats, before
/// it is failed as stalled (see the module doc comment).
///
/// It outlasts the worker's own stall timeout (`stream_emit::PRODUCER_STALL_TIMEOUT`, which a
/// direct request is held to, "generous on purpose" for the calibration probe and a cold
/// pipeline compile) by a minute: a worker that is slow but sound is failed by itself, with
/// its own error, long before the coordinator gives up on it.
pub(in crate::coordinator) const PROGRESS_STALL: Duration =
    crate::stream_emit::PRODUCER_STALL_TIMEOUT.saturating_add(Duration::from_secs(60));

/// The largest piece of an `ASSET` payload handed to the connection in one `write`
/// (see the module doc comment).
const ASSET_WRITE_PIECE: usize = 1024 * 1024;

/// A joined lane's deadlines, mirroring the GUI export's remote lane
/// (`LIVENESS_TIMEOUT` 8 s, `FIRST_EVENT_TIMEOUT` 30 s, `CANCEL_WAIT_TIMEOUT` 10 s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneTimeouts {
    /// Longest wait for the first byte of the reply (scene upload, calibration).
    pub first_event: Duration,
    /// Longest silence once the reply has started.
    pub liveness: Duration,
    /// Longest wait for `DONE { cancelled: true }` after `CANCEL`.
    pub cancel_wait: Duration,
}

impl Default for LaneTimeouts {
    fn default() -> Self {
        Self {
            first_event: Duration::from_secs(30),
            liveness: Duration::from_secs(8),
            cancel_wait: Duration::from_secs(10),
        }
    }
}

/// The most one `FRAME` payload of a `width x height` chunk can carry: the raw radiance
/// (`width * height * 12` bytes) plus room for the framing of a compressed payload that
/// does not shrink. A header that declares more is refused before its payload is read.
pub(in crate::coordinator) fn frame_payload_bound(width: u32, height: u32) -> u32 {
    // Saturating: a declared `u32::MAX` square overflows even `u64` and must land on the cap.
    let raw = (u64::from(width) * u64::from(height)).saturating_mul(12);
    let bound = raw.saturating_add(raw / 64 + 4096);
    u32::try_from(bound.min(u64::from(MAX_FRAME_LEN))).unwrap_or(MAX_FRAME_LEN)
}

/// Wraps a worker connection for the framing layer: see the module doc comment.
pub(in crate::coordinator) struct PatientReader<'a, F: FnMut() -> bool> {
    pub(super) conn: &'a mut dyn WorkerConn,
    pub(super) request_id: u32,
    pub(super) timeouts: LaneTimeouts,
    /// Returns `true` once the request should be cancelled.
    pub(super) should_cancel: F,
    pub(super) last_traffic: Instant,
    pub(super) seen_traffic: bool,
    pub(super) cancel_sent_at: Option<Instant>,
    /// When the request last made progress -- distinct from `last_traffic`, which any byte
    /// bumps. See [`StallClock`] and [`PROGRESS_STALL`].
    pub(super) stall: StallClock,
    /// The highest `PREPARING` count seen: only a larger one is progress.
    pub(super) preparing_done: u32,
    /// The clock every deadline reads; [`Instant::now`] except in a test.
    pub(super) now: fn() -> Instant,
    /// Set while the payload of an event is being read: its bytes count as progress.
    pub(super) in_payload: bool,
    /// The most one payload frame of this exchange may carry.
    pub(super) max_payload: u32,
}

impl<'a, F: FnMut() -> bool> PatientReader<'a, F> {
    /// Reads `conn` for request `request_id` under `timeouts`; `should_cancel` is polled
    /// on every idle tick until it first returns `true`, which sends `CANCEL`.
    pub(in crate::coordinator) fn new(
        conn: &'a mut dyn WorkerConn,
        request_id: u32,
        timeouts: LaneTimeouts,
        should_cancel: F,
    ) -> Self {
        let now = Instant::now;
        Self {
            conn,
            request_id,
            timeouts,
            should_cancel,
            last_traffic: now(),
            seen_traffic: false,
            cancel_sent_at: None,
            stall: StallClock::new(PROGRESS_STALL, now()),
            preparing_done: 0,
            now,
            in_payload: false,
            max_payload: u32::MAX,
        }
    }

    /// Refuses any payload frame over `max` bytes (see [`frame_payload_bound`]).
    #[must_use]
    pub(in crate::coordinator) const fn with_payload_bound(mut self, max: u32) -> Self {
        self.max_payload = max;
        self
    }

    /// Records a `Progress` reading: bumps [`PROGRESS_STALL`]'s clock only when the samples
    /// or the rows grew, so a worker that keeps heartbeating the same counts (a wedged
    /// tracer) does not look alive by this measure even though [`Self::last_traffic`] keeps
    /// moving, while a long sub-batch whose rows grow does.
    pub(super) fn note_progress(&mut self, samples_done: u32, rows_done: u64) {
        let now = (self.now)();
        self.stall.note_progress(now, samples_done, rows_done);
    }

    /// Records a `PREPARING` reading: only a larger `done` is progress. A worker that repeats
    /// its count (a driver that hangs inside the shader build) runs the stall clock down.
    pub(super) fn note_preparing(&mut self, done: u32) {
        if done > self.preparing_done {
            self.preparing_done = done;
            let now = (self.now)();
            self.stall.note_activity(now);
        }
    }

    /// Reads the next event with its payload, if it has one: the payload's bytes count as
    /// progress while they arrive (a large `FRAME` over a slow link is not a stall), and a
    /// header that declares a payload over [`Self::max_payload`] is refused unread.
    pub(in crate::coordinator) fn read_event(
        &mut self,
    ) -> Result<(StreamEvent, Option<Vec<u8>>), NetError> {
        if let Some(stalled) = self.stall_error((self.now)()) {
            return Err(NetError::Framing(FramingError::Io(stalled)));
        }
        let max = self.max_payload;
        let result = read_stream_event_within(self, max, |reader, _| {
            reader.in_payload = true;
            let now = (reader.now)();
            reader.stall.note_activity(now);
        });
        self.in_payload = false;
        result
    }

    /// One idle tick: send `CANCEL` if due, then fail once a deadline has passed --
    /// [`PROGRESS_STALL`] first (a stalled chunk is failed regardless of how recently a
    /// heartbeat arrived), then the ordinary cancel/liveness/first-reply deadlines.
    ///
    /// Every deadline is judged at the instant the tick began: `should_cancel` may take a
    /// while (it polls the viewer's socket), and the worker's heartbeats that arrived meanwhile
    /// wait unread in the socket, so the time it took is not the worker's silence.
    ///
    /// `CANCEL` goes out *before* the stall check runs, on the same tick that
    /// `should_cancel` first answers `true` -- otherwise a chunk that stalled and was
    /// then cancelled would fail on `PROGRESS_STALL` before `cancel_sent_at` was ever
    /// set, instead of deferring to [`LaneTimeouts::cancel_wait`] as intended.
    fn on_idle(&mut self) -> std::io::Result<()> {
        let now = (self.now)();
        if self.cancel_sent_at.is_none() && (self.should_cancel)() {
            self.send_cancel(now)?;
        }
        if let Some(stalled) = self.stall_error(now) {
            return Err(stalled);
        }
        let (since, limit, what): (Instant, Duration, &str) = match self.cancel_sent_at {
            Some(sent) => (sent, self.timeouts.cancel_wait, "no DONE after CANCEL"),
            None if self.seen_traffic => {
                (self.last_traffic, self.timeouts.liveness, "worker silent")
            }
            None => (self.last_traffic, self.timeouts.first_event, "no reply"),
        };
        let silent_for: Duration = now.saturating_duration_since(since);
        if silent_for > limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("{what} for {limit:?}"),
            ));
        }
        Ok(())
    }

    /// The stall failure if the request has sat still for [`PROGRESS_STALL`] at `now` and no
    /// `CANCEL` is out (a cancelled request is bounded by [`LaneTimeouts::cancel_wait`]).
    ///
    /// Judged on every idle tick and before every event is read, so a worker that keeps the
    /// socket busy with events that move nothing never gets a chunk with no end.
    fn stall_error(&self, now: Instant) -> Option<std::io::Error> {
        if self.cancel_sent_at.is_some() || !self.stall.is_stalled(now) {
            return None;
        }
        Some(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!(
                "worker reported no progress for {:?} (heartbeats or other events only, no \
                 advance)",
                self.stall.window()
            ),
        ))
    }

    /// Writes `CANCEL` and starts the cancel deadline at `now`.
    fn send_cancel(&mut self, now: Instant) -> std::io::Result<()> {
        let cancel = ClientMessage::Cancel(Cancel {
            request_id: self.request_id,
        });
        pleochroma_net::messages::write_message(&mut self.conn, &cancel)
            .map_err(|e| std::io::Error::other(format!("CANCEL failed: {e}")))?;
        self.cancel_sent_at = Some(now);
        Ok(())
    }

    /// Writes `bytes` to the connection as one `ASSET` message named by `hash` (the
    /// content hash of `bytes`, already known to the caller, so they are not hashed again)
    /// -- see the module doc comment's "Forwarding an HDR map" for the pacing, deadlines
    /// and cancellation.
    ///
    /// # Errors
    ///
    /// The write failure (including a cancel mid-transfer); the connection is then out
    /// of sync and must be discarded.
    pub(in crate::coordinator) fn send_asset(
        &mut self,
        bytes: &[u8],
        hash: &ContentHash,
    ) -> std::io::Result<()> {
        let mut paced = PacedWriter { reader: self };
        write_asset_message_with_hash(&mut paced, bytes, hash)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        paced.flush()?;
        self.last_traffic = (self.now)();
        Ok(())
    }
}

/// The connection's write side during [`PatientReader::send_asset`]: pieces of at most
/// [`ASSET_WRITE_PIECE`], each counted as traffic, the cancel flag checked before each.
struct PacedWriter<'r, 'a, F: FnMut() -> bool> {
    reader: &'r mut PatientReader<'a, F>,
}

impl<F: FnMut() -> bool> Write for PacedWriter<'_, '_, F> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if (self.reader.should_cancel)() {
            return Err(std::io::Error::other(
                "the job was cancelled while forwarding its HDR map",
            ));
        }
        let piece = &buf[..buf.len().min(ASSET_WRITE_PIECE)];
        let written = self.reader.conn.write(piece)?;
        self.reader.last_traffic = (self.reader.now)();
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.reader.conn.flush()
    }
}

impl<F: FnMut() -> bool> Read for PatientReader<'_, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            match self.conn.read(buf) {
                Ok(n) => {
                    if n > 0 {
                        let now = (self.now)();
                        self.last_traffic = now;
                        self.seen_traffic = true;
                        self.stall.arm(now);
                        if self.in_payload {
                            self.stall.note_activity(now);
                        }
                    }
                    return Ok(n);
                }
                Err(e) if is_read_timeout(&e) => self.on_idle()?,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream_emit::PRODUCER_STALL_TIMEOUT;

    /// The coordinator's stall window is longer than the worker's own, so a worker
    /// that is slow to its first sample (a calibration probe, a cold pipeline compile) is
    /// failed by itself with its own error and never by the coordinator first.
    #[test]
    fn the_coordinators_stall_window_outlasts_the_workers_own() {
        assert!(
            PROGRESS_STALL > PRODUCER_STALL_TIMEOUT,
            "{PROGRESS_STALL:?} against {PRODUCER_STALL_TIMEOUT:?}"
        );
    }

    /// A chunk's `FRAME` payload is bounded by what the chunk can produce, not by the
    /// 512 MiB cap of the framing layer; a 4K chunk's bound still holds its raw radiance.
    #[test]
    fn a_frame_payload_is_bounded_by_the_chunks_picture() {
        let small = frame_payload_bound(16, 16);
        assert!(small >= 16 * 16 * 12, "{small}");
        assert!(small < 64 * 1024, "a 16x16 chunk never needs {small} bytes");
        let uhd = frame_payload_bound(3840, 2160);
        assert!(uhd >= 3840 * 2160 * 12, "{uhd}");
        assert!(uhd <= MAX_FRAME_LEN);
        assert_eq!(frame_payload_bound(u32::MAX, u32::MAX), MAX_FRAME_LEN);
    }
}
