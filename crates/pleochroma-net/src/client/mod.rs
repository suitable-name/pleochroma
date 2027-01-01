//! Viewer-side (client) protocol driver for talking to a `pleochroma-worker`.
//!
//! Generic over `Read`/`Write` (never `TcpStream` or a TLS type by name), so the whole
//! client protocol -- handshake, request/cancel framing, accumulation -- is unit
//! testable against an in-memory [`std::io::Cursor`]. Wrapping an actual `TcpStream`
//! (optionally inside `rustls::StreamOwned`) happens at the call site.
//!
//! # Modules
//!
//! - [`handshake`]: `HELLO`/`WELCOME`, the client-side defense-in-depth
//!   [`crate::handshake::verify_compatible`] check, and the "test connection" operation
//!   (handshake only, no render).
//! - [`accumulate`]: [`accumulate::Accumulator`], the epoch-gated radiance sum -- FRAME
//!   deltas sum into it, PREVIEW snapshots replace a display-only slot (never summed),
//!   and anything whose `request_id` doesn't match the current epoch is dropped.
//! - [`session`]: the request writes ([`session::send_render_request_for_peer`],
//!   [`session::send_cancel`], ...), whose replies the caller reads itself with
//!   [`crate::messages::read_stream_event`] and applies to an [`accumulate::Accumulator`].
//!   Also carries [`session::send_tilt_curves_request_for_peer`]/
//!   [`session::recv_tilt_curves_response`], which are a single request/response family, not
//!   a stream.

pub mod accumulate;
pub mod handshake;
/// Request writes and the reply stream of one render session.
pub mod session;

pub use accumulate::{Accumulator, ApplyOutcome, LentBuffers, PictureSnapshot, PreviewSnapshot};
pub use handshake::{
    ConnectionInfo, PeerServices, apply_capability_change, apply_capability_change_with,
    handshake_with_hello, test_connection, verify_render_peer,
};
pub use session::{recv_library_response, send_cancel, send_library_request};
#[cfg(feature = "render")]
pub use session::{
    recv_pattern_score_response, recv_ri_range_response, recv_tilt_curves_response, send_asset,
    send_asset_with_hash, send_contribution, send_contribution_with_link,
    send_final_image_request_for_peer, send_pattern_score_request_for_peer, send_ping,
    send_render_request_for_peer, send_ri_range_request_for_peer,
    send_tilt_curves_request_for_peer,
};

use crate::messages::{ErrorMsg, NetError};

/// Everything that can go wrong on the client side of a `pleochroma-net` connection, from
/// the initial `HELLO`/`WELCOME` handshake through the render stream itself.
#[derive(Debug)]
#[non_exhaustive]
pub enum ClientError {
    /// A transport-level failure: a malformed frame, or an I/O error, an end of the stream
    /// included.
    Net(NetError),
    /// The worker itself refused to pair, replying `ERROR` instead of `WELCOME`.
    /// Carries the worker's own `ErrorMsg` verbatim.
    Refused(ErrorMsg),
    /// This client's own defense-in-depth check
    /// ([`crate::handshake::verify_compatible`]) refused pairing even though the
    /// worker replied with a `WELCOME`.
    Incompatible(crate::handshake::Incompatible),
    /// The reply to `HELLO` decoded as neither `WELCOME` nor `ERROR`.
    MalformedHandshakeReply,
    /// A stream event was refused by the [`accumulate::Accumulator`]: a `FRAME` or `PREVIEW`
    /// payload that failed to decode (wrong length, a compressed payload that failed the
    /// bounded-decode checks of `crate::radiance::payload`), a frame or preview that breaks the
    /// accumulator's range, size or order rules, or a raw display picture of the wrong length.
    Radiance(crate::radiance::RadianceError),
    /// The request's scene carries color zones, but the peer's `WELCOME` did not advertise the
    /// zoning capability: a peer without it cannot decode the zones, so nothing was sent.
    PeerLacksZoning,
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Net(e) => write!(f, "{e}"),
            Self::Refused(e) => write!(f, "worker refused to pair: {} ({})", e.message, e.code),
            Self::Incompatible(e) => write!(f, "refusing to pair: {e}"),
            Self::MalformedHandshakeReply => {
                write!(f, "handshake reply decoded as neither WELCOME nor ERROR")
            }
            Self::Radiance(e) => write!(f, "refused stream event: {e}"),
            Self::PeerLacksZoning => write!(
                f,
                "this scene has color zones, which the peer cannot render (no zoning capability)"
            ),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<NetError> for ClientError {
    fn from(e: NetError) -> Self {
        Self::Net(e)
    }
}

impl From<crate::radiance::RadianceError> for ClientError {
    fn from(e: crate::radiance::RadianceError) -> Self {
        Self::Radiance(e)
    }
}
