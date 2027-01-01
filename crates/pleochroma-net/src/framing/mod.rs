//! Length-prefixed message framing over any [`Read`]/[`Write`].
//!
//! Every message on the wire (see [`crate::messages`]) is preceded by a 4-byte
//! little-endian `u32` payload length. Framing is deliberately generic over `Read`/
//! `Write` rather than tied to a socket type -- that keeps it fully testable against an
//! in-memory [`std::io::Cursor`] with no networking at all, and the exact same functions
//! work unchanged over a `TcpStream` or a TLS stream, since both implement the same
//! traits.
//!
//! [`read_frame`] reads the payload with [`Read::take`] and [`Read::read_to_end`], which
//! loop internally until the declared length arrives or a real error/EOF occurs -- so a
//! reader that only hands back a few bytes per call (a slow socket, or a message that
//! arrives split across two TCP segments) is handled correctly with no special-casing
//! here. A lying length prefix commits at most 1 MiB up front;
//! the buffer then grows with the bytes received, and the rest of the declared length is
//! reserved at once only after an eighth of it has arrived. See the `tests` module for a
//! reader that deliberately exercises the partial-read case.
//!
//! # What an error means
//!
//! - [`FramingError::Io`] with `UnexpectedEof` and nothing read of a frame: the peer closed
//!   between frames. (A TLS stream reports a close without `close_notify` as
//!   `UnexpectedEof` too, so inside a frame the readers turn it into
//!   [`FramingError::TruncatedFrame`].)
//! - [`FramingError::TruncatedFrame`]: the stream ended inside a frame.
//! - [`FramingError::Io`] with a timeout kind: a read timed out. The bytes of a frame that
//!   were already consumed are gone, so after a timeout INSIDE a frame the connection is
//!   unusable and must be closed. A timeout before the first byte loses nothing; only
//!   [`poll_frame`] may treat it as "nothing arrived".
//! - Any other error: close the connection.

use std::{
    io::{self, Read, Write},
    time::Duration,
};

use zeroize::Zeroizing;

/// Hard cap on a single frame's payload length.
///
/// Guards against a corrupt or hostile length prefix causing an attempted
/// multi-gigabyte allocation before any content has even been read. Comfortably larger
/// than any radiance buffer this protocol is expected to carry (a 4K frame's `Vec3`
/// buffer is about 95 MiB).
pub const MAX_FRAME_LEN: u32 = 512 * 1024 * 1024;

/// Cap for every control message.
///
/// Covers `ClientMessage`, `StreamEvent`, enrollment and handshake messages. Legitimate
/// control messages are well under this; only the raw radiance, asset and contribution
/// payload frames that follow a header are larger, and those carry their own bounds.
pub const MAX_CONTROL_FRAME_LEN: u32 = 1024 * 1024;

/// How long an authenticated connection may idle between requests.
///
/// A connection that sends no message for this long is closed by the server. Peers
/// heartbeat (`PING`) far more often, so only a dead or hostile peer ever reaches it.
pub const IDLE_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_mins(5);

/// The fixed part of the time one payload may take to arrive, whatever its size.
pub const PAYLOAD_TIME_BASE: Duration = Duration::from_secs(30);

/// The slowest link (bytes per second) the time of a payload is sized for.
pub const PAYLOAD_MIN_RATE: u64 = 256 * 1024;

/// The total time a payload of `len` bytes may take to arrive.
#[must_use]
pub fn payload_time_budget(len: u32) -> Duration {
    PAYLOAD_TIME_BASE + Duration::from_secs(u64::from(len).div_ceil(PAYLOAD_MIN_RATE))
}

/// Number of bytes in the length prefix itself.
pub const LEN_PREFIX_BYTES: usize = 4;

/// Payload capacity reserved up front; larger frames grow as bytes arrive.
pub(crate) const INITIAL_PAYLOAD_CAPACITY: usize = 1024 * 1024;

