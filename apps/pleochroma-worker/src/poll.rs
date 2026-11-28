//! Waiting for the start of a control frame on a stream that also sets its own read timeout.
//!
//! `pleochroma_net::framing::poll_frame` takes the reader and a closure that sets the read
//! timeout. Both need the same stream, so the stream is lent to each in turn.

use pleochroma_net::framing::{self, FramingError, MAX_CONTROL_FRAME_LEN};
use std::{
    cell::RefCell,
    io::{self, Read},
    time::Duration,
};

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
/// failure inside a frame or of `set_timeout`); each means the connection is to be closed.
pub fn poll_control_frame<S: Read>(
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
