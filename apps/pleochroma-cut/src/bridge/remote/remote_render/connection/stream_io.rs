//! Reading length-prefixed stream-event frames off a connection with a bounded,
//! timeout-tolerant poll, and translating a decoded [`StreamEvent`] plus its
//! [`ApplyOutcome`] into the [`RemoteUpdate`] the GUI actually consumes.

use super::super::types::{RemoteStream, RemoteUpdate, StreamEventFrame};
use pleochroma_net::{
    client::ApplyOutcome,
    framing::{self, MAX_CONTROL_FRAME_LEN, MAX_FRAME_LEN},
    messages::{ErrorMsg, NetError, StreamEvent, error_codes},
};
use std::{cell::RefCell, io::Read};

/// Translates one applied [`StreamEvent`]/[`ApplyOutcome`] pair into the
/// [`RemoteUpdate`] the GUI actually consumes -- shared by `super::one_shot::run`'s
/// inner loop and `super::persistent`'s `route_event`, so a one-shot and a persistent
/// connection report identically. `None` for [`ApplyOutcome::StaleDropped`]: a stale
/// reply is silently dropped, never surfaced as an update of any kind.
pub(super) fn to_remote_update(
    request_id: u32,
    event: &StreamEvent,
    outcome: ApplyOutcome,
) -> Option<RemoteUpdate> {
    match outcome {
        ApplyOutcome::FrameSummed { samples_done } => Some(RemoteUpdate::Frame {
            request_id,
            samples_done,
        }),
        ApplyOutcome::PreviewReplaced => Some(RemoteUpdate::Preview { request_id }),
        ApplyOutcome::Progress { samples_done } => Some(RemoteUpdate::Progress {
            request_id,
            samples_done,
        }),
        ApplyOutcome::Preparing { done, total } => Some(RemoteUpdate::Preparing {
            request_id,
            done,
            total,
        }),
        ApplyOutcome::Done { cancelled } => Some(RemoteUpdate::Done {
            request_id,
            cancelled,
        }),
        ApplyOutcome::WorkerError => {
            let StreamEvent::Error(e) = event else {
                unreachable!("WorkerError only ever comes from applying an Error event")
            };
            Some(worker_error_update(request_id, e))
        }
        ApplyOutcome::DisplayFrameReplaced => {
            let StreamEvent::DisplayFrame(h) = event else {
                unreachable!("DisplayFrameReplaced only comes from a DisplayFrame event")
            };
            Some(RemoteUpdate::DisplayFrame {
                request_id,
                samples_done: h.samples_done,
            })
        }
        ApplyOutcome::FinalImageReceived => Some(RemoteUpdate::FinalImage { request_id }),
        ApplyOutcome::CapabilityChanged => {
            let StreamEvent::CapabilityChanged { render } = event else {
                unreachable!("CapabilityChanged only comes from a CapabilityChanged event")
            };
            Some(RemoteUpdate::CapabilityChanged {
                request_id,
                render: render.clone(),
            })
        }
        // No `PING` is ever sent, so a `PONG` is unsolicited; a stale event is dropped.
        // `NEED_ASSET` is answered by the connection loop itself before it gets here
        // (`super::asset_upload`), never surfaced as an update.
        ApplyOutcome::StaleDropped | ApplyOutcome::Pong { .. } | ApplyOutcome::NeedAsset { .. } => {
            None
        }
    }
}

/// The user-facing note for a coordinator's `ALL_WORKERS_LOST` stream error.
const ALL_WORKERS_LOST_NOTE: &str = "All remote workers were lost";

/// Translates a server `ERROR` into the terminal update the GUI acts on:
/// `UNSUPPORTED_REQUEST` (a plain worker asked for a v14 coordinator feature) becomes
/// [`RemoteUpdate::Unsupported`] so callers fall back instead of failing;
/// `ALL_WORKERS_LOST` becomes a [`RemoteUpdate::Failed`] with a clear note (the
/// ordinary remote-failure/fallback paths then apply); anything else is `Failed` with
/// the server's own message.
pub(super) fn worker_error_update(request_id: u32, error: &ErrorMsg) -> RemoteUpdate {
    match error.code {
        error_codes::UNSUPPORTED_REQUEST => RemoteUpdate::Unsupported {
            request_id,
            message: error.message.clone(),
        },
        error_codes::ALL_WORKERS_LOST => RemoteUpdate::Failed {
            request_id,
            message: if error.message.is_empty() {
                ALL_WORKERS_LOST_NOTE.to_string()
            } else {
                format!("{ALL_WORKERS_LOST_NOTE} ({})", error.message)
            },
        },
        _ => RemoteUpdate::Failed {
            request_id,
            message: error.message.clone(),
        },
    }
}

