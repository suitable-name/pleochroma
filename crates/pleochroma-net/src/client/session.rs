//! The write side of one render session: the request writers.
//!
//! A reply stream is read with [`messages::read_stream_event`] and applied to an
//! [`Accumulator`] by the caller, which owns its read loop (the apps keep the accumulator
//! behind a mutex shared with the sending thread, because [`Accumulator::begin_request`] must
//! run from whichever thread sends the request, exactly once per `RenderRequest`, at send
//! time and not at first-reply time -- see its doc comment).
//!
//! # Borrowed writers
//!
//! The request writers serialise their request in place as the matching [`ClientMessage`]
//! variant (a borrowing `Tagged` wrapper); they do not clone the request (a scene is large)
//! to box it into the enum first. The variant indices are pinned by this module's tests
//! against the enum.

use super::ClientError;
#[cfg(doc)]
use super::accumulate::Accumulator;
#[cfg(doc)]
use crate::messages::StreamEvent;
use crate::messages::{self, Cancel, ClientMessage};
use serde::{Serialize, Serializer};
use std::io::{Read, Write};

#[cfg(test)]
mod tests;

/// The postcard index of [`ClientMessage::Library`].
const LIBRARY_VARIANT: u32 = 1;
/// The postcard index of `ClientMessage::RenderRequest`.
#[cfg(feature = "render")]
const RENDER_REQUEST_VARIANT: u32 = 2;
/// The postcard index of `ClientMessage::TiltCurvesRequest`.
#[cfg(feature = "render")]
const TILT_CURVES_VARIANT: u32 = 3;
/// The postcard index of `ClientMessage::FinalImageRequest`.
#[cfg(feature = "render")]
const FINAL_IMAGE_VARIANT: u32 = 5;
/// The postcard index of `ClientMessage::RiRangeRequest`.
#[cfg(feature = "render")]
const RI_RANGE_VARIANT: u32 = 12;
/// The postcard index of `ClientMessage::PatternScore`.
#[cfg(feature = "render")]
const PATTERN_SCORE_VARIANT: u32 = 13;

/// A request borrowed as the [`ClientMessage`] variant at `index`: serialises to the same
/// bytes as `ClientMessage::Variant(Box::new(request.clone()))` without the clone.
struct Tagged<'a, T> {
    index: u32,
    name: &'static str,
    body: &'a T,
}

impl<T: Serialize> Serialize for Tagged<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_variant("ClientMessage", self.index, self.name, self.body)
    }
}

/// Writes `body` as the `ClientMessage` variant `name` at postcard index `index`.
///
/// A request is a control message: one whose encoding is over
/// [`crate::framing::MAX_CONTROL_FRAME_LEN`] is refused before anything is written, because
/// every reader would refuse the frame and close the connection.
fn write_tagged<W: Write, T: Serialize>(
    writer: &mut W,
    index: u32,
    name: &'static str,
    body: &T,
) -> Result<(), ClientError> {
    messages::write_control_message(writer, &Tagged { index, name, body })?;
    Ok(())
}

/// Sends the zones of a zoned scene ahead of its request (they are `serde(skip)` in the
/// scene; see `crate::messages::zoning`). A scene without zones sends nothing. A zoned scene
/// for a peer without the zoning capability sends nothing and is refused.
#[cfg(feature = "render")]
fn write_zones_first<W: Write>(
    writer: &mut W,
    request_id: u32,
    scene: &crate::scene::SceneState,
    peer_zoning: bool,
) -> Result<(), ClientError> {
    let Some(payload) = crate::messages::ZoningPayload::for_scene(request_id, scene) else {
        return Ok(());
    };
    if !peer_zoning {
        return Err(ClientError::PeerLacksZoning);
    }
    messages::write_zoning_payload(writer, &payload)?;
    Ok(())
}

