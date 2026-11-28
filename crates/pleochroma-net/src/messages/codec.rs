//! The generic framed-message codec every other `messages` submodule builds on:
//! [`NetError`], [`write_message`], [`read_message`].
//!
//! These three items are the part every other submodule (`hello`, `render`, `stream`)
//! depends on; none of them depends on another submodule.
//!
//! # A frame holds exactly one message
//!
//! Every reader here refuses a frame with bytes after the decoded value
//! ([`NetError::TrailingBytes`]). `postcard` is not self-describing, and its `from_bytes` stops
//! after the value: a frame of another message family whose first bytes happen to decode as the
//! expected type would otherwise pass as that type. (A `StreamEvent::CapabilityChanged` sent
//! between requests starts with variant index 8, and index 8 of `LibraryResponse` is a unit
//! variant.) Refused, such a frame is a connection error and the caller reconnects, instead of
//! reading every later reply one request late.
//!
//! The handshake is the one place with bytes after a value, the capability marker of
//! `super::zoning`. It does not use these readers: a server decodes `HELLO` with
//! `crate::handshake::read_hello`, a client decodes `WELCOME` in `crate::client::handshake`.

use crate::framing::{self, FramingError};
use serde::{Serialize, de::DeserializeOwned};

/// Errors from sending or receiving any message on the wire.
#[derive(Debug)]
pub enum NetError {
    Framing(FramingError),
    Postcard(postcard::Error),
    /// A `FRAME` message's [`super::stream::FrameHeader::payload_len`] didn't match the
    /// number of bytes actually read for the raw radiance frame that followed it.
    FramePayloadLenMismatch {
        declared: u32,
        actual: usize,
    },
    /// A payload-carrying `StreamEvent` was handed no payload, or another variant was
    /// handed one; writing it would desynchronise the stream.
    PayloadPresenceMismatch,
    /// A frame decoded as the expected message and `extra` bytes were left over: it is not
    /// that message (see the module docs).
    TrailingBytes {
        extra: usize,
    },
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Framing(e) => write!(f, "{e}"),
            Self::Postcard(e) => write!(f, "postcard error: {e}"),
            Self::FramePayloadLenMismatch { declared, actual } => {
                write!(
                    f,
                    "FRAME header declared payload_len={declared} but the payload frame carried {actual} bytes"
                )
            }
            Self::PayloadPresenceMismatch => write!(
                f,
                "a payload-carrying stream event needs a payload and every other variant must not have one"
            ),
            Self::TrailingBytes { extra } => write!(
                f,
                "the frame holds {extra} more bytes than the expected message: it is another kind of message"
            ),
        }
    }
}

impl std::error::Error for NetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Framing(e) => Some(e),
            Self::Postcard(e) => Some(e),
            Self::FramePayloadLenMismatch { .. }
            | Self::PayloadPresenceMismatch
            | Self::TrailingBytes { .. } => None,
        }
    }
}

impl From<FramingError> for NetError {
    fn from(e: FramingError) -> Self {
        Self::Framing(e)
    }
}

impl From<postcard::Error> for NetError {
    fn from(e: postcard::Error) -> Self {
        Self::Postcard(e)
    }
}

/// Encodes `msg` with `postcard` and writes it as one length-prefixed frame.
///
/// Works for any `Serialize` message that isn't a payload-carrying stream event (see
/// [`super::stream::write_stream_event`] for those).
///
/// # Errors
///
/// Returns [`NetError::Postcard`] if `msg` fails to serialize, or
/// [`NetError::Framing`] if writing the resulting frame fails.
pub fn write_message<W: std::io::Write, T: Serialize>(
    writer: &mut W,
    msg: &T,
) -> Result<(), NetError> {
    let bytes = postcard::to_allocvec(msg)?;
    framing::write_frame(writer, &bytes)?;
    Ok(())
}

/// Encodes `msg` with `postcard` and writes it as one length-prefixed frame, refusing a
/// message longer than [`framing::MAX_CONTROL_FRAME_LEN`] before anything is written.
///
/// The write-side twin of [`read_control_message`]: every control reader refuses a frame
/// above that bound, so a message that cannot be read back is not sent (it would cost the
/// connection at the receiver).
///
/// # Errors
///
/// Returns [`NetError::Postcard`] if `msg` fails to serialize, and
/// [`NetError::Framing`] with [`FramingError::FrameTooLarge`] if the encoding is longer than
/// the control bound, or if writing the frame fails.
pub fn write_control_message<W: std::io::Write, T: Serialize>(
    writer: &mut W,
    msg: &T,
) -> Result<(), NetError> {
    let bytes = postcard::to_allocvec(msg)?;
    write_control_frame(writer, &bytes)
}