/// Attempts to read one length-prefixed frame from `stream`. A `WouldBlock` or `TimedOut`
/// error from the short read timeout set here means "nothing pending yet", not a failure.
/// The worker's `poll_for_client_message` (`apps/pleochroma-worker/src/stream_emit/emitter/
/// polling.rs`) works the same way.
///
/// Once a byte has arrived, the rest of the frame (the remaining length-prefix bytes and the
/// payload, capped at `MAX_CONTROL_FRAME_LEN`) is read under [`super::FRAME_REMAINDER_TIMEOUT`].
/// A timeout there is a protocol error, since a frame already in flight must finish.
fn try_read_one_frame(
    stream: &mut RemoteStream,
    poll_timeout: std::time::Duration,
) -> Result<Option<Vec<u8>>, NetError> {
    // Once a byte has arrived, `poll_stream_frame` commits to reading the rest under a
    // bounded timeout, not `None`: a stall there is a protocol error, not "nothing new yet".
    poll_stream_frame(
        stream,
        MAX_CONTROL_FRAME_LEN,
        poll_timeout,
        super::FRAME_REMAINDER_TIMEOUT,
        |stream, timeout| stream.sock.set_read_timeout(timeout),
    )
    .map_err(NetError::Framing)
}

/// [`framing::poll_frame`] on a stream whose read timeout is set through the stream itself:
/// `set_timeout` receives the stream and the timeout to arm. `framing::poll_frame` takes the
/// reader and the timeout setter as two separate borrows, so both go through one
/// [`RefCell`]; they are never active at the same time.
///
/// # Errors
///
/// As [`framing::poll_frame`].
pub fn poll_stream_frame<S: Read>(
    stream: &mut S,
    max: u32,
    poll: std::time::Duration,
    rest: std::time::Duration,
    mut set_timeout: impl FnMut(&mut S, Option<std::time::Duration>) -> std::io::Result<()>,
) -> Result<Option<Vec<u8>>, framing::FramingError> {
    /// The reader half of the shared stream.
    struct SharedReader<'a, 'b, S>(&'a RefCell<&'b mut S>);

    impl<S: Read> Read for SharedReader<'_, '_, S> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            (**self.0.borrow_mut()).read(buf)
        }
    }

    let shared = RefCell::new(stream);
    framing::poll_frame(&mut SharedReader(&shared), max, poll, rest, |timeout| {
        set_timeout(&mut **shared.borrow_mut(), timeout)
    })
}

/// The timeout-tolerant equivalent of [`pleochroma_net::messages::read_stream_event`]:
/// `Ok(None)` means "nothing arrived within `poll_timeout`", not an error -- lets
/// `super::one_shot::run`'s loop interleave checking for a `RemoteCommand` between read
/// attempts without a second thread ever touching `stream`. See the connection
/// module's own doc comment.
pub(super) fn try_read_stream_event(
    stream: &mut RemoteStream,
    poll_timeout: std::time::Duration,
) -> Result<Option<StreamEventFrame>, NetError> {
    let Some(header_bytes) = try_read_one_frame(stream, poll_timeout)? else {
        return Ok(None);
    };
    let event: StreamEvent = postcard::from_bytes(&header_bytes)?;
    let payload = match event.payload_len() {
        Some(expected) => {
            // The header already declared the payload's length: never accept more.
            let bytes = framing::read_frame_bounded(stream, expected.min(MAX_FRAME_LEN))
                .map_err(NetError::Framing)?;
            if u32::try_from(bytes.len()) != Ok(expected) {
                return Err(NetError::FramePayloadLenMismatch {
                    declared: expected,
                    actual: bytes.len(),
                });
            }
            Some(bytes)
        }
        None => None,
    };
    Ok(Some((event, payload)))
}
