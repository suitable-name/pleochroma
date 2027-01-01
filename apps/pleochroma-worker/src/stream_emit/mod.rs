//! Progressive streaming: the emitter/tracer split described in `serve`'s module
//! docs.
//!
//! This module holds every piece that's testable as pure logic, independent of any
//! actual socket: [`PendingDelta`] (delta coalescing), [`next_batch_size`] (adaptive
//! sub-batch sizing), and [`downsample_preview`] (the cumulative reduced-resolution
//! snapshot `PREVIEW` sends). [`run_stream`] wires these together with a tracer thread
//! and drives the actual `Read + Write` stream; see its own doc comment and `serve`'s
//! module docs for the full architecture.

use std::time::Duration;

mod contribution;
mod downsample;
mod emitter;
mod final_encoder;
mod producer;
mod sizing;
#[cfg(test)]
mod tests;
mod tracer;

pub use contribution::{Awaited, ContributionSlot, DEFAULT_CONTRIBUTION_WAIT};
#[cfg(test)]
pub use emitter::run_stream_with;
pub use emitter::{RawPoll, poll_raw_client_message, run_stream, run_stream_timed};
pub use final_encoder::{FinalEncoder, Tonemap};
pub use producer::{Output, ProducerOutcome, ProducerSink, local_tracer};
pub use sizing::{BatchRamp, TARGET_SUBBATCH};
pub use tracer::trace_range;

/// What [`run_stream_with`] streams: the request, the negotiated payload encoding, what
/// the request becomes at the end ([`Output`]), and the viewer's reserved share of a final
/// picture, if any.
#[derive(Debug, Clone, Copy)]
pub struct StreamSpec<'a> {
    /// The request being streamed (a `FinalImageRequest` is carried as an equivalent
    /// `FinalOnly` request with no preview; see [`Output::FinalImage`]).
    pub request: &'a pleochroma_net::messages::RenderRequest,
    /// The encoding negotiated in `WELCOME`: what a request without a [`Self::link`] sends
    /// for every `FRAME`/`PREVIEW` (and, derived from it, every `DISPLAY_FRAME`).
    pub payload_encoding: pleochroma_net::messages::PayloadEncoding,
    /// The connection's adaptive-compression state (one per peer connection, shared by
    /// every request on it): chooses the encoding of each frame from the measured write
    /// speed and times each frame's blocking write. `None` pins every frame to
    /// [`Self::payload_encoding`], unmeasured.
    pub link: Option<&'a std::sync::Arc<pleochroma_net::messages::adaptive::PeerLink>>,
    /// Radiance or a final picture.
    pub output: Output,
    /// The viewer's reserved tail of a `FinalImageRequest`, if it asked to
    /// contribute one -- `None` for every `RENDER` and for a `FinalImageRequest` with
    /// `viewer_samples == 0`. The emitter loop routes an incoming `CONTRIBUTION` here
    /// (see `emitter::run_stream_loop`); the coordinator job's producer thread waits on
    /// it once its own lanes finish (see `crate::coordinator::job::producer`).
    pub contribution: Option<&'a ContributionSlot>,
    /// How long the producer may go without adding a sample or finishing an image row (the
    /// rows a CPU sub-batch counts, see `Progress::rows_done`) before the emitter fails the
    /// request with `error_codes::PRODUCER_STALLED` (see `emitter::run_stream_loop`). The same
    /// window bounds the wait for a producer to stop after a `CANCEL`, a close or a transport
    /// error: one that has not stopped by then is detached, not joined.
    ///
    /// `None` for a coordinator job, which legitimately waits in its viewer's FIFO or for
    /// a joined worker with no sample landing; `Some` for a request served directly by
    /// the local tracer (a plain worker, or a coordinator's own lane), where a producer
    /// that stops advancing is wedged -- and the emitter's own `PROGRESS` heartbeat would
    /// otherwise keep the client's silence-based liveness deadline satisfied forever.
    pub stall_timeout: Option<Duration>,
    /// The producer ends the request with [`ProducerOutcome::Complete`]'s `final_total` (the
    /// coordinator's merge of its chunks, which every coordinator job supplies). The emitter then
    /// keeps no running total for the `FinalOnly` frame or the `FINAL_IMAGE`, which are built
    /// from `final_total`: no frame of memory and no fold per tick. A producer that ends without
    /// one fails the request. `false` for a request traced locally.
    pub final_total_supplied: bool,
    /// The 8-bit conversion of a `FINAL_IMAGE` ([`Output::FinalImage`]); `None` is [`Tonemap`].
    pub final_encoder: Option<&'a dyn FinalEncoder>,
}

