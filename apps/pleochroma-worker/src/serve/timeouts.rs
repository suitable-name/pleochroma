//! The time bounds of one `serve` connection, as one value.
//!
//! Every bound a viewer connection lives under is a field of [`ConnectionTimeouts`]: the
//! accept loop, the TLS handshake, the `HELLO` gate, the request loop and every request that
//! sets a write bound of its own read it from the connection's context instead of naming a
//! constant. Production runs on [`ConnectionTimeouts::default`]; a test that must watch a
//! real socket time out builds shorter bounds and starts the server with them
//! (`test_support::server::ServerFixture::with_timeouts`).

use crate::blocks::{
    clock::{Clock, SystemClock},
    deadline_stream::{TimeoutWrite, write_within},
};
use std::time::Duration;

/// The slowest rate, in bytes per second, at which a peer may take the payload of a reply: the
/// time of a reply grows by its size over this rate ([`ConnectionTimeouts::reply_budget`]). The
/// same rate bounds an asset payload (`crate::assets::PAYLOAD_MIN_RATE`).
pub const PAYLOAD_MIN_RATE: u64 = 128 * 1024;

/// The budget of the pre-protocol phase of a just-accepted connection: the TLS handshake and
/// the first `HELLO` together (slowloris).
///
/// The module is private and `serve` re-exports this one as `pub(crate)`, so `crate::enroll`'s
/// own listener puts the same bound under its TLS exchange; the item is `pub` only because
/// `clippy::redundant_pub_crate` refuses `pub(crate)` inside a private module. The other three
/// constants are reached through [`ConnectionTimeouts`] (and `STANDING_WRITE_TIMEOUT` is
/// re-exported to tests that compare against it).
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

/// How long one write on an authenticated connection may block.
///
/// Armed once `HELLO` has arrived and put back after every request that sets another bound, so
/// a peer that stops reading (a frozen process, a full receive buffer) ends its connection
/// instead of holding its thread and its `--max-connections` slot for ever. A request that
/// needs a tighter bound sets it and restores this value, never "blocking".
pub const STANDING_WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// The write bound of a request that runs on a helper thread and writes while it watches the
/// socket (a batch, a live pass): a peer that stops reading ends the connection
/// instead of holding the helper's reply for ever.
///
/// Tighter than [`STANDING_WRITE_TIMEOUT`] because the request is live: the viewer waits for it.
pub const REQUEST_WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Caps how long one `write()` in a render request's streaming phase may block.
///
/// Generous relative to the emitter's poll interval and `stream_emit::MIN_CADENCE_FLOOR_MS`,
/// which bound how often the worker checks in. The bound covers a quiet peer with slack for a
/// slow link: a `FRAME` payload is the full scene resolution whatever the cadence, so a healthy
/// connection on a constrained link can take real time to drain one.
pub const STREAM_WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Every time bound of one `serve` connection.
///
/// `Copy`, so a connection's context, its session and the stream emitter each hold their own
/// copy. [`Default`] is the production value of every field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionTimeouts {
    /// The one deadline of the pre-protocol phase: the TLS handshake and the `HELLO` after it
    /// (see [`HANDSHAKE_TIMEOUT`]).
    pub handshake: Duration,
    /// How long an authenticated connection may send nothing between two messages before it is
    /// closed ([`pleochroma_net::framing::IDLE_READ_TIMEOUT`]).
    pub idle_read: Duration,
    /// The write bound between requests (see [`STANDING_WRITE_TIMEOUT`]).
    pub standing_write: Duration,
    /// The write bound of a batch or a live pass while they run (see
    /// [`REQUEST_WRITE_TIMEOUT`]).
    pub request_write: Duration,
    /// The write bound of a render request's streaming phase (see [`STREAM_WRITE_TIMEOUT`]).
    pub stream_write: Duration,
    /// Optional server send buffer for loopback tests that must exhaust both TCP queues.
    #[cfg(test)]
    pub(super) send_buffer_bytes: Option<usize>,
}

impl Default for ConnectionTimeouts {
    fn default() -> Self {
        Self {
            handshake: HANDSHAKE_TIMEOUT,
            idle_read: pleochroma_net::framing::IDLE_READ_TIMEOUT,
            standing_write: STANDING_WRITE_TIMEOUT,
            request_write: REQUEST_WRITE_TIMEOUT,
            stream_write: STREAM_WRITE_TIMEOUT,
            #[cfg(test)]
            send_buffer_bytes: None,
        }
    }
}

