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
use zeroize::{Zeroize, Zeroizing};

/// Errors from sending or receiving any message on the wire.
#[derive(Debug)]
#[non_exhaustive]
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
    /// A message decoded, but a text, list or file in it is over the limit its family sets
    /// (for a library reply, see [`crate::library::LibraryResponse::validate`]). Carries the
    /// sentence naming the limit.
    LimitExceeded(String),
    /// A single reply carried the tag of another reply family than the one the caller waits for
    /// (see [`super::single_reply`]): the connection is out of sync.
    WrongReplyFamily {
        expected: super::single_reply::ReplyTag,
        got: super::single_reply::ReplyTag,
    },
    /// A stream event other than a capability change or a pong arrived where a single reply was
    /// expected (see [`super::single_reply`]): the connection is out of sync. `variant` names
    /// the event.
    StrayStreamEvent {
        variant: &'static str,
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
            Self::LimitExceeded(message) => write!(f, "{message}"),
            Self::WrongReplyFamily { expected, got } => write!(
                f,
                "expected a {expected:?} reply but the frame is a {got:?} reply: the connection is out of sync"
            ),
            Self::StrayStreamEvent { variant } => write!(
                f,
                "a {variant} stream event arrived where a single reply was expected: the connection is out of sync"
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
            | Self::TrailingBytes { .. }
            | Self::WrongReplyFamily { .. }
            | Self::StrayStreamEvent { .. }
            | Self::LimitExceeded(_) => None,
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

/// [`write_message`] for a message that carries a secret.
///
/// The encoding is made in one buffer of
/// `capacity` bytes that is wiped as soon as the frame is written (and also when the write
/// fails). The bytes on the wire are those of [`write_message`]; the framing layer wipes its own
/// copy.
///
/// `capacity` bounds the encoded size, so no growing buffer leaves an unwiped copy behind.
///
/// # Errors
///
/// [`NetError::Postcard`] if `msg` does not fit in `capacity` bytes or fails to serialize, and
/// [`NetError::Framing`] if writing the frame fails.
pub fn write_message_zeroizing<W: std::io::Write, T: Serialize + ?Sized>(
    writer: &mut W,
    msg: &T,
    capacity: usize,
) -> Result<(), NetError> {
    let mut buffer = Zeroizing::new(vec![0u8; capacity]);
    let used = postcard::to_slice(msg, &mut buffer[..])?.len();
    let written = framing::write_frame(writer, &buffer[..used]);
    wipe_encode_buffer(&mut buffer, used);
    written?;
    Ok(())
}

/// Overwrites the whole encode buffer now, rather than at the end of the caller's scope.
fn wipe_encode_buffer(buffer: &mut Zeroizing<Vec<u8>>, used: usize) {
    buffer.as_mut_slice().zeroize();
    #[cfg(test)]
    wipe_seam::record(used, buffer.iter().all(|byte| *byte == 0));
    #[cfg(not(test))]
    let _ = used;
}

/// What the last [`write_message_zeroizing`] on this thread wiped, for the tests.
///
/// That is how many bytes
/// the encoding used, and whether the whole buffer read zero afterwards.
#[cfg(test)]
pub mod wipe_seam {
    use std::cell::Cell;

    thread_local! {
        static LAST: Cell<Option<(usize, bool)>> = const { Cell::new(None) };
    }

    pub(super) fn record(used: usize, all_zero: bool) {
        LAST.with(|last| last.set(Some((used, all_zero))));
    }

    /// Takes the last record (`None` when no wipe ran since the previous call).
    pub fn take() -> Option<(usize, bool)> {
        LAST.with(Cell::take)
    }
}

/// How much encoded output [`write_message_streamed`] gathers before it writes it out: the
/// largest single write of a streamed reply.
pub const STREAM_CHUNK: usize = 32 * 1024;

/// A `postcard` output that goes straight to a writer in [`STREAM_CHUNK`]-sized writes. The
/// first I/O error is kept in `error` (the encoder can only be told "stop").
struct WriterSink<'a, W: std::io::Write> {
    out: std::io::BufWriter<&'a mut W>,
    error: &'a mut Option<std::io::Error>,
}

impl<W: std::io::Write> WriterSink<'_, W> {
    fn keep(&mut self, result: std::io::Result<()>) -> postcard::Result<()> {
        result.map_err(|error| {
            *self.error = Some(error);
            postcard::Error::SerializeBufferFull
        })
    }
}

impl<W: std::io::Write> postcard::ser_flavors::Flavor for WriterSink<'_, W> {
    type Output = ();

    fn try_push(&mut self, data: u8) -> postcard::Result<()> {
        let result = std::io::Write::write_all(&mut self.out, &[data]);
        self.keep(result)
    }

    fn try_extend(&mut self, data: &[u8]) -> postcard::Result<()> {
        let result = std::io::Write::write_all(&mut self.out, data);
        self.keep(result)
    }

    fn finalize(mut self) -> postcard::Result<()> {
        let result = std::io::Write::flush(&mut self.out);
        self.keep(result)
    }
}