/// A payload buffer reserves the whole declared length once this fraction of it (one
/// divided by this number) has arrived. A peer that lies about a length must send that share
/// first, so the memory it can commit is bounded by this factor over what it sent.
pub(crate) const RESERVE_SHARE_DIVISOR: usize = 8;

/// Payloads up to this length are written together with their length prefix in one call,
/// so a TLS stream sends one record and a socket with `TCP_NODELAY` one segment.
const COALESCE_LIMIT: usize = 64 * 1024;

/// Everything that can go wrong reading or writing one length-prefixed frame.
///
/// See the module documentation for which errors mean "close the connection".
#[derive(Debug)]
#[non_exhaustive]
pub enum FramingError {
    /// The underlying reader/writer failed. A reader that ends exactly at a frame
    /// boundary (no byte of the next length prefix) reports `ErrorKind::UnexpectedEof`
    /// here -- the peer closed the connection cleanly between frames. A read timeout is
    /// reported here too, with its own error kind.
    Io(io::Error),
    /// The reader ended inside a frame: after part of a length prefix, or before the
    /// declared payload length arrived (including a TLS stream that reports a close without
    /// `close_notify` as `UnexpectedEof` after the frame began). Unlike a clean close at a
    /// frame boundary this is never a normal way for a connection to end.
    TruncatedFrame,
    /// The length prefix (read or about to be written) exceeds the cap in force: a
    /// reader's `max` (at most [`MAX_FRAME_LEN`]) or, when writing, [`MAX_FRAME_LEN`].
    FrameTooLarge {
        /// The declared or attempted payload length in bytes. It is wider than the length
        /// prefix, so a payload that does not fit the prefix at all is reported with its
        /// real length.
        len: u64,
        /// The cap that was exceeded.
        max: u32,
    },
}

impl std::fmt::Display for FramingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "framing I/O error: {e}"),
            Self::TruncatedFrame => write!(f, "the connection closed in the middle of a frame"),
            Self::FrameTooLarge { len, max } => write!(f, "frame length {len} exceeds max {max}"),
        }
    }
}

impl std::error::Error for FramingError {}

impl From<io::Error> for FramingError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The length prefix for a payload of `payload_len` bytes, or [`FramingError::FrameTooLarge`]
/// naming the real length when it is above `max` -- also when it does not fit the 4-byte
/// prefix at all.
///
/// # Errors
///
/// [`FramingError::FrameTooLarge`] as above.
pub(crate) fn checked_frame_len(payload_len: usize, max: u32) -> Result<u32, FramingError> {
    match u32::try_from(payload_len) {
        Ok(len) if len <= max => Ok(len),
        _ => Err(FramingError::FrameTooLarge {
            len: u64::try_from(payload_len).unwrap_or(u64::MAX),
            max,
        }),
    }
}

/// Writes one length-prefixed frame: a 4-byte little-endian length, then `payload`
/// verbatim.
///
/// # Errors
///
/// Returns [`FramingError::FrameTooLarge`] (with the payload's real length) if `payload`
/// exceeds [`MAX_FRAME_LEN`], and [`FramingError::Io`] if the underlying writer fails.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> Result<(), FramingError> {
    let len = checked_frame_len(payload.len(), MAX_FRAME_LEN)?;
    if payload.len() <= COALESCE_LIMIT {
        // One write for prefix and payload. The copy is wiped on drop because a payload may
        // be a secret.
        let mut frame = Zeroizing::new(Vec::with_capacity(LEN_PREFIX_BYTES + payload.len()));
        frame.extend_from_slice(&len.to_le_bytes());
        frame.extend_from_slice(payload);
        writer.write_all(&frame)?;
    } else {
        writer.write_all(&len.to_le_bytes())?;
        writer.write_all(payload)?;
    }
    Ok(())
}