impl ConnectionTimeouts {
    /// Every bound of the connection set to `bound`: what a test that watches a real socket
    /// time out starts a server with.
    #[must_use]
    pub const fn all(bound: Duration) -> Self {
        Self {
            handshake: bound,
            idle_read: bound,
            standing_write: bound,
            request_write: bound,
            stream_write: bound,
            #[cfg(test)]
            send_buffer_bytes: None,
        }
    }

    /// These bounds with the pre-protocol deadline `handshake`.
    #[must_use]
    pub const fn with_handshake(self, handshake: Duration) -> Self {
        Self { handshake, ..self }
    }

    /// These bounds with the idle read deadline `idle_read`.
    #[must_use]
    pub const fn with_idle_read(self, idle_read: Duration) -> Self {
        Self { idle_read, ..self }
    }

    /// These bounds with the between-requests write bound `standing_write`.
    #[must_use]
    pub const fn with_standing_write(self, standing_write: Duration) -> Self {
        Self {
            standing_write,
            ..self
        }
    }

    /// These bounds with the write bound `request_write` of a batch or live pass.
    #[must_use]
    pub const fn with_request_write(self, request_write: Duration) -> Self {
        Self {
            request_write,
            ..self
        }
    }

    /// These bounds with the streaming write bound `stream_write`.
    #[must_use]
    pub const fn with_stream_write(self, stream_write: Duration) -> Self {
        Self {
            stream_write,
            ..self
        }
    }

    /// Replies between requests restore the standing bound.
    #[must_use]
    pub const fn standing_replies(&self) -> ReplyWrites {
        self.replies(self.standing_write)
    }

    /// Puts the connection's standing write bound back on `stream`.
    ///
    /// Best-effort, like every timeout call here: a socket that cannot be changed keeps the
    /// bound it had.
    pub fn arm_standing_write<S: TimeoutWrite + ?Sized>(&self, stream: &mut S) {
        if let Err(e) = stream.set_write_timeout(Some(self.standing_write)) {
            tracing::debug!("could not arm the standing write timeout: {e}");
        }
    }

    /// Sets the write bound `request_write` of a request that runs on a helper thread.
    pub fn arm_request_write<S: TimeoutWrite + ?Sized>(&self, stream: &mut S) {
        if let Err(e) = stream.set_write_timeout(Some(self.request_write)) {
            tracing::debug!("could not arm the request write timeout: {e}");
        }
    }

    /// The time one non-streaming reply with `payload_len` payload bytes gets: the standing
    /// write bound plus the payload at the slowest accepted rate ([`PAYLOAD_MIN_RATE`]).
    #[must_use]
    pub fn reply_budget(&self, payload_len: usize) -> Duration {
        let payload_secs = u64::try_from(payload_len).unwrap_or(u64::MAX) / PAYLOAD_MIN_RATE;
        self.standing_write
            .saturating_add(Duration::from_secs(payload_secs))
    }

    /// Writes one non-streaming reply (`write`) under one absolute deadline for the whole
    /// reply, [`Self::reply_budget`] from now on `clock`, then puts the standing write bound
    /// back. A peer that takes one byte per bound does not keep the reply alive: the write ends
    /// `TimedOut` at the deadline.
    pub fn write_reply_on<S, C, T>(
        &self,
        stream: &mut S,
        payload_len: usize,
        clock: C,
        label: &'static str,
        write: impl FnOnce(&mut dyn std::io::Write) -> T,
    ) -> T
    where
        S: std::io::Write + TimeoutWrite,
        C: Clock,
    {
        self.write_reply_restoring(
            stream,
            payload_len,
            clock,
            (label, self.standing_write),
            write,
        )
    }

