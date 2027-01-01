//! Refusals for unsupported requests and connections without a render lane.

use super::{NO_RENDER_CAPACITY_CODE, NetError, TimeoutWrite, Write, error_codes};
use crate::serve::ReplyWrites;

/// Writes the `UNSUPPORTED_REQUEST` reply for a well-formed request this server does
/// not implement yet -- the connection stays open for the next one.
pub(super) fn refuse_unsupported<S: Write + TimeoutWrite>(
    stream: &mut S,
    replies: &ReplyWrites,
    what: &str,
    request_id: u32,
) -> Result<(), NetError> {
    tracing::info!("refusing an unsupported request: {what}");
    crate::serve::zoning::discard(request_id);
    replies.write_error(
        stream,
        error_codes::UNSUPPORTED_REQUEST,
        format!("{what} is not supported by this server (a plain worker)"),
        request_id,
    )
}

/// The reply to a `RenderRequest` on a connection with no render lane and no
/// coordinator behind it (its `WELCOME.render` was `None`, so a well-behaved viewer
/// never sends one): `NO_RENDER_CAPACITY`. A coordinator's viewer connection never gets
/// here -- [`coordinator::serve_render`] words its own refusals.
pub(super) fn refuse_without_own_lane<S: Write + TimeoutWrite>(
    stream: &mut S,
    replies: &ReplyWrites,
    request_id: u32,
) -> Result<(), NetError> {
    let message = format!(
        "RenderRequest (request_id={request_id}): this server has no render lane; its WELCOME \
         advertised no render capability"
    );
    tracing::info!("{message}");
    crate::serve::zoning::discard(request_id);
    replies.write_error(stream, NO_RENDER_CAPACITY_CODE, message, request_id)
}

/// The reply to a `LivePassRequest` in a build without the `adaptive-sampling` feature:
/// `UNSUPPORTED_REQUEST`, naming the missing feature, and the connection keeps serving. A zoning
/// payload sent ahead for the request is dropped (a coordinator already consumed it in
/// `attach_zoning_on_coordinator`).
#[cfg(not(feature = "adaptive-sampling"))]
pub(super) fn refuse_live_pass_unbuilt<S: Write + TimeoutWrite>(
    stream: &mut S,
    replies: &ReplyWrites,
    request_id: u32,
) -> Result<(), NetError> {
    let message = format!(
        "LivePassRequest (request_id={request_id}): this server was built without adaptive \
         sampling (the `adaptive-sampling` feature)"
    );
    tracing::info!("{message}");
    crate::serve::zoning::discard(request_id);
    replies.write_error(
        stream,
        error_codes::UNSUPPORTED_REQUEST,
        message,
        request_id,
    )
}