/// Reads one length-prefixed frame written by [`write_frame`], blocking (looping on
/// partial reads) until the whole length prefix and payload have arrived.
///
/// # Errors
///
/// Returns [`FramingError::FrameTooLarge`] if the length prefix exceeds
/// [`MAX_FRAME_LEN`], [`FramingError::Io`] if the underlying reader fails (an
/// `UnexpectedEof` there, before any byte of the frame, means it ended cleanly at a frame
/// boundary), and [`FramingError::TruncatedFrame`] if it ends inside a frame.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Vec<u8>, FramingError> {
    read_frame_bounded(reader, MAX_FRAME_LEN)
}

/// Reads one length-prefixed frame exactly like [`read_frame`], but rejects any length
/// prefix greater than `max` instead of [`MAX_FRAME_LEN`] -- before allocating anything
/// for the payload.
///
/// For a listener that hasn't yet authenticated its peer (e.g. the enrollment
/// listener's bare TLS accept, which requires no client certificate), the request
/// shapes actually expected are a few dozen bytes; there is no reason to let an
/// unauthenticated peer's length prefix commit this process to allocating anywhere near
/// [`MAX_FRAME_LEN`] (512 MiB) before a single content byte has even arrived. [`read_frame`]
/// is exactly this function called with `max = MAX_FRAME_LEN`.
///
/// # Errors
///
/// Returns [`FramingError::FrameTooLarge`] (`max` reported as the cap) if the length
/// prefix exceeds `max`, [`FramingError::Io`] if the underlying reader fails, and
/// [`FramingError::TruncatedFrame`] if it ends inside a frame.
pub fn read_frame_bounded<R: Read>(reader: &mut R, max: u32) -> Result<Vec<u8>, FramingError> {
    let len = read_len_prefix(reader)?;
    check_prefix(len, max)?;
    read_payload(reader, len)
}

/// [`read_frame_bounded`] for a frame that carries a secret: the payload buffer is wiped when
/// the returned value drops, and also when the read fails after part of the payload has
/// arrived.
///
/// A frame of up to 1 MiB is read into one allocation, so no earlier copy is left behind by
/// the buffer growing.
///
/// # Errors
///
/// As [`read_frame_bounded`].
pub fn read_frame_bounded_zeroizing<R: Read>(
    reader: &mut R,
    max: u32,
) -> Result<Zeroizing<Vec<u8>>, FramingError> {
    let len = read_len_prefix(reader)?;
    check_prefix(len, max)?;
    let mut payload = Zeroizing::new(Vec::new());
    read_payload_into(reader, len, &mut payload)?;
    Ok(payload)
}

/// Reads one length-prefixed frame and drops its payload without buffering it, returning
/// the payload length that was skipped.
///
/// For a frame the caller has decided to ignore (an unrequested asset): the bound is
/// checked before anything is read, the bytes go straight to a sink, and a reader that
/// ends before the declared length reports [`FramingError::TruncatedFrame`].
///
/// # Errors
///
/// As [`read_frame_bounded`].
pub fn skip_frame_bounded<R: Read>(reader: &mut R, max: u32) -> Result<u32, FramingError> {
    let len = read_len_prefix(reader)?;
    check_prefix(len, max)?;
    let skipped = io::copy(&mut reader.take(u64::from(len)), &mut io::sink())
        .map_err(truncated_if_unexpected_eof)?;
    if skipped != u64::from(len) {
        return Err(FramingError::TruncatedFrame);
    }
    Ok(len)
}