/// Sends a `RenderRequest` -- the client's `-> RENDER` -- to a peer whose `WELCOME` advertised
/// the zoning capability (`peer_zoning`, [`crate::messages::Welcome::zoning`]) or did not.
///
/// A zoned scene is preceded by its zones; for a peer without the capability, a zoned scene is
/// refused with [`ClientError::PeerLacksZoning`] before anything is written, because that peer
/// cannot decode the zones and would render the stone without them.
///
/// Callers MUST call [`Accumulator::begin_request`] with `request.request_id` before or
/// immediately after this returns, before any reply for it can possibly be processed --
/// the accumulator may be owned by a different thread than the one sending the request
/// (see the module doc comment).
///
/// Wraps `request` in the tagged [`ClientMessage::RenderRequest`] envelope; callers
/// never construct that by hand. Only compiled under this crate's `render` feature --
/// check `crate::messages::Welcome::render` before calling.
///
/// # Errors
///
/// Returns [`ClientError::PeerLacksZoning`] as above, or [`ClientError::Net`] if writing
/// fails.
#[cfg(feature = "render")]
pub fn send_render_request_for_peer<W: Write>(
    writer: &mut W,
    request: &crate::messages::RenderRequest,
    peer_zoning: bool,
) -> Result<(), ClientError> {
    write_zones_first(writer, request.request_id, &request.scene, peer_zoning)?;
    write_tagged(writer, RENDER_REQUEST_VARIANT, "RenderRequest", request)
}

/// Sends a `PING`.
///
/// The answer arrives as [`StreamEvent::Pong`] with the same `nonce`. Only compiled under this
/// crate's `render` feature, like the variant itself.
///
/// # Errors
///
/// Returns [`ClientError::Net`] if writing fails.
#[cfg(feature = "render")]
pub fn send_ping<W: Write>(writer: &mut W, nonce: u64) -> Result<(), ClientError> {
    messages::write_control_message(writer, &ClientMessage::Ping { nonce })?;
    Ok(())
}

/// Sends a `FINAL_IMAGE_REQUEST` to a peer that does or does not speak zoning, as
/// [`send_render_request_for_peer`] does for a `RenderRequest`.
///
/// See `crate::messages::final_image` for the reply sequence. Call
/// [`Accumulator::begin_request`] with its `request_id` first, as for a `RenderRequest`;
/// the picture lands in [`Accumulator::final_image`]. Only compiled under this crate's
/// `render` feature.
///
/// # Errors
///
/// Returns [`ClientError::PeerLacksZoning`] for a zoned scene and a peer without the
/// capability, or [`ClientError::Net`] if writing fails.
#[cfg(feature = "render")]
pub fn send_final_image_request_for_peer<W: Write>(
    writer: &mut W,
    request: &crate::messages::FinalImageRequest,
    peer_zoning: bool,
) -> Result<(), ClientError> {
    write_zones_first(writer, request.request_id, &request.scene, peer_zoning)?;
    write_tagged(writer, FINAL_IMAGE_VARIANT, "FinalImageRequest", request)
}

/// Sends the asset a server asked for with `NEED_ASSET` (HDR environment maps).
///
/// The `ASSET` header, then `bytes` as one raw frame (see `crate::messages::asset`).
/// `bytes` must be exactly the asset the server named -- its SHA-256 is recomputed here
/// and sent, and a server refuses bytes whose hash is not the one it asked for.
/// `render`-feature only.
///
/// # Errors
///
/// Returns [`ClientError::Net`] if `bytes` exceeds `crate::messages::MAX_ASSET_LEN` or
/// writing fails.
#[cfg(feature = "render")]
pub fn send_asset<W: Write>(writer: &mut W, bytes: &[u8]) -> Result<(), ClientError> {
    messages::write_asset_message(writer, bytes)?;
    Ok(())
}

/// [`send_asset`] for a caller that already holds the asset's hash (the name the server asked
/// for), so the bytes are not hashed a second time.
///
/// `hash` must be the SHA-256 of `bytes`; the server refuses bytes that hash to anything else.
/// `render`-feature only.
///
/// # Errors
///
/// As [`send_asset`].
#[cfg(feature = "render")]
pub fn send_asset_with_hash<W: Write>(
    writer: &mut W,
    bytes: &[u8],
    hash: &messages::ContentHash,
) -> Result<(), ClientError> {
    messages::write_asset_message_with_hash(writer, bytes, hash)?;
    Ok(())
}