/// [`write_message`] without the whole encoding held in memory: the frame's length is measured
/// first, then the message is encoded straight into `writer` in [`STREAM_CHUNK`]-sized writes.
///
/// For a message that carries a large file (a library reply): `write_message` holds the file in
/// the message AND its encoding, this one only the message. The bytes on the wire are the same
/// as `write_message`'s, so this is no protocol change.
///
/// # Errors
///
/// As [`write_message`]; a failed write part-way leaves a partial frame on the wire, as a failed
/// `write_message` does.
pub fn write_message_streamed<W: std::io::Write, T: Serialize>(
    writer: &mut W,
    msg: &T,
) -> Result<(), NetError> {
    let len = postcard::experimental::serialized_size(msg)?;
    let len = framing::checked_frame_len(len, framing::MAX_FRAME_LEN)?;
    writer
        .write_all(&len.to_le_bytes())
        .map_err(FramingError::from)?;
    let mut error = None;
    let sink = WriterSink {
        out: std::io::BufWriter::with_capacity(STREAM_CHUNK, writer),
        error: &mut error,
    };
    postcard::serialize_with_flavor(msg, sink)
        .map_err(|encode| error.map_or_else(|| encode.into(), |io| FramingError::Io(io).into()))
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
    framing::checked_frame_len(bytes.len(), framing::MAX_CONTROL_FRAME_LEN)?;
    #[cfg(test)]
    control_seam::record();
    framing::write_frame(writer, bytes)?;
    Ok(())
}

/// How many frames the control writer has been asked to write on this thread, for the tests: the
/// control writer's frames carry the same bytes as the plain writer's for a small message, so
/// the count is what shows a caller went through the bounded path.
#[cfg(test)]
pub mod control_seam {
    use std::cell::Cell;