/// Reads the rest of a frame whose first length-prefix bytes the caller already consumed.
///
/// `already_read` holds one to four prefix bytes, as in a poll loop that waits for the first
/// byte with a short timeout and then finishes the frame. Behaves exactly like
/// [`read_frame_bounded`] with `max`: the bound is checked before any payload allocation, the
/// payload buffer grows with the bytes received, and a reader that ends inside the frame
/// reports [`FramingError::TruncatedFrame`].
///
/// # Errors
///
/// As [`read_frame_bounded`].
///
/// # Panics
///
/// Panics if `already_read` is empty or longer than [`LEN_PREFIX_BYTES`].
pub fn read_frame_continuing<R: Read>(
    reader: &mut R,
    already_read: &[u8],
    max: u32,
) -> Result<Vec<u8>, FramingError> {
    assert!(
        (1..=LEN_PREFIX_BYTES).contains(&already_read.len()),
        "a continued frame has between one and four length-prefix bytes already read"
    );
    let mut len_bytes = [0u8; LEN_PREFIX_BYTES];
    len_bytes[..already_read.len()].copy_from_slice(already_read);
    // With at least one prefix byte read, an end of stream is mid-frame, not a clean close.
    let len = complete_len_prefix(reader, len_bytes, already_read.len())?;
    check_prefix(len, max)?;
    read_payload(reader, len)
}

/// Waits for the start of a frame, then reads it to the end: the one loop for a connection
/// that must stay responsive between frames.
///
/// `set_timeout` sets the stream's read timeout (`None` for no timeout). It is called with
/// `Some(poll)` first; the first read of the length prefix then waits at most `poll`. Once a
/// byte has arrived it is called with `Some(rest)`, and the remainder of the frame must
/// arrive under that timeout. The timeout is left at `rest` on return; the next call sets it
/// again.
///
/// Returns `Ok(None)` when nothing arrived within `poll`: the read failed with
/// `WouldBlock`, `TimedOut` or `WriteZero` (the kinds a socket or a TLS stream reports for
/// an expired read timeout) before the first byte, so nothing was consumed and the stream
/// is intact. Returns `Ok(Some(payload))` for one whole frame.
///
/// # Errors
///
/// Every error means the connection is to be closed, because a frame may have been
/// half consumed:
///
/// - [`FramingError::Io`] with `UnexpectedEof`: the peer closed the connection between
///   frames (the clean close);
/// - [`FramingError::TruncatedFrame`]: the stream ended inside a frame;
/// - [`FramingError::FrameTooLarge`]: the prefix exceeds `max`;
/// - [`FramingError::Io`] with any other kind, including a timeout after the first byte
///   or an error of `set_timeout`.
pub fn poll_frame<R: Read>(
    reader: &mut R,
    max: u32,
    poll: Duration,
    rest: Duration,
    mut set_timeout: impl FnMut(Option<Duration>) -> io::Result<()>,
) -> Result<Option<Vec<u8>>, FramingError> {
    set_timeout(Some(poll))?;
    let mut prefix = [0u8; LEN_PREFIX_BYTES];
    let read = loop {
        match reader.read(&mut prefix) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
            Ok(n) => break n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if is_read_timeout(&e) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    };
    set_timeout(Some(rest))?;
    read_frame_continuing(reader, &prefix[..read], max).map(Some)
}

/// Refuses a length prefix above `max` before any payload is read.
fn check_prefix(len: u32, max: u32) -> Result<(), FramingError> {
    if len > max {
        return Err(FramingError::FrameTooLarge {
            len: u64::from(len),
            max,
        });
    }
    Ok(())
}

/// Whether `error` is what an expired read timeout looks like on a socket or a TLS stream.
///
/// That is `WouldBlock` or `TimedOut` (raw socket, by platform), or `WriteZero` (rustls reports
/// that when the socket read or write under one `Stream::read` call times out). The one
/// predicate every poll loop of the viewer and the worker uses to tell "nothing pending yet"
/// from a protocol error.
#[must_use]
pub fn is_read_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::WriteZero
    )
}

/// An `UnexpectedEof` from inside a frame (a TLS stream reports a close without
/// `close_notify` that way) is a truncated frame; any other error stays an I/O error.
fn truncated_if_unexpected_eof(error: io::Error) -> FramingError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        FramingError::TruncatedFrame
    } else {
        FramingError::Io(error)
    }
}

