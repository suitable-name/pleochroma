//! Waiting for the start of a control frame on a stream that also sets its own read timeout.
//!
//! `pleochroma_net::framing::poll_frame` takes the reader and a closure that sets the read
//! timeout. Both need the same stream, so the stream is lent to each in turn.

use crate::{
    blocks::{clock::Clock, deadline_stream::TimeoutWrite},
    serve::ReplyWrites,
};
use pleochroma_net::{
    framing::{self, FramingError, MAX_CONTROL_FRAME_LEN},
    messages::{StreamEvent, control_frame_refusal, write_stream_event},
};
use std::{
    cell::RefCell,
    io::{self, Read, Write},
    time::Duration,
};

/// Tells a peer why its connection ends when `error` is a control frame over
/// [`MAX_CONTROL_FRAME_LEN`]: an `ERROR` (`VALIDATION_FAILED`) naming the size it claimed and the
/// limit, written before the caller closes the connection. Any other framing error writes
/// nothing. The frame's bytes were never read, so the connection cannot go on after this.
///
/// A failed write is only logged: the connection is closing either way.
pub fn refuse_oversized_frame<W: Write + TimeoutWrite, C: Clock>(
    stream: &mut W,
    error: &FramingError,
    replies: &ReplyWrites<C>,
) {
    let Some(refusal) = control_frame_refusal(error) else {
        return;
    };
    if let Err(write_error) = replies.write(stream, 0, "oversized frame", |mut out| {
        write_stream_event(&mut out, &StreamEvent::Error(refusal), None)
    }) {
        tracing::debug!("could not tell the peer its frame was too large: {write_error}");
    }
}

/// A reader over a stream that the timeout setter borrows between two reads.
struct SharedReader<'a, 'b, S>(&'a RefCell<&'b mut S>);

impl<S: Read> Read for SharedReader<'_, '_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.borrow_mut().read(buf)
    }
}

/// Waits up to `poll` for the first byte of a control frame and reads the frame to the end
/// under `rest`: `framing::poll_frame` for a stream whose read timeout is set through
/// `set_timeout(stream, timeout)`.
///
/// `Ok(None)` means nothing arrived within `poll` and the stream is intact.
///
/// # Errors
///
/// Every error of `framing::poll_frame` (a close, a frame over [`MAX_CONTROL_FRAME_LEN`], a
/// failure inside a frame or of `set_timeout`); each means the connection is to be closed. A
/// frame over the bound is answered first, with the `ERROR` of [`refuse_oversized_frame`]: this
/// is the one reader of a viewer's control frames, so every read of the connection answers the
/// same way and no call site has to remember it.
#[cfg(feature = "worker")]
pub fn poll_control_frame<S: Read + Write + TimeoutWrite, C: Clock>(
    stream: &mut S,
    replies: &ReplyWrites<C>,
    poll: Duration,
    rest: Duration,
    set_timeout: impl FnMut(&mut S, Option<Duration>) -> io::Result<()>,
) -> Result<Option<Vec<u8>>, FramingError> {
    let result = poll_control_frame_unanswered(stream, poll, rest, set_timeout);
    if let Err(error) = &result {
        refuse_oversized_frame(stream, error, replies);
    }
    result
}

/// [`poll_control_frame`] without the answer to an over-size frame: for a reader of the admin
/// protocol or of a reply, which have their own error handling (and for the stream types that
/// cannot be written).
///
/// # Errors
///
/// As [`poll_control_frame`], none of them answered.
pub fn poll_control_frame_unanswered<S: Read>(
    stream: &mut S,
    poll: Duration,
    rest: Duration,
    mut set_timeout: impl FnMut(&mut S, Option<Duration>) -> io::Result<()>,
) -> Result<Option<Vec<u8>>, FramingError> {
    let cell = RefCell::new(stream);
    let mut reader = SharedReader(&cell);
    framing::poll_frame(&mut reader, MAX_CONTROL_FRAME_LEN, poll, rest, |timeout| {
        set_timeout(&mut **cell.borrow_mut(), timeout)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A control frame over the bound is refused by the one polling helper, and the
    /// refusal reaches the peer as an `ERROR` event naming the limit; a close between frames is
    /// the clean close, not a refusal.
    #[test]
    fn an_oversized_control_frame_is_refused_and_answered() {
        let poll = Duration::from_millis(10);
        let mut input = Cursor::new((MAX_CONTROL_FRAME_LEN + 1).to_le_bytes().to_vec());
        let error =
            poll_control_frame_unanswered(&mut input, poll, poll, |_, _| Ok(())).unwrap_err();
        assert!(
            matches!(error, FramingError::FrameTooLarge { .. }),
            "{error:?}"
        );

        let mut sent = Vec::new();
        refuse_oversized_frame(
            &mut sent,
            &error,
            &crate::serve::ConnectionTimeouts::default().standing_replies(),
        );
        let frame = framing::read_frame(&mut Cursor::new(sent)).unwrap();
        let event: StreamEvent = pleochroma_net::messages::decode_control_frame(&frame).unwrap();
        assert!(
            matches!(&event, StreamEvent::Error(m) if m.message.contains("limit")),
            "{event:?}"
        );

        let mut closed = Cursor::new(Vec::new());
        let error =
            poll_control_frame_unanswered(&mut closed, poll, poll, |_, _| Ok(())).unwrap_err();
        let mut nothing = Vec::new();
        refuse_oversized_frame(
            &mut nothing,
            &error,
            &crate::serve::ConnectionTimeouts::default().standing_replies(),
        );
        assert!(nothing.is_empty(), "a close is answered with nothing");
    }
}