/// Sends a `CONTRIBUTION`: the viewer's own share of a `FinalImageRequest`'s
/// reserved tail, `sum` being the float-XYZ radiance sum of exactly `range.1` samples
/// starting at `range.0`.
///
/// `range` is `(first_sample, samples)` -- the same shape
/// `FinalImageRequest::reserved_range` returns, kept as one tuple to stay within clippy's
/// argument-count limit.
///
/// A thin wrapper over `crate::messages::write_contribution_message`. `render`-feature
/// only, like the variant itself.
///
/// # Errors
///
/// Returns [`ClientError::Net`] if writing fails.
#[cfg(feature = "render")]
pub fn send_contribution<W: Write>(
    writer: &mut W,
    request_id: u32,
    range: (u32, u32),
    width: u32,
    height: u32,
    sum: &[glam::Vec3],
    encoder: &mut crate::radiance::PayloadEncoder,
) -> Result<(), ClientError> {
    messages::write_contribution_message(writer, request_id, range, width, height, sum, encoder)?;
    Ok(())
}

/// [`send_contribution`] through the connection's [`messages::adaptive::PeerLink`].
///
/// The payload is encoded for the measured link speed and the blocking write is timed, so
/// the peer's last known bandwidth carries over to the next connection.
///
/// # Errors
///
/// Returns [`ClientError::Net`] if writing fails.
#[cfg(feature = "render")]
pub fn send_contribution_with_link<W: Write>(
    writer: &mut W,
    request_id: u32,
    range: (u32, u32),
    size: (u32, u32),
    sum: &[glam::Vec3],
    link: &messages::adaptive::PeerLink,
) -> Result<(), ClientError> {
    messages::write_contribution_message_with_link(
        writer, request_id, range, size.0, size.1, sum, link,
    )?;
    Ok(())
}

/// Sends a `TILT_CURVES` request -- the client's `-> TiltCurvesRequest(...)` -- to a peer whose
/// `WELCOME` advertised the zoning capability (`peer_zoning`) or did not.
///
/// Writes `request` as the tagged [`ClientMessage::TiltCurvesRequest`] envelope, the way
/// [`send_render_request_for_peer`] writes a `RenderRequest`, with the same zoning rule: a zoned
/// material's zones (`serde(skip)` in the scene) go ahead of it as a `ZoningPayload` under the
/// request's id, and a zoned material for a peer without the capability is refused before
/// anything is written (the peer would measure the base material instead). Only compiled under
/// this crate's `render` feature -- check `crate::messages::Welcome::tilt_curves` before calling.
///
/// The reply is a SINGLE [`crate::messages::TiltCurvesResponse`], read back with
/// [`recv_tilt_curves_response`], never through the [`StreamEvent`] loop (scoped to `RENDER`'s
/// progressive-reply shape). Mirrors [`send_library_request`]/[`crate::library::LibraryResponse`],
/// not [`send_render_request_for_peer`]/[`StreamEvent`].
///
/// # Errors
///
/// Returns [`ClientError::PeerLacksZoning`] as above, or [`ClientError::Net`] if writing fails.
#[cfg(feature = "render")]
pub fn send_tilt_curves_request_for_peer<W: Write>(
    writer: &mut W,
    request: &crate::messages::TiltCurvesRequest,
    peer_zoning: bool,
) -> Result<(), ClientError> {
    write_zones_first(writer, request.request_id, &request.scene, peer_zoning)?;
    write_tagged(writer, TILT_CURVES_VARIANT, "TiltCurvesRequest", request)
}