/// Reads the 4-byte length prefix, telling a clean close from a truncated one: EOF before
/// the first byte is `Io(UnexpectedEof)` (a close at a frame boundary), EOF after one to
/// three bytes is [`FramingError::TruncatedFrame`].
fn read_len_prefix<R: Read>(reader: &mut R) -> Result<u32, FramingError> {
    complete_len_prefix(reader, [0u8; LEN_PREFIX_BYTES], 0)
}

/// Finishes reading a length prefix whose first `filled` bytes are already in
/// `len_bytes`. A reader that ends, or fails with `UnexpectedEof`, after at least one byte
/// is a [`FramingError::TruncatedFrame`].
fn complete_len_prefix<R: Read>(
    reader: &mut R,
    mut len_bytes: [u8; LEN_PREFIX_BYTES],
    mut filled: usize,
) -> Result<u32, FramingError> {
    while filled < LEN_PREFIX_BYTES {
        match reader.read(&mut len_bytes[filled..]) {
            Ok(0) if filled == 0 => {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            Ok(0) => return Err(FramingError::TruncatedFrame),
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if filled > 0 => return Err(truncated_if_unexpected_eof(e)),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(u32::from_le_bytes(len_bytes))
}

/// Reads exactly `len` payload bytes, growing the buffer as bytes arrive.
///
/// A peer that declares a large length and then stops sending never makes this process
/// commit more than [`INITIAL_PAYLOAD_CAPACITY`] bytes up front: the buffer grows only with
/// data actually received. Once `1 / RESERVE_SHARE_DIVISOR` of the declared length (and at
/// least the initial capacity) has arrived, the rest is reserved in one step, so a large
/// frame is not copied by a chain of doublings.
fn read_payload<R: Read>(reader: &mut R, len: u32) -> Result<Vec<u8>, FramingError> {
    let mut payload = Vec::new();
    read_payload_into(reader, len, &mut payload)?;
    Ok(payload)
}

/// [`read_payload`] into a buffer the caller owns, so a caller that wipes the buffer on drop
/// also wipes a partial payload when the read fails.
fn read_payload_into<R: Read>(
    reader: &mut R,
    len: u32,
    payload: &mut Vec<u8>,
) -> Result<(), FramingError> {
    let wanted = len as usize;
    payload.reserve_exact(wanted.min(INITIAL_PAYLOAD_CAPACITY));
    let first = wanted.min((wanted / RESERVE_SHARE_DIVISOR).max(INITIAL_PAYLOAD_CAPACITY));
    let got = reader
        .by_ref()
        .take(first as u64)
        .read_to_end(payload)
        .map_err(truncated_if_unexpected_eof)?;
    if got != first {
        return Err(FramingError::TruncatedFrame);
    }
    if first < wanted {
        let rest = wanted - first;
        payload.reserve_exact(rest);
        let more = reader
            .by_ref()
            .take(rest as u64)
            .read_to_end(payload)
            .map_err(truncated_if_unexpected_eof)?;
        if more != rest {
            return Err(FramingError::TruncatedFrame);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// The one rule for the time of a payload: the base plus one second per started step.
    #[test]
    fn the_time_of_a_payload_grows_with_its_length() {
        for (len, secs) in [(0, 30), (1, 31), (262_144, 31), (262_145, 32), (2_621_440, 40)] {
            assert_eq!(payload_time_budget(len), Duration::from_secs(secs), "{len}");
        }
    }

    #[test]
    fn round_trips_a_single_frame() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"hello world").unwrap();
        let mut cursor = Cursor::new(buf);
        let payload = read_frame(&mut cursor).unwrap();
        assert_eq!(payload, b"hello world");
    }

    /// a payload that does not fit the 4-byte prefix is reported with its
    /// real length, not with `u32::MAX`; a length that fits is checked against the cap.
    #[test]
    fn frame_too_large_names_the_real_length_of_a_payload_beyond_the_prefix() {
        let Ok(beyond) = usize::try_from(u64::from(u32::MAX) + 5) else {
            writeln!(
                std::io::stderr(),
                "skipped: frame_too_large_names_the_real_length_of_a_payload_beyond_the_prefix: \
                 usize is narrower than 33 bits on this target"
            )
            .expect("write the reported skip");
            return;
        };
        let err = checked_frame_len(beyond, MAX_FRAME_LEN).unwrap_err();
        assert!(
            matches!(
                err,
                FramingError::FrameTooLarge { len, max }
                    if len == u64::from(u32::MAX) + 5 && max == MAX_FRAME_LEN
            ),
            "{err:?}"
        );
        let err = checked_frame_len(17, 16).unwrap_err();
        assert!(
            matches!(err, FramingError::FrameTooLarge { len: 17, max: 16 }),
            "{err:?}"
        );
        assert_eq!(checked_frame_len(16, 16).unwrap(), 16);
    }

    #[test]
    fn round_trips_an_empty_frame() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"").unwrap();
        let mut cursor = Cursor::new(buf);
        assert_eq!(read_frame(&mut cursor).unwrap(), Vec::<u8>::new());
    }

    /// `write_frame`'s length prefix is little-endian, exactly the payload's byte
    /// length -- pinned so a change to the prefix's endianness or width is caught here
    /// rather than only as a cross-version wire mismatch.
    #[test]
    fn write_frame_pins_the_little_endian_length_prefix() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"hello world").unwrap();
        assert_eq!(&buf[..4], &[11, 0, 0, 0]);
    }

    /// The boundary itself -- `len == max` must succeed (not just `len < max`).
    #[test]
    fn read_frame_bounded_accepts_a_frame_exactly_at_the_bound() {
        let max = 16u32;
        let payload = vec![b'x'; max as usize];
        let mut buf = Vec::new();
        write_frame(&mut buf, &payload).unwrap();
        let mut cursor = Cursor::new(buf);
        assert_eq!(read_frame_bounded(&mut cursor, max).unwrap(), payload);
    }

    /// The other side of the boundary -- `len == max + 1` must be refused (not
    /// just some length far past `max`, which `rejects_a_length_prefix_over_the_cap`
    /// already covers for `read_frame`'s own `MAX_FRAME_LEN`).
    #[test]
    fn read_frame_bounded_rejects_exactly_one_byte_over_the_bound() {
        let max = 16u32;
        let mut buf = Vec::new();
        // No payload bytes follow -- the bound check must reject this from the 4-byte
        // prefix alone, before any attempt to read `max + 1` bytes of payload.
        buf.extend_from_slice(&(max + 1).to_le_bytes());
        let mut cursor = Cursor::new(buf);
        let err = read_frame_bounded(&mut cursor, max).unwrap_err();
        assert!(
            matches!(err, FramingError::FrameTooLarge { len, max: m } if len == u64::from(max) + 1 && m == max),
            "{err:?}"
        );
    }

    /// the writer's refusal names the payload's real length, also for a payload
    /// that does not fit the 4-byte prefix (no `u32::MAX` stand-in); a length one over the cap
    /// is named exactly too, and a length at the cap is accepted.
    #[test]
    fn frame_too_large_names_the_real_payload_length() {
        let over_cap = MAX_FRAME_LEN as usize + 1;
        let err = checked_frame_len(over_cap, MAX_FRAME_LEN).unwrap_err();
        assert!(
            matches!(err, FramingError::FrameTooLarge { len, max }
                if len == u64::from(MAX_FRAME_LEN) + 1 && max == MAX_FRAME_LEN),
            "{err:?}"
        );
        assert_eq!(
            checked_frame_len(MAX_FRAME_LEN as usize, MAX_FRAME_LEN).unwrap(),
            MAX_FRAME_LEN
        );
        let beyond_prefix = u64::from(u32::MAX) + 1;
        match usize::try_from(beyond_prefix) {
            Ok(payload_len) => {
                let err = checked_frame_len(payload_len, MAX_FRAME_LEN).unwrap_err();
                assert!(
                    matches!(err, FramingError::FrameTooLarge { len, .. } if len == beyond_prefix),
                    "{err:?}"
                );
            }
            Err(_) => writeln!(
                std::io::stderr(),
                "skipped: frame_too_large_names_the_real_payload_length: \
                 a 32-bit usize cannot hold 2^32"
            )
            .expect("write the reported skip"),
        }
    }

    #[test]
    fn reads_several_frames_back_to_back() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"first").unwrap();
        write_frame(&mut buf, b"second-longer").unwrap();
        write_frame(&mut buf, b"3").unwrap();

        let mut cursor = Cursor::new(buf);
        assert_eq!(read_frame(&mut cursor).unwrap(), b"first");
        assert_eq!(read_frame(&mut cursor).unwrap(), b"second-longer");
        assert_eq!(read_frame(&mut cursor).unwrap(), b"3");
    }

    #[test]
    fn errors_on_truncated_length_prefix() {
        let mut cursor = Cursor::new(vec![0u8, 1]); // only 2 of the 4 length bytes
        assert!(matches!(
            read_frame(&mut cursor),
            Err(FramingError::TruncatedFrame)
        ));
    }

    /// EOF before the first byte of a prefix is a clean close at a frame boundary,
    /// reported as `Io(UnexpectedEof)` -- distinct from a truncated frame.
    /// so a reader that takes `Io(UnexpectedEof)` as a clean end is right exactly
    /// there, because the framing reports the same close inside a frame as `TruncatedFrame`.
    #[test]
    fn eof_at_a_frame_boundary_is_a_clean_close() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"only").unwrap();
        let mut cursor = Cursor::new(buf);
        assert_eq!(read_frame(&mut cursor).unwrap(), b"only");
        let err = read_frame(&mut cursor).unwrap_err();
        assert!(
            matches!(&err, FramingError::Io(e) if e.kind() == io::ErrorKind::UnexpectedEof),
            "{err:?}"
        );
    }

    /// A caller that consumed the first prefix byte itself finishes the frame with
    /// `read_frame_continuing`, bound and truncation rules included.
    #[test]
    fn read_frame_continuing_finishes_a_frame_started_by_the_caller() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"rest of it").unwrap();
        let first = buf[0];
        let mut cursor = Cursor::new(buf[1..].to_vec());
        assert_eq!(
            read_frame_continuing(&mut cursor, &[first], 64).unwrap(),
            b"rest of it"
        );

        let mut oversized = Cursor::new(vec![0, 0, 0]);
        assert!(matches!(
            read_frame_continuing(&mut oversized, &[0x10], 8),
            Err(FramingError::FrameTooLarge { len: 16, max: 8 })
        ));

        let mut truncated = Cursor::new(Vec::new());
        assert!(matches!(
            read_frame_continuing(&mut truncated, &[1], 64),
            Err(FramingError::TruncatedFrame)
        ));
    }

    #[test]
    fn skip_frame_bounded_drops_the_payload_and_keeps_the_stream_in_sync() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"skip me").unwrap();
        write_frame(&mut buf, b"keep me").unwrap();
        let mut cursor = Cursor::new(buf);
        assert_eq!(skip_frame_bounded(&mut cursor, 64).unwrap(), 7);
        assert_eq!(read_frame(&mut cursor).unwrap(), b"keep me");

        let mut big = Vec::new();
        write_frame(&mut big, &[0u8; 32]).unwrap();
        assert!(matches!(
            skip_frame_bounded(&mut Cursor::new(big), 8),
            Err(FramingError::FrameTooLarge { len: 32, max: 8 })
        ));

        let mut short = Vec::new();
        write_frame(&mut short, &[0u8; 32]).unwrap();
        short.truncate(10);
        assert!(matches!(
            skip_frame_bounded(&mut Cursor::new(short), 64),
            Err(FramingError::TruncatedFrame)
        ));
    }

    #[test]
    fn errors_on_truncated_payload() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"0123456789").unwrap();
        buf.truncate(buf.len() - 3); // chop the last 3 payload bytes off
        let mut cursor = Cursor::new(buf);
        assert!(matches!(
            read_frame(&mut cursor),
            Err(FramingError::TruncatedFrame)
        ));
    }

    #[test]
    fn rejects_a_length_prefix_over_the_cap() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&(MAX_FRAME_LEN + 1).to_le_bytes());
        let mut cursor = Cursor::new(buf);
        assert!(matches!(
            read_frame(&mut cursor),
            Err(FramingError::FrameTooLarge { .. })
        ));
    }

    /// A hostile length prefix declaring far more than `max` must be
    /// rejected from the 4-byte prefix alone, before `read_frame_bounded` reserves any
    /// payload buffer -- proven here by a reader whose payload doesn't actually contain
    /// `0x1FFF_FFFF` bytes at all; a read of the payload would hit EOF and report a
    /// truncated frame instead of `FrameTooLarge`.
    #[test]
    fn read_frame_bounded_rejects_an_oversized_prefix_without_allocating() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x1FFF_FFFFu32.to_le_bytes());
        // Deliberately no payload bytes follow -- if the length prefix were honored
        // before the bound check, the payload read would hit EOF instead of
        // `read_frame_bounded` reporting `FrameTooLarge` immediately.
        let mut cursor = Cursor::new(buf);
        let err = read_frame_bounded(&mut cursor, 4096).unwrap_err();
        assert!(
            matches!(
                err,
                FramingError::FrameTooLarge {
                    len: 0x1FFF_FFFF,
                    max: 4096
                }
            ),
            "{err:?}"
        );
    }

    /// A reader that records the largest buffer any `read` call was offered, then hits
    /// EOF once its data is exhausted.
    struct BufferProbe {
        data: Vec<u8>,
        pos: usize,
        largest_offer: usize,
    }

    impl Read for BufferProbe {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.largest_offer = self.largest_offer.max(buf.len());
            let n = (self.data.len() - self.pos).min(buf.len());
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    /// A length prefix at the cap followed by EOF fails as a truncated frame without the
    /// reader ever being offered more than a small buffer: the payload buffer grows with
    /// the bytes that actually arrive.
    #[test]
    fn a_lying_length_prefix_followed_by_eof_does_not_commit_the_declared_size() {
        let mut probe = BufferProbe {
            data: MAX_FRAME_LEN.to_le_bytes().to_vec(),
            pos: 0,
            largest_offer: 0,
        };
        let err = read_frame(&mut probe).unwrap_err();
        assert!(matches!(err, FramingError::TruncatedFrame), "{err:?}");
        assert!(
            probe.largest_offer <= 2 * INITIAL_PAYLOAD_CAPACITY,
            "reader was offered a {} byte buffer",
            probe.largest_offer
        );
    }

    /// A large frame whose bytes do arrive still round-trips through the incremental
    /// read.
    #[test]
    fn a_frame_larger_than_the_initial_capacity_round_trips() {
        let payload: Vec<u8> = (0..(INITIAL_PAYLOAD_CAPACITY * 2 + 123))
            .map(|i| u8::try_from(i % 251).unwrap())
            .collect();
        let mut buf = Vec::new();
        write_frame(&mut buf, &payload).unwrap();
        let mut cursor = Cursor::new(buf);
        assert_eq!(read_frame(&mut cursor).unwrap(), payload);
    }

    #[test]
    fn read_frame_bounded_accepts_a_frame_within_the_bound() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"small enough").unwrap();
        let mut cursor = Cursor::new(buf);
        assert_eq!(
            read_frame_bounded(&mut cursor, 4096).unwrap(),
            b"small enough"
        );
    }
}

#[cfg(test)]
mod read_tests;