/// Writes already-encoded `bytes` as one length-prefixed frame, refusing more than
/// [`framing::MAX_CONTROL_FRAME_LEN`] before anything is written.
///
/// For a writer that builds the encoding itself (see [`write_control_message`] for the rest).
///
/// # Errors
///
/// [`NetError::Framing`] with [`FramingError::FrameTooLarge`] above the bound, or if writing
/// the frame fails.
pub fn write_control_frame<W: std::io::Write>(
    writer: &mut W,
    bytes: &[u8],
) -> Result<(), NetError> {
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    if len > framing::MAX_CONTROL_FRAME_LEN {
        return Err(FramingError::FrameTooLarge {
            len,
            max: framing::MAX_CONTROL_FRAME_LEN,
        }
        .into());
    }
    framing::write_frame(writer, bytes)?;
    Ok(())
}

/// Decodes `bytes` as exactly one `T`: every byte must belong to the value (see the module
/// docs).
fn decode_exact<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, NetError> {
    let (msg, rest) = postcard::take_from_bytes::<T>(bytes)?;
    if rest.is_empty() {
        Ok(msg)
    } else {
        Err(NetError::TrailingBytes { extra: rest.len() })
    }
}

/// Reads one length-prefixed frame and `postcard`-decodes it as `T`. The inverse of
/// [`write_message`].
///
/// # Errors
///
/// Returns [`NetError::Framing`] if reading the frame fails, [`NetError::Postcard`]
/// if the frame's bytes don't decode as `T`, or [`NetError::TrailingBytes`] if bytes follow
/// the decoded value.
pub fn read_message<R: std::io::Read, T: DeserializeOwned>(reader: &mut R) -> Result<T, NetError> {
    let bytes = framing::read_frame(reader)?;
    decode_exact(&bytes)
}

/// Reads one length-prefixed frame and `postcard`-decodes it as `T`, exactly like
/// [`read_message`], but bounded.
///
/// Uses [`framing::read_frame_bounded`] instead of [`framing::read_frame`] -- rejecting
/// a length prefix over `max` before allocating anything for the payload. See
/// [`framing::read_frame_bounded`]'s doc comment for why an unauthenticated listener
/// wants this instead of [`framing::MAX_FRAME_LEN`]'s generic cap.
///
/// # Errors
///
/// Returns [`NetError::Framing`] if reading the frame fails (including exceeding
/// `max`), [`NetError::Postcard`] if the frame's bytes don't decode as `T`, or
/// [`NetError::TrailingBytes`] if bytes follow the decoded value.
pub fn read_message_bounded<R: std::io::Read, T: DeserializeOwned>(
    reader: &mut R,
    max: u32,
) -> Result<T, NetError> {
    let bytes = framing::read_frame_bounded(reader, max)?;
    decode_exact(&bytes)
}

/// Reads one control message bounded by [`framing::MAX_CONTROL_FRAME_LEN`].
///
/// A control message is a `ClientMessage`, `StreamEvent` header, handshake or enrollment
/// message. Every such message is far smaller; only the raw payload frames that follow a
/// header are large, and those carry their own bounds.
///
/// # Errors
///
/// As [`read_message_bounded`].
pub fn read_control_message<R: std::io::Read, T: DeserializeOwned>(
    reader: &mut R,
) -> Result<T, NetError> {
    read_message_bounded(reader, framing::MAX_CONTROL_FRAME_LEN)
}

/// Decodes the bytes of a control frame a caller read itself (for example with
/// [`framing::read_frame_continuing`]) as `T`.
///
/// # Errors
///
/// [`NetError::Postcard`] if the bytes don't decode as `T`, [`NetError::TrailingBytes`] if
/// bytes follow the decoded value.
pub fn decode_control_frame<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, NetError> {
    decode_exact(bytes)
}

#[cfg(test)]
mod tests {
    use super::{
        super::{PROTOCOL_VERSION, StreamEvent, hello::Hello},
        *,
    };
    use crate::library::{LibraryRequest, LibraryResponse};

    /// A coordinator writes `CAPABILITY_CHANGED` between requests on the connection that also
    /// answers library requests. Both it and `LibraryResponse::DesignSourceNotAvailable` are
    /// variant 8 of their family, so a lenient decode read the notice as that reply and left
    /// the true reply queued for the next request.
    #[test]
    fn a_stream_event_is_not_read_as_a_library_reply() {
        let mut wire = Vec::new();
        write_message(&mut wire, &StreamEvent::CapabilityChanged { render: None }).unwrap();
        write_message(&mut wire, &LibraryResponse::NotFound).unwrap();

        let mut reader = std::io::Cursor::new(wire);
        let first = read_message::<_, LibraryResponse>(&mut reader);
        assert!(
            matches!(first, Err(NetError::TrailingBytes { extra: 1 })),
            "the notice must not pass as a reply, got {first:?}"
        );
    }