/// Reads the single reply to a [`send_tilt_curves_request_for_peer`] call.
///
/// One blocking read of exactly one [`crate::messages::TiltCurvesResponse`]. A plain,
/// un-epoch-gated read, matching how a [`crate::library::LibraryResponse`] is read:
/// `TILT_CURVES` supports neither pipelining nor cancel-then-retry on one connection, so
/// there is no [`Accumulator`] epoch to gate against.
///
/// # Errors
///
/// Returns [`ClientError::Net`] if reading or decoding fails.
#[cfg(feature = "render")]
pub fn recv_tilt_curves_response<R: Read>(
    reader: &mut R,
) -> Result<crate::messages::TiltCurvesResponse, ClientError> {
    read_single_reply(reader)
}

/// Reads one single-reply message of `T`, decided by its family tag (see
/// [`crate::messages::single_reply`]).
///
/// A frame that carries `T`'s tag is the reply. The connection-level events a coordinator may
/// have written to an idle connection since the request was sent, `CAPABILITY_CHANGED` and
/// `PONG`, belong to the connection, not to any request, so a connection that carried a stream
/// request earlier may deliver one ahead of the reply: they are skipped. Any other stream event
/// (a stale `Progress` of an earlier stream request, say) is
/// [`crate::messages::NetError::StrayStreamEvent`], and a reply of another family is
/// [`crate::messages::NetError::WrongReplyFamily`]: the connection is out of sync and the
/// caller drops it.
///
/// # Errors
///
/// [`ClientError::Net`] if reading fails, a frame is over the control limit, a frame does not
/// decode, or a frame is neither a `T` nor a connection-level event.
#[cfg(feature = "render")]
pub fn read_single_reply<R: Read, T: messages::SingleReply>(
    reader: &mut R,
) -> Result<T, ClientError> {
    loop {
        match messages::read_single_reply_frame::<R, T>(reader)? {
            messages::ReplyFrame::Reply(reply) => return Ok(reply),
            messages::ReplyFrame::Stream(
                crate::messages::StreamEvent::CapabilityChanged { .. }
                | crate::messages::StreamEvent::Pong { .. },
            ) => {}
            messages::ReplyFrame::Stream(event) => {
                return Err(messages::stray_stream_event(&event).into());
            }
        }
    }
}

/// Sends an `RI_RANGE` request to a peer that may or may not speak zoning.
///
/// This is the client's `-> RiRangeRequest(...)`, as [`send_tilt_curves_request_for_peer`] does for tilt curves (the
/// zones of a zoned material go first; a peer without the capability refuses it unsent).
///
/// Writes `request` as the tagged [`ClientMessage::RiRangeRequest`] envelope. Only compiled
/// under this crate's `render` feature. The peer must speak the same `PROTOCOL_VERSION` and be
/// render-capable (check `crate::messages::Welcome::tilt_curves`, which tracks
/// `render.is_some()`). A build from before the request was added to this version is refused at
/// the handshake by the build-hash check.
///
/// The reply is a SINGLE [`crate::messages::RiRangeResponse`], read back with
/// [`recv_ri_range_response`].
///
/// # Errors
///
/// Returns [`ClientError::PeerLacksZoning`] as above, or [`ClientError::Net`] if writing fails.
#[cfg(feature = "render")]
pub fn send_ri_range_request_for_peer<W: Write>(
    writer: &mut W,
    request: &crate::messages::RiRangeRequest,
    peer_zoning: bool,
) -> Result<(), ClientError> {
    write_zones_first(writer, request.request_id, &request.scene, peer_zoning)?;
    write_tagged(writer, RI_RANGE_VARIANT, "RiRangeRequest", request)
}

/// Reads the single reply to a [`send_ri_range_request_for_peer`] call: one blocking read of exactly one
/// [`crate::messages::RiRangeResponse`], like [`recv_tilt_curves_response`].
///
/// # Errors
///
/// Returns [`ClientError::Net`] if reading or decoding fails.
#[cfg(feature = "render")]
pub fn recv_ri_range_response<R: Read>(
    reader: &mut R,
) -> Result<crate::messages::RiRangeResponse, ClientError> {
    read_single_reply(reader)
}