/// The stall window a directly served request gets: `StreamSpec::stall_timeout` for a
/// plain worker and a coordinator's own-lane route.
///
/// Generous on purpose. The first sample lands only after the tracer's calibration probe
/// and, on a cold GPU, a pipeline compile, and a large sub-batch is sized to about a second
/// of work. Two minutes is well past either, yet short enough that a wedged lane does not
/// hold a batch client's slot for long.
pub const PRODUCER_STALL_TIMEOUT: Duration = Duration::from_secs(120);

/// This worker's cadence floor, advertised in `WELCOME::min_cadence_ms`.
///
/// It matches [`TARGET_SUBBATCH`]: emitting faster than one sub-batch completes is not
/// meaningful, since there is nothing new to send in between.
pub const MIN_CADENCE_FLOOR_MS: u32 = 100;

/// How long `emitter::poll_for_client_message` and `crate::serve::tilt::poll_for_cancel`
/// wait for the remainder of a message once its first byte has arrived.
///
/// Shared so the two implementations of this pattern cannot drift to different bounds.
///
/// Both read a message's length-prefix first byte with a raw, timeout-tolerant `read()`
/// so a timeout can only land BEFORE any byte has arrived. Once a byte arrives, the
/// remainder gets this bounded window instead of `None`, so a peer that sends a partial
/// frame and then goes silent hits a protocol error (tearing down the connection)
/// instead of hanging the reading thread forever.
///
/// 5s is generous relative to both functions' millisecond-scale first-byte poll
/// interval: a real message (tiny -- a `CANCEL` or pipelined `RenderRequest`) completes
/// well under a second even on a slow link, leaving slack for congestion without
/// leaving a stalled connection blocking indefinitely.
pub const FRAME_REMAINDER_TIMEOUT: Duration = Duration::from_secs(5);

/// Hard ceiling, independent of `cadence_ms`, on the gap between two `StreamEvent`s while a
/// request streams.
///
/// A bare `Progress` heartbeat fills the gap when nothing else is due.
///
/// The editor's remote-render connection declares a worker dead after its own
/// `LIVENESS_TIMEOUT` (8s) with no `StreamEvent` received (30s grace before the first
/// event); this is a quarter of that, leaving slack for one lost heartbeat without the
/// next also missing the deadline.
///
/// Can't just be `request.stream.cadence_ms`: that's client-chosen with only a floor
/// ([`MIN_CADENCE_FLOOR_MS`]), and a large export legitimately requests a large cadence
/// for fewer, bigger payloads that could otherwise go silent past `LIVENESS_TIMEOUT`.
/// The emitter loop wakes at least this often unconditionally and heartbeats with the
/// latest `samples_done` whenever nothing else went out; a due cadence tick is never
/// delayed by this.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(2);

pub use crate::blocks::deadline_stream::TimeoutRead;
/// Ends the TCP connection under a stream, in both directions, when it drops.
///
/// The emitter's socket watcher (`emitter::watch`) holds a second handle on the socket while it
/// waits in `peek`, so dropping the stream alone does not close the connection: the operating
/// system sends the `FIN` only when the last handle goes, and a parked watcher goes at the peer's
/// next byte. The one request loop (`serve_requests`, which the viewer connection and the
/// `join`ed worker's session both run) holds one of these, so a connection the worker ends (the
/// peer closed, an error, the idle bound, a stop) gives the peer its end of stream at once. A
/// stream without a socket (a test double) makes it a no-op.
#[must_use = "dropping the guard closes the connection at once"]
pub struct CloseOnDrop(Option<std::net::TcpStream>);

impl CloseOnDrop {
    /// A guard over a second handle on the socket under `stream`.
    pub fn of<S: TimeoutRead + ?Sized>(stream: &S) -> Self {
        Self(stream.readiness_socket())
    }
}

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        if let Some(socket) = self.0.take() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Whether [`TimeoutCache`] has applied a read timeout yet, and if so, the last value
/// it applied -- a named alternative to `Option<Option<Duration>>` (flagged by
/// `clippy::option_option`, and less self-explanatory at every call site than a type
/// whose variants say what they mean).
#[derive(Debug, Default, PartialEq, Eq)]
enum LastTimeout {
    /// [`TimeoutCache::apply`] has never been called (or never succeeded) yet -- the
    /// next call always reaches the real `set_read_timeout`, whatever value it's given,
    /// rather than assuming the socket already matches some value.
    #[default]
    Unknown,
    /// The last value successfully applied -- itself `Option<Duration>` (`None` is a
    /// meaningful, cacheable value here: "no timeout").
    Applied(Option<Duration>),
}