    #[test]
    fn every_reader_refuses_bytes_after_the_message() {
        let mut body = postcard::to_allocvec(&LibraryRequest::FilterOptions).unwrap();
        body.push(0);
        let mut wire = Vec::new();
        framing::write_frame(&mut wire, &body).unwrap();

        let trailing = |result: Result<LibraryRequest, NetError>| {
            matches!(result, Err(NetError::TrailingBytes { extra: 1 }))
        };
        assert!(trailing(read_message(&mut wire.as_slice())));
        assert!(trailing(read_message_bounded(&mut wire.as_slice(), 4096)));
        assert!(trailing(read_control_message(&mut wire.as_slice())));
        assert!(trailing(decode_control_frame(&body)));
    }

    #[test]
    fn write_control_message_refuses_a_message_a_control_reader_would_refuse() {
        // A `String` encodes as a varint length and the bytes: one byte over the bound.
        let too_long = "x".repeat(framing::MAX_CONTROL_FRAME_LEN as usize);
        let mut wire = Vec::new();
        let err = write_control_message(&mut wire, &too_long).unwrap_err();
        assert!(
            matches!(
                err,
                NetError::Framing(FramingError::FrameTooLarge { max, .. })
                    if max == framing::MAX_CONTROL_FRAME_LEN
            ),
            "{err:?}"
        );
        assert!(wire.is_empty(), "nothing is written before the refusal");

        let fits = "x".repeat(1000);
        write_control_message(&mut wire, &fits).unwrap();
        let back: String = read_control_message(&mut wire.as_slice()).unwrap();
        assert_eq!(back, fits);
    }

    #[test]
    fn a_net_error_names_its_cause() {
        use std::error::Error as _;
        let err = NetError::from(FramingError::FrameTooLarge { len: 9, max: 8 });
        assert!(err.source().is_some());
        assert!(NetError::TrailingBytes { extra: 1 }.source().is_none());
    }

    #[test]
    fn read_control_message_refuses_a_frame_over_one_mebibyte() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&(framing::MAX_CONTROL_FRAME_LEN + 1).to_le_bytes());
        let mut reader = std::io::Cursor::new(buf);
        let err = read_control_message::<_, Hello>(&mut reader).unwrap_err();
        assert!(matches!(
            err,
            NetError::Framing(FramingError::FrameTooLarge { .. })
        ));
    }

    /// A `Read` that only ever hands back 2 bytes per call, regardless of the caller's
    /// buffer size -- forces `read_message` to exercise `read_exact`'s partial-read
    /// loop rather than getting everything in one call.
    struct Dribble {
        data: Vec<u8>,
        pos: usize,
    }

    impl std::io::Read for Dribble {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let n = (self.data.len() - self.pos).min(2).min(out.len());
            out[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn messages_split_across_a_dribbling_reader_still_decode() {
        let hello = Hello::viewer(PROTOCOL_VERSION, [7; 8], [9; 8]);
        let mut buf = Vec::new();
        write_message(&mut buf, &hello).unwrap();

        let mut reader = Dribble { data: buf, pos: 0 };
        let decoded: Hello = read_message(&mut reader).unwrap();
        assert_eq!(decoded, hello);
    }

    #[test]
    fn read_message_bounded_decodes_a_message_within_the_bound() {
        let hello = Hello::viewer(PROTOCOL_VERSION, [1; 8], [2; 8]);
        let mut buf = Vec::new();
        write_message(&mut buf, &hello).unwrap();

        let mut reader = std::io::Cursor::new(buf);
        let decoded: Hello = read_message_bounded(&mut reader, 4096).unwrap();
        assert_eq!(decoded, hello);
    }

    #[test]
    fn read_message_bounded_rejects_a_frame_over_the_bound() {
        let hello = Hello::viewer(PROTOCOL_VERSION, [1; 8], [2; 8]);
        let mut buf = Vec::new();
        write_message(&mut buf, &hello).unwrap();

        let mut reader = std::io::Cursor::new(buf);
        let err = read_message_bounded::<_, Hello>(&mut reader, 2).unwrap_err();
        assert!(matches!(
            err,
            NetError::Framing(crate::framing::FramingError::FrameTooLarge { max: 2, .. })
        ));
    }
}