    /// [`Self::write_reply_on`] for a reply written while another bound is armed: `restore` is
    /// the write bound put back afterwards (with the label, `(label, restore)`), so a reply
    /// inside a streaming phase leaves that phase's bound in place.
    pub fn write_reply_restoring<S, C, T>(
        &self,
        stream: &mut S,
        payload_len: usize,
        clock: C,
        (label, restore): (&'static str, Duration),
        write: impl FnOnce(&mut dyn std::io::Write) -> T,
    ) -> T
    where
        S: std::io::Write + TimeoutWrite,
        C: Clock,
    {
        let now = clock.now();
        let deadline = now
            .checked_add(self.reply_budget(payload_len))
            .unwrap_or(now);
        write_within(stream, deadline, clock, label, restore, write)
    }

    /// The replies of a connection written while it serves something else, under the write
    /// bound `restore` that is armed meanwhile (see [`ReplyWrites`]).
    #[must_use]
    pub const fn replies(&self, restore: Duration) -> ReplyWrites {
        ReplyWrites {
            timeouts: *self,
            restore,
            clock: SystemClock,
        }
    }

    /// [`Self::write_reply_on`] on the real clock.
    pub fn write_reply<S, T>(
        &self,
        stream: &mut S,
        payload_len: usize,
        label: &'static str,
        write: impl FnOnce(&mut dyn std::io::Write) -> T,
    ) -> T
    where
        S: std::io::Write + TimeoutWrite,
    {
        self.write_reply_on(stream, payload_len, SystemClock, label, write)
    }
}

/// How a connection writes the single replies that fall into another request's time: a `PONG`
/// or a library reply while a stream, a batch, a live pass or an asset fetch runs.
///
/// Each reply has one deadline. Control messages and library responses use
/// [`ConnectionTimeouts::reply_budget`]. An event with its payload uses the active phase's
/// write bound so a stalled viewer cannot retain a checked-out worker. Both restore that
/// phase's bound afterwards.
#[derive(Clone, Copy)]
pub struct ReplyWrites<C = SystemClock> {
    timeouts: ConnectionTimeouts,
    restore: Duration,
    clock: C,
}

impl<C> ReplyWrites<C> {
    /// The write bound put back after each reply.
    #[must_use]
    pub const fn restore(&self) -> Duration {
        self.restore
    }

    /// These rules on `clock`: what a test with a fake clock passes.
    #[must_use]
    pub fn on_clock<D>(self, clock: D) -> ReplyWrites<D> {
        ReplyWrites {
            timeouts: self.timeouts,
            restore: self.restore,
            clock,
        }
    }
}

impl<C: Clock> ReplyWrites<C> {
    /// Writes one reply (`write`, with `payload_len` payload bytes) under its deadline.
    pub fn write<S, T>(
        &self,
        stream: &mut S,
        payload_len: usize,
        label: &'static str,
        write: impl FnOnce(&mut dyn std::io::Write) -> T,
    ) -> T
    where
        S: std::io::Write + TimeoutWrite,
    {
        self.timeouts.write_reply_restoring(
            stream,
            payload_len,
            &self.clock,
            (label, self.restore),
            write,
        )
    }

    /// One event, including its payload, gets the active phase's write bound. In particular
    /// a relay cannot hold a checked-out worker past the viewer's request write bound.
    #[cfg(feature = "worker")]
    pub(crate) fn write_event<S: std::io::Write + TimeoutWrite, T>(
        &self,
        stream: &mut S,
        label: &'static str,
        write: impl FnOnce(&mut dyn std::io::Write) -> T,
    ) -> T {
        let now = self.clock.now();
        let deadline = now.checked_add(self.restore).unwrap_or(now);
        write_within(stream, deadline, &self.clock, label, self.restore, write)
    }

    /// Answers a `PING` with its `PONG` under the deadline of the whole reply.
    ///
    /// # Errors
    ///
    /// [`pleochroma_net::messages::NetError`] when the reply cannot be written, `TimedOut` at
    /// the deadline.
    pub fn pong<S>(
        &self,
        stream: &mut S,
        nonce: u64,
    ) -> Result<(), pleochroma_net::messages::NetError>
    where
        S: std::io::Write + TimeoutWrite,
    {
        self.write(stream, 0, "PONG", |mut out| {
            pleochroma_net::messages::write_stream_event(
                &mut out,
                &pleochroma_net::messages::StreamEvent::Pong { nonce },
                None,
            )
        })
    }

    /// Sends the render viewer's WELCOME including its optional zoning extension.
    ///
    /// # Errors
    ///
    /// Returns the transport or encoding error, including a reply deadline expiry.
    #[cfg(feature = "worker")]
    pub fn welcome<S: std::io::Write + TimeoutWrite>(
        &self,
        stream: &mut S,
        welcome: &pleochroma_net::messages::Welcome,
    ) -> Result<(), pleochroma_net::messages::NetError> {
        self.write(stream, 0, "WELCOME", |mut out| {
            pleochroma_net::messages::write_welcome_message(&mut out, welcome)
        })
    }

    /// Writes one control message under the deadline of the whole reply.
    ///
    /// # Errors
    ///
    /// [`pleochroma_net::messages::NetError`] when the reply cannot be written, `TimedOut` at
    /// the deadline.
    pub fn message<S, M>(
        &self,
        stream: &mut S,
        label: &'static str,
        message: &M,
    ) -> Result<(), pleochroma_net::messages::NetError>
    where
        S: std::io::Write + TimeoutWrite,
        M: serde::Serialize,
    {
        self.write(stream, 0, label, |mut out| {
            pleochroma_net::messages::write_message(&mut out, message)
        })
    }

