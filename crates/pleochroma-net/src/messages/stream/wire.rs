//! Read/write helpers for [`super::types::StreamEvent`] and its payload-carrying variants.
//!
//! A `postcard`-encoded header frame plus, for `Frame`, `Preview`, `DisplayFrame`,
//! `FinalImage`, `BatchItemDone`, `LivePass` and `BeamTiles`, a second raw payload frame --
//! see the parent module docs for why the payload never goes through `postcard`.

use super::types::StreamEvent;
use crate::{
    framing::{self, FramingError},
    messages::codec::NetError,
};

/// Writes one [`StreamEvent`] reply.
///
/// `payload` must be `Some` exactly for the payload-carrying variants
/// ([`StreamEvent::payload_len`] is `Some`: `Frame`, `Preview`, `DisplayFrame`,
/// `FinalImage`, `BatchItemDone`, `LivePass`, `BeamTiles` -- the bytes the header
/// describes, as encoded) and `None` for every other variant, and its length must be the
/// header's `payload_len` -- a mismatch would silently corrupt the stream for whatever's
/// read next (or cost the connection at the receiver), so it is refused before anything is
/// written.
///
/// # Errors
///
/// Returns [`crate::messages::codec::NetError::PayloadPresenceMismatch`] if `payload`'s
/// presence disagrees with the event's variant,
/// [`crate::messages::codec::NetError::FramePayloadLenMismatch`] if its length differs from
/// the header's `payload_len`, and returns
/// [`crate::messages::codec::NetError::Postcard`] or
/// [`crate::messages::codec::NetError::Framing`] under the same conditions as
/// [`crate::messages::codec::write_control_message`] (for the event) and
/// [`crate::framing::write_frame`] (for the raw payload, when present).
pub fn write_stream_event<W: std::io::Write>(
    writer: &mut W,
    event: &StreamEvent,
    payload: Option<&[u8]>,
) -> Result<(), NetError> {
    if event.payload_len().is_some() != payload.is_some() {
        return Err(NetError::PayloadPresenceMismatch);
    }
    if let (Some(declared), Some(bytes)) = (event.payload_len(), payload)
        && u32::try_from(bytes.len()).ok() != Some(declared)
    {
        return Err(NetError::FramePayloadLenMismatch {
            declared,
            actual: bytes.len(),
        });
    }
    crate::messages::codec::write_control_message(writer, event)?;
    if let Some(bytes) = payload {
        framing::write_frame(writer, bytes)?;
    }
    Ok(())
}

/// Reads the payload frame a header declared `declared` bytes for, never buffering more
/// than `declared` (nor [`framing::MAX_FRAME_LEN`]).
///
/// A frame longer than the header said is reported as
/// [`NetError::FramePayloadLenMismatch`] (with the frame's own length) before its bytes are
/// read, so a header that lies about a small payload cannot make this side buffer a large one.
fn read_declared_payload<R: std::io::Read>(
    reader: &mut R,
    declared: u32,
) -> Result<Vec<u8>, NetError> {
    match framing::read_frame_bounded(reader, declared.min(framing::MAX_FRAME_LEN)) {
        Ok(bytes) if u32::try_from(bytes.len()).ok() == Some(declared) => Ok(bytes),
        Ok(bytes) => Err(NetError::FramePayloadLenMismatch {
            declared,
            actual: bytes.len(),
        }),
        Err(FramingError::FrameTooLarge { len, .. }) => Err(NetError::FramePayloadLenMismatch {
            declared,
            actual: usize::try_from(len).unwrap_or(usize::MAX),
        }),
        Err(e) => Err(e.into()),
    }
}

/// Reads one [`StreamEvent`] reply written by [`write_stream_event`].
///
/// Includes its raw payload frame when the decoded variant carries one
/// ([`StreamEvent::payload_len`]), validated against that header's declared
/// `payload_len`. The header's `payload_len` is checked against the variant's own bound
/// ([`StreamEvent::max_payload_len`]) before the frame is read, and the frame is read
/// under `payload_len` itself, never under the generic frame cap. The payload is returned
/// as sent (possibly compressed); decoding it is the caller's job
/// (`crate::client::Accumulator` does it for FRAME/PREVIEW).
///
/// # Errors
///
/// Returns [`crate::messages::codec::NetError::Postcard`] or
/// [`crate::messages::codec::NetError::Framing`] under the same conditions as
/// [`crate::messages::codec::read_control_message`] (for the event) and
/// [`crate::framing::read_frame_bounded`] (for the raw payload, when present); a header
/// that declares more than its variant's bound is
/// [`crate::framing::FramingError::FrameTooLarge`]. A payload frame whose length differs
/// from the header's declared `payload_len` is
/// [`crate::messages::codec::NetError::FramePayloadLenMismatch`].
pub fn read_stream_event<R: std::io::Read>(
    reader: &mut R,
) -> Result<(StreamEvent, Option<Vec<u8>>), NetError> {
    let event: StreamEvent = crate::messages::codec::read_control_message(reader)?;
    let payload = match event.payload_len() {
        Some(expected) => {
            if let Some(max) = event.max_payload_len().filter(|max| expected > *max) {
                return Err(FramingError::FrameTooLarge { len: expected, max }.into());
            }
            Some(read_declared_payload(reader, expected)?)
        }
        None => None,
    };
    Ok((event, payload))
}