/// Caches the last read timeout applied through [`TimeoutCache::apply`], so repeat settings
/// skip the `set_read_timeout` syscall.
///
/// # Why this exists
///
/// `run_stream`'s emitter calls [`emitter::poll_for_client_message`] every
/// [`emitter::EMITTER_POLL`] (20ms), which calls `set_read_timeout` once for the poll
/// window, and once more after the first byte of a message arrives. On an idle streaming
/// connection (no `CANCEL`, no pipelined `RenderRequest` ever arriving) that would be ~50
/// setsockopt syscalls/s for no behavioral benefit, since the value being set is
/// identical to what's already on the socket. [`Self::apply`] makes every call after the
/// first a no-op whenever the requested value hasn't changed since the last one this
/// cache actually applied (pinned by `a_repeated_timeout_is_applied_once` in the tests).
///
/// Owned by `run_stream` for the life of one request and passed by `&mut` into
/// `poll_for_client_message`; a fresh cache per request means a new request never
/// trusts an assumption inherited from a previous one about what's currently on the
/// socket -- see [`Self::new`].
#[derive(Debug, Default)]
pub struct TimeoutCache {
    last: LastTimeout,
}

impl TimeoutCache {
    /// A fresh cache with nothing recorded yet -- the next [`Self::apply`] call always
    /// reaches the real `set_read_timeout`, whatever value it's given.
    pub(crate) const fn new() -> Self {
        Self {
            last: LastTimeout::Unknown,
        }
    }

    /// Applies `duration` as `stream`'s read timeout via [`TimeoutRead::set_read_timeout`],
    /// skipping the call entirely if `duration` is exactly what this cache last applied
    /// successfully.
    ///
    /// A failed `set_read_timeout` call does NOT update the cached value: whatever was
    /// last successfully applied is presumably still what the socket actually has, so a
    /// later retry of the same `duration` correctly tries again rather than being
    /// skipped as a false no-op.
    pub(crate) fn apply<S: TimeoutRead + ?Sized>(
        &mut self,
        stream: &mut S,
        duration: Option<Duration>,
    ) -> std::io::Result<()> {
        if self.last == LastTimeout::Applied(duration) {
            return Ok(());
        }
        stream.set_read_timeout(duration)?;
        self.last = LastTimeout::Applied(duration);
        Ok(())
    }
}

/// A stream that can have a write timeout applied. It lives with the deadline writes in
/// [`crate::blocks::deadline_stream`], so the enrollment listener of a build without the
/// worker writes its replies the same way; [`run_stream`]'s emitter uses it for its streaming
/// write bound ([`crate::serve::ConnectionTimeouts::stream_write`]).
pub use crate::blocks::deadline_stream::TimeoutWrite;

/// How [`run_stream`] ended, so the caller knows what (if anything) is still to be written.
///
/// For [`Completed`](StreamOutcome::Completed), every `StreamEvent` is already sent (a normal
/// finish and a cancellation both end with a `DONE`). Only [`TracePanicked`] and [`Failed`]
/// need the caller to send `StreamEvent::Error`. [`run_stream`] returns this alongside an
/// `Option<RenderRequest>` for a pipelined request.
///
/// [`TracePanicked`]: StreamOutcome::TracePanicked
/// [`Failed`]: StreamOutcome::Failed
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamOutcome {
    /// The request ran to completion (`DONE { cancelled: false }`) or was cancelled
    /// (`DONE { cancelled: true }`) -- either way, every [`StreamEvent`] this request
    /// will ever produce has already been written.
    Completed,
    /// `pleochroma`'s tracer panicked on this (validation-passing but pathological) scene.
    /// Nothing beyond whatever `FRAME`/`PREVIEW`/`PROGRESS` had already gone out before
    /// the panic has been written -- no `DONE`, since there is no valid outcome to
    /// report. The caller is expected to send `StreamEvent::Error` itself.
    TracePanicked,
    /// The producer could not complete the request (a coordinator that lost every lane:
    /// `error_codes::ALL_WORKERS_LOST`; a producer that made no progress for
    /// [`StreamSpec::stall_timeout`]: `error_codes::PRODUCER_STALLED`), or its final
    /// picture could not be encoded. No `DONE` was written; the caller sends this
    /// `ErrorMsg` as `StreamEvent::Error`.
    Failed(pleochroma_net::messages::ErrorMsg),
}

/// The short label the per-request `info!` lines use: `completed`, `trace panicked` or
/// `failed code N`.
impl std::fmt::Display for StreamOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Completed => f.write_str("completed"),
            Self::TracePanicked => f.write_str("trace panicked"),
            Self::Failed(error) => write!(f, "failed code {}", error.code),
        }
    }
}