    /// Writes a library reply under the deadline of the whole reply. The reply is encoded
    /// straight into the stream (a file reply, up to `MAX_FILE_REPLY_BYTES`, is held once and
    /// never beside a second copy of its encoding); its deadline grows with its size, so the
    /// size is measured first.
    ///
    /// # Errors
    ///
    /// [`pleochroma_net::messages::NetError`] when the reply cannot be written, `TimedOut` at
    /// the deadline.
    pub fn library<S>(
        &self,
        stream: &mut S,
        response: &pleochroma_net::library::LibraryResponse,
    ) -> Result<(), pleochroma_net::messages::NetError>
    where
        S: std::io::Write + TimeoutWrite,
    {
        let mut size = CountBytes(0);
        pleochroma_net::messages::write_message_streamed(&mut size, response)?;
        self.write(stream, size.0, "library reply", |mut out| {
            pleochroma_net::messages::write_message_streamed(&mut out, response)
        })
    }

    /// Bounds the entire payload read, including the frame prefix.
    ///
    /// # Errors
    ///
    /// Returns an error if the frame cannot be read in sync before the deadline.
    pub fn discard<S: std::io::Read + crate::blocks::deadline_stream::TimeoutRead>(
        &self,
        stream: &mut S,
        message: &pleochroma_net::messages::ClientMessage,
    ) -> Result<(), pleochroma_net::messages::NetError> {
        super::connection::discard::discard(stream, message, &self.clock)
    }

    /// Refuses `message` with `code` and `text`: consumes its payload frame, then writes the
    /// refusal in the reply family of the request under the deadline of the whole reply (a
    /// message nobody is owed a reply for is only consumed).
    ///
    /// # Errors
    ///
    /// [`pleochroma_net::messages::NetError`] when the payload cannot be read in sync or the
    /// reply cannot be written, `TimedOut` at the deadline.
    pub fn refuse<S>(
        &self,
        stream: &mut S,
        message: &pleochroma_net::messages::ClientMessage,
        (code, text): (u32, &str),
    ) -> Result<(), pleochroma_net::messages::NetError>
    where
        S: std::io::Read
            + std::io::Write
            + crate::blocks::deadline_stream::TimeoutRead
            + TimeoutWrite,
    {
        self.discard(stream, message)?;
        self.write(stream, 0, "refusal", |mut out| {
            message.write_refusal(&mut out, code, text)
        })
    }
}

/// Counts the bytes written to it: the size of an encoded reply, without holding it.
struct CountBytes(usize);

impl std::io::Write for CountBytes {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reply is given time at the rate an asset payload is: one number, two users. Fails if
    /// the two constants drift apart.
    #[cfg(feature = "worker")]
    #[test]
    fn a_reply_and_an_asset_payload_share_one_minimum_rate() {
        assert_eq!(PAYLOAD_MIN_RATE, crate::assets::PAYLOAD_MIN_RATE);
    }

    /// The production values are the ones documented: a change of a default is a change of
    /// what every deployed coordinator does, and fails here. Fails if any default moves.
    #[test]
    fn the_defaults_are_the_production_bounds() {
        let defaults = ConnectionTimeouts::default();
        assert_eq!(defaults.handshake, Duration::from_secs(20));
        assert_eq!(defaults.idle_read, Duration::from_mins(5));
        assert_eq!(defaults.standing_write, Duration::from_secs(30));
        assert_eq!(defaults.request_write, Duration::from_secs(10));
        assert_eq!(defaults.stream_write, Duration::from_secs(10));
    }

    /// Each builder changes its own field and no other. Fails if a builder writes the wrong
    /// field (a test then shortens a bound it did not mean to).
    #[test]
    fn each_builder_changes_only_its_own_bound() {
        let short = Duration::from_millis(7);
        let base = ConnectionTimeouts::default();
        assert_eq!(
            base.with_handshake(short),
            ConnectionTimeouts {
                handshake: short,
                ..base
            }
        );
        assert_eq!(
            base.with_idle_read(short),
            ConnectionTimeouts {
                idle_read: short,
                ..base
            }
        );
        assert_eq!(
            base.with_standing_write(short),
            ConnectionTimeouts {
                standing_write: short,
                ..base
            }
        );
        assert_eq!(
            base.with_request_write(short),
            ConnectionTimeouts {
                request_write: short,
                ..base
            }
        );
        assert_eq!(
            base.with_stream_write(short),
            ConnectionTimeouts {
                stream_write: short,
                ..base
            }
        );
    }
}