    thread_local! {
        static FRAMES: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn record() {
        FRAMES.with(|frames| frames.set(frames.get() + 1));
    }

    /// The number of control frames written on this thread so far.
    pub fn count() -> usize {
        FRAMES.with(Cell::get)
    }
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

/// [`read_message_bounded`] for a frame that carries a secret.
///
/// The frame's buffer is wiped when
/// decoding is done, and also when the read or the decode fails. Read into one allocation (see
/// [`framing::read_frame_bounded_zeroizing`]).
///
/// # Errors
///
/// As [`read_message_bounded`].
pub fn read_message_bounded_zeroizing<R: std::io::Read, T: DeserializeOwned>(
    reader: &mut R,
    max: u32,
) -> Result<T, NetError> {
    let frame = framing::read_frame_bounded_zeroizing(reader, max)?;
    decode_exact(&frame)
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

/// The error a server writes to a peer whose control frame was refused for its length, before it
/// closes the connection: `VALIDATION_FAILED` naming the size the frame claimed and the limit.
///
/// `None` for every other framing error (those have nothing to tell the peer). The frame's bytes
/// were never read, so the connection cannot go on after this reply.
#[must_use]
pub fn control_frame_refusal(error: &FramingError) -> Option<super::stream::ErrorMsg> {
    let FramingError::FrameTooLarge { len, max } = error else {
        return None;
    };
    Some(super::stream::ErrorMsg {
        code: super::error_codes::VALIDATION_FAILED,
        message: format!(
            "the request is {len} bytes, over the {max}-byte limit of one control message; \
             split it, for example send fewer batch items per request"
        ),
        request_id: None,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        super::{PROTOCOL_VERSION, StreamEvent, hello::Hello},
        *,
    };
    use crate::library::{LibraryRequest, LibraryResponse};

    /// a coordinator writes `CAPABILITY_CHANGED` between requests on the connection that also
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

    /// A writer that keeps the bytes and the size of its largest single write.
    #[derive(Default)]
    struct CountingWriter {
        bytes: Vec<u8>,
        largest_write: usize,
    }

    impl std::io::Write for CountingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.largest_write = self.largest_write.max(buf.len());
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A file reply is written without its whole encoding held beside it, and the wire
    /// bytes are those of `write_message` (no protocol change). Fails if the streamed writer
    /// goes back to encoding the whole message first (its one big write is the whole file).
    #[test]
    fn a_file_reply_is_streamed_in_chunks_with_the_bytes_write_message_gives() {
        let reply = LibraryResponse::Attachment {
            name: "stone.psdd".to_owned(),
            content: (0..200_000_u32)
                .map(|n| u8::try_from(n % 251).unwrap())
                .collect(),
        };
        let mut whole = Vec::new();
        write_message(&mut whole, &reply).unwrap();
        let mut streamed = CountingWriter::default();
        write_message_streamed(&mut streamed, &reply).unwrap();

        assert_eq!(streamed.bytes, whole, "the same bytes on the wire");
        assert!(
            streamed.largest_write <= STREAM_CHUNK,
            "no write carried more than a chunk, got {}",
            streamed.largest_write
        );
        assert!(whole.len() > 4 * STREAM_CHUNK);
        let back: LibraryResponse =
            read_message(&mut std::io::Cursor::new(streamed.bytes)).unwrap();
        assert!(
            matches!(back, LibraryResponse::Attachment { content, .. } if content.len() == 200_000)
        );
    }

    /// A failing writer ends the streamed write with the I/O error, not an encoder error.
    #[test]
    fn a_failed_write_of_a_streamed_reply_is_reported_as_the_io_error() {
        struct Broken;
        impl std::io::Write for Broken {
            fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("the peer is gone"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let reply = LibraryResponse::Attachment {
            name: "x".to_owned(),
            content: vec![1; 100_000],
        };
        let error = write_message_streamed(&mut Broken, &reply).unwrap_err();
        assert!(
            matches!(error, NetError::Framing(FramingError::Io(_))),
            "{error:?}"
        );
    }

    /// no reader drops bytes after the decoded value (a field appended without a
    /// version bump must fail, not be ignored).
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

    /// the write side refuses what every control reader would refuse (above 1 MiB).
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

    /// a frame over the control bound is answered with an error that names the claimed size
    /// and the limit; at the limit there is nothing to answer, and other framing errors carry no
    /// reply.
    #[test]
    fn a_control_frame_one_over_the_limit_is_answered_with_an_error_naming_the_limit() {
        let max = framing::MAX_CONTROL_FRAME_LEN;
        let mut wire = Vec::new();
        wire.extend_from_slice(&(max + 1).to_le_bytes());
        let error = read_control_message::<_, Hello>(&mut wire.as_slice()).unwrap_err();
        let framing_error = match error {
            NetError::Framing(inner) => inner,
            other => panic!("a framing error, got {other:?}"),
        };
        let refusal = control_frame_refusal(&framing_error).expect("a reply to the peer");
        assert_eq!(
            refusal.code,
            crate::messages::error_codes::VALIDATION_FAILED
        );
        assert_eq!(refusal.request_id, None);
        assert!(
            refusal.message.contains(&(max + 1).to_string()),
            "{}",
            refusal.message
        );
        assert!(
            refusal.message.contains(&max.to_string()),
            "{}",
            refusal.message
        );

        assert!(control_frame_refusal(&FramingError::TruncatedFrame).is_none());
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

    // Would fail if the zeroizing reader changed what is decoded, its bound, or the refusal of
    // bytes after the value.
    #[test]
    fn the_zeroizing_reader_decodes_bounds_and_refuses_trailing_bytes_like_the_plain_one() {
        let hello = Hello::viewer(PROTOCOL_VERSION, [1; 8], [2; 8]);
        let mut buf = Vec::new();
        write_message(&mut buf, &hello).unwrap();

        let decoded: Hello =
            read_message_bounded_zeroizing(&mut std::io::Cursor::new(buf.clone()), 4096).unwrap();
        assert_eq!(decoded, hello);

        let err = read_message_bounded_zeroizing::<_, Hello>(&mut std::io::Cursor::new(buf), 2)
            .unwrap_err();
        assert!(matches!(
            err,
            NetError::Framing(FramingError::FrameTooLarge { max: 2, .. })
        ));

        let mut wire = Vec::new();
        write_message(&mut wire, &StreamEvent::CapabilityChanged { render: None }).unwrap();
        let err = read_message_bounded_zeroizing::<_, LibraryResponse>(
            &mut std::io::Cursor::new(wire),
            4096,
        )
        .unwrap_err();
        assert!(
            matches!(err, NetError::TrailingBytes { extra: 1 }),
            "{err:?}"
        );
    }

    // Would fail if the zeroizing writer changed the bytes on the wire, grew past its capacity
    // instead of refusing, or left its buffer unwiped when the write failed.
    #[test]
    fn the_zeroizing_writer_gives_the_plain_bytes_refuses_overflow_and_wipes_after_a_failed_write()
    {
        struct Broken;
        impl std::io::Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("broken"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let hello = Hello::viewer(PROTOCOL_VERSION, [1; 8], [2; 8]);
        let mut plain = Vec::new();
        write_message(&mut plain, &hello).unwrap();

        wipe_seam::take();
        let mut wiped = Vec::new();
        write_message_zeroizing(&mut wiped, &hello, 4096).unwrap();
        assert_eq!(wiped, plain);
        assert_eq!(wipe_seam::take(), Some((plain.len() - 4, true)));

        let err = write_message_zeroizing(&mut Vec::new(), &hello, 2).unwrap_err();
        assert!(matches!(err, NetError::Postcard(_)), "{err:?}");
        assert_eq!(
            wipe_seam::take(),
            None,
            "nothing was encoded, nothing to wipe"
        );

        let err = write_message_zeroizing(&mut Broken, &hello, 4096).unwrap_err();
        assert!(matches!(err, NetError::Framing(_)), "{err:?}");
        assert_eq!(wipe_seam::take(), Some((plain.len() - 4, true)));
    }
}