/// Sends a `PATTERN_SCORE` request -- the client's `-> PatternScore(...)` -- to a peer that does
/// or does not speak zoning, as [`send_ri_range_request_for_peer`] does for RI ranges.
///
/// Writes `request` as the tagged [`ClientMessage::PatternScore`] envelope. Only compiled under
/// this crate's `render` feature. The peer must speak the same `PROTOCOL_VERSION` and be
/// render-capable (check `crate::messages::Welcome::tilt_curves`, which tracks
/// `render.is_some()`).
///
/// The reply is a SINGLE [`crate::messages::PatternScoreResponse`], read back with
/// [`recv_pattern_score_response`].
///
/// # Errors
///
/// Returns [`ClientError::PeerLacksZoning`] for a zoned material and a peer without the
/// capability, or [`ClientError::Net`] if writing fails.
#[cfg(feature = "render")]
pub fn send_pattern_score_request_for_peer<W: Write>(
    writer: &mut W,
    request: &crate::messages::PatternScoreRequest,
    peer_zoning: bool,
) -> Result<(), ClientError> {
    write_zones_first(writer, request.request_id, &request.scene, peer_zoning)?;
    write_tagged(writer, PATTERN_SCORE_VARIANT, "PatternScore", request)
}

/// Reads the single reply to a [`send_pattern_score_request_for_peer`] call: one blocking read of exactly
/// one [`crate::messages::PatternScoreResponse`], like [`recv_ri_range_response`].
///
/// # Errors
///
/// Returns [`ClientError::Net`] if reading or decoding fails.
#[cfg(feature = "render")]
pub fn recv_pattern_score_response<R: Read>(
    reader: &mut R,
) -> Result<crate::messages::PatternScoreResponse, ClientError> {
    read_single_reply(reader)
}

/// Sends a [`crate::library::LibraryRequest`] -- the client's `-> Library(...)`.
///
/// Always available, regardless of this crate's `render` feature. A reply arrives as a
/// single [`crate::library::LibraryResponse`] via `crate::messages::read_message`, not
/// through a [`StreamEvent`] loop -- library requests are request/response, never streamed.
///
/// # Errors
///
/// Returns [`ClientError::Net`] if writing fails.
pub fn send_library_request<W: Write>(
    writer: &mut W,
    request: &crate::library::LibraryRequest,
) -> Result<(), ClientError> {
    write_tagged(writer, LIBRARY_VARIANT, "Library", request)
}

/// Reads the single reply to a [`send_library_request`] call.
///
/// One blocking read of exactly one [`crate::library::LibraryResponse`], refused from its length
/// prefix when the frame is over [`crate::library::MAX_LIBRARY_REPLY_LEN`] (before any of the
/// body is read or allocated), and checked against [`crate::library::LibraryResponse::validate`]
/// once decoded.
///
/// Always available, regardless of this crate's `render` feature. Every reader of a library
/// reply goes through it, so the frame bound and the field limits are one rule.
///
/// # Errors
///
/// Returns [`ClientError::Net`] if reading or decoding fails, the frame is over the bound, or a
/// field breaks a limit ([`messages::NetError::LimitExceeded`]).
pub fn recv_library_response<R: Read>(
    reader: &mut R,
) -> Result<crate::library::LibraryResponse, ClientError> {
    let reply: crate::library::LibraryResponse =
        messages::read_message_bounded(reader, crate::library::MAX_LIBRARY_REPLY_LEN)?;
    reply
        .validate()
        .map_err(messages::NetError::LimitExceeded)?;
    Ok(reply)
}

/// Sends a `CANCEL` for `request_id` -- the client's `-> CANCEL`.
///
/// Does not touch any [`Accumulator`]; it naturally stops accepting payload for this
/// epoch once [`Accumulator::begin_request`] is next called for a different id, which
/// is the caller's responsibility, same as after [`send_render_request_for_peer`].
///
/// # Errors
///
/// Returns [`ClientError::Net`] if writing fails.
pub fn send_cancel<W: Write>(writer: &mut W, request_id: u32) -> Result<(), ClientError> {
    messages::write_control_message(writer, &ClientMessage::Cancel(Cancel { request_id }))?;
    Ok(())
}
