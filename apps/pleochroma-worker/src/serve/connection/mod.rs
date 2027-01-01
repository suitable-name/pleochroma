//! Per-connection request handling.
//!
//! The `HELLO`/`WELCOME` handshake and the loop dispatching whatever the peer sends --
//! `ClientMessage::Library` always, and (only on a `worker` build)
//! `ClientMessage::RenderRequest`/`ClientMessage::TiltCurvesRequest` too -- until the peer closes
//! the connection. See `crate::serve`'s module docs for the full architecture this participates in.
//!
//! - this file: what both build modes share (refusals, the library dispatch);
//! - `library_only` (library-only builds): the library-only build's whole handler. Its replies
//!   are written through the same [`ReplyWrites`](crate::serve::ReplyWrites) as a `worker`
//!   build's, one deadline for the whole of each;
//! - [`worker`] (`worker` builds): the viewer-side handshake and `WELCOME` (including the
//!   coordinator's `WELCOME` advertisement);
//! - [`requests`] (`worker` builds): the post-`WELCOME` request loop -- independent of
//!   who dialled, so `serve`'s accept path and `join`'s dial path share it;
//! - `next_message` and `hdr_prepare` (`worker` builds): what [`requests`] shares with the
//!   batch session -- reading and sorting the next message, and resolving an HDR map before a
//!   request is served;
//! - `link` (`worker` builds): the connection's adaptive payload link;
//! - `in_flight` (`worker` builds): what every long request answers to a message that arrives
//!   meanwhile -- a `PONG`, a refusal naming the request, a consumed payload;
//! - `watch` (`worker` builds): what the requests that run on a helper thread share -- the
//!   write bound, the error reply, and the loop that serves the helper while it watches the
//!   socket;
//! - [`batch`] (`worker` builds): batched preview requests, answered with finished PNGs on a
//!   persistent connection;
//! - `live_pass` (`adaptive-sampling` builds): adaptive live passes, one chunk of an adaptive
//!   pass per request; without the feature [`requests`] refuses them.
//!
//! Every single reply of a connection (a `PONG`, a library reply, a refusal, a `WELCOME`) is
//! written by [`ReplyWrites`](crate::serve::ReplyWrites), never by a plain write to the stream;
//! the rules test (`tests/rules/reply_writes.rs`) fails on a plain reply write in this folder.

use super::library::LibraryHandle;
use crate::{
    blocks::{
        clock::Clock,
        deadline_stream::{TimeoutRead, TimeoutWrite},
    },
    serve::ReplyWrites,
};
use pleochroma_net::messages::{ClientMessage, ErrorMsg, Inbound, NetError, error_codes};
use std::{
    io::{Read, Write},
    net::SocketAddr,
    time::Duration,
};

#[cfg(feature = "worker")]
mod batch;
pub(super) mod discard;
#[cfg(feature = "worker")]
mod hdr_prepare;
#[cfg(feature = "worker")]
mod in_flight;
#[cfg(not(feature = "worker"))]
mod library_only;
#[cfg(test)]
mod library_reply_tests;
#[cfg(feature = "worker")]
mod link;
#[cfg(feature = "adaptive-sampling")]
mod live_pass;
#[cfg(feature = "worker")]
mod next_message;
#[cfg(feature = "worker")]
mod render_check;
#[cfg(all(test, feature = "worker"))]
mod reply_deadline_tests;
#[cfg(feature = "worker")]
mod requests;
#[cfg(feature = "worker")]
mod watch;
#[cfg(feature = "worker")]
mod worker;

/// Logs how one connection thread's handler ended.
pub fn report_connection_result(
    peer: Option<SocketAddr>,
    result: std::thread::Result<Result<(), NetError>>,
) {
    match result {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!("connection {peer:?} ended with an error: {e}"),
        Err(_) => tracing::warn!("connection {peer:?} panicked and was dropped"),
    }
}

/// `<- ERROR` code for a `HELLO` this worker refuses to pair with -- a protocol-version
/// mismatch (either build) or a `pleochroma` build-hash mismatch (`worker` builds). The
/// shared vocabulary lives in [`error_codes`]. (The version half of the gate lives in
/// `super::handshake`, shared by both builds.)
#[cfg(feature = "worker")]
pub(super) const BUILD_MISMATCH_CODE: u32 = error_codes::BUILD_MISMATCH;

/// `<- ERROR` code for a `RenderRequest` arriving at a worker with no render capacity.
/// Distinct from `BUILD_MISMATCH_CODE` on purpose: that one means "we cannot pair at
/// all", this one means "we paired fine, but I only serve the library" -- a client can
/// act on the difference (fall back to local rendering rather than dropping the worker).
pub(super) const NO_RENDER_CAPACITY_CODE: u32 = error_codes::NO_RENDER_CAPACITY;

/// `<- ERROR` code for [`refuse_for_capacity`]: this worker is already handling
/// `--max-connections` connections and refuses to accept another. Sent in place of
/// `WELCOME`, like `BUILD_MISMATCH_CODE`.
pub(super) const CONNECTION_LIMIT_REACHED_CODE: u32 = error_codes::CONNECTION_LIMIT_REACHED;

#[cfg(feature = "worker")]
pub use batch::{
    BatchPipeline, Outgoing, Pipeline, PipelineEnv, QueuedBatch, check_item, serve_batch_session,
};
#[cfg(feature = "worker")]
pub use in_flight::{LibraryMode, answer_in_flight};
#[cfg(not(feature = "worker"))]
pub use library_only::{ClearHandshakeTimeout, handle_connection};
#[cfg(feature = "worker")]
pub use link::{LinkSettings, is_loopback_peer};
#[cfg(feature = "worker")]
pub use requests::{RequestContext, serve_requests};
#[cfg(feature = "worker")]
pub(super) use requests::{TRACE_PANIC_CODE, VALIDATION_FAILED_CODE};
#[cfg(feature = "worker")]
pub use worker::{
    ViewerContext, handle_connection, handle_connection_with_gpu, handle_viewer_connection,
    local_render_capability, refuse_incompatible_handshake,
};

/// Sends a single `<- ERROR` reply in place of `WELCOME`, telling a peer this server is already at
/// `--max-connections` capacity; the caller then drops the connection.
///
/// The accept loops call this instead of handing the connection to a handler when
/// [`super::ConnectionLimiter::try_acquire`] reports the cap is reached.
///
/// It reuses [`ErrorMsg`], the `HELLO`-phase refusal shape `BUILD_MISMATCH_CODE` also uses,
/// rather than a new wire message: `pleochroma_net::client::handshake` reads one reply after
/// `HELLO` and tries to decode it as `Welcome` first, falling back to `ErrorMsg`.
///
/// The peer's `HELLO` is not read first, since the reply decodes the same either way. On TLS,
/// call this only after [`super::tls::accept_tls`] has completed, so an unauthenticated peer
/// learns nothing about capacity. The loopback plaintext listener has no authentication step,
/// so it calls this at once.
pub fn refuse_for_capacity<S: Write + TimeoutWrite, C: Clock>(
    stream: &mut S,
    replies: &ReplyWrites<C>,
    peer: Option<SocketAddr>,
    active: usize,
    max: usize,
) {
    tracing::info!(
        "connection {peer:?}: refusing -- at capacity ({active}/{max} active connections; see --max-connections)"
    );
    let _ = replies.message(
        stream,
        "connection refusal",
        &ErrorMsg {
            code: CONNECTION_LIMIT_REACHED_CODE,
            message: format!(
                "this worker is already handling {max} concurrent connection(s) (--max-connections); try again \
                 later"
            ),
            // Refused before HELLO -- no request exists yet.
            request_id: None,
        },
    );
}

/// Answers one message on a connection that serves no request: `Cancel` and a `Ping` are
/// answered or logged, `ClientMessage::Library` goes to [`LibraryHandle::handle`] whose reply
/// is written directly (plain request/response, never a `StreamEvent` stream), a payload frame
/// nobody asked for is consumed, and every request is refused with
/// `NO_RENDER_CAPACITY` in its own reply family, naming its `request_id`. Shared by both build
/// modes, and by the library-only pairing of a `worker` build.
///
/// `db` is `None` on a `join`ed worker's connection: a render worker serves no library
/// (the coordinator does), so a `Library` request gets a `LibraryResponse::Error`. Any
/// other connection passes its [`LibraryHandle`], which opens the database here, on the
/// connection's first `Library` request.
///
/// The `PONG`, the library reply and the refusal are written through `replies`: one deadline
/// for the whole reply, the write bound it restores put back afterwards.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure, `TimedOut` at the deadline of a reply.
pub fn handle_non_render_message<S, C>(
    stream: &mut S,
    msg: &ClientMessage,
    db: Option<&LibraryHandle>,
    replies: &ReplyWrites<C>,
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: Clock,
{
    match msg.inbound() {
        Inbound::Cancel(request_id) => {
            tracing::debug!(
                "received CANCEL for request_id={request_id} with no request currently streaming on this connection -- ignoring"
            );
            Ok(())
        }
        Inbound::Library(req) => {
            let response = db.map_or_else(
                || {
                    pleochroma_net::library::LibraryResponse::Error(ErrorMsg {
                        code: NO_RENDER_CAPACITY_CODE,
                        message: "this connection is a joined render worker's; the design library \
                                  is served by the coordinator"
                            .to_string(),
                        // The library protocol has no request_id/epoch to be stale
                        // against.
                        request_id: None,
                    })
                },
                |library| library.handle(req),
            );
            // A file reply (up to `MAX_FILE_REPLY_BYTES`) is encoded straight into the socket:
            // it is held once, never beside a second copy of its own encoding.
            replies.library(stream, &response)
        }
        Inbound::Ping(nonce) => replies.pong(stream, nonce),
        // An asset or a contribution nobody asked for: its payload frame is consumed so the
        // next read starts at a message again; zones are dropped.
        Inbound::Unsolicited => replies.discard(stream, msg),
        Inbound::Request(kind) => {
            tracing::warn!(
                request_id = ?kind.request_id,
                "received a {}, but this worker advertises no render/tilt-curve capacity (built \
                 without its `worker` feature) -- refusing it",
                kind.name
            );
            replies.refuse(
                stream,
                msg,
                (
                    NO_RENDER_CAPACITY_CODE,
                    "this worker serves the design library only and cannot render or compute tilt \
                     curves; its WELCOME advertises both capacities as absent",
                ),
            )
        }
    }
}

/// Reads the next control message of a library-only connection, whose read timeout is armed at
/// `idle`: `Ok(None)` when the peer closed between messages or sent nothing for the idle deadline
/// (logged as `what`), a message otherwise.
///
/// The first byte is read on its own, so a timeout BEFORE a frame is told from one INSIDE it: the
/// first is the idle close, the second an error (the frame was half consumed).
///
/// # Errors
///
/// [`NetError`] for every failure, including a timeout after the first byte of a frame.
pub(super) fn read_library_message<S: Read + Write + TimeoutWrite, C: Clock>(
    stream: &mut S,
    replies: &ReplyWrites<C>,
    what: &str,
    idle: Duration,
) -> Result<Option<ClientMessage>, NetError> {
    use pleochroma_net::framing::FramingError;
    // The read timeout is already armed at `idle` for the whole connection, so the timeout
    // setter has nothing to do and both waits are `idle`.
    match crate::poll::poll_control_frame_unanswered(stream, idle, idle, |_, _| Ok(())) {
        Ok(Some(payload)) => pleochroma_net::messages::decode_control_frame(&payload).map(Some),
        Ok(None) => {
            tracing::info!(
                "closing {what} that sent nothing for {} s (idle timeout)",
                idle.as_secs()
            );
            Ok(None)
        }
        // The peer closed between messages.
        Err(FramingError::Io(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
        Err(e) => {
            crate::poll::refuse_oversized_frame(stream, &e, replies);
            Err(e.into())
        }
    }
}

/// The loop that never returns a render request has no name that says it does and no
/// optional never-type result with a second, impossible outcome. The behaviour of the loop (a clean close and
/// an idle close end `Ok(())`, a timeout inside a frame is an error) is pinned by
/// `library_loop_tests` here and in `worker.rs`; this pins the two spellings that must not come
/// back, in every build.
#[cfg(test)]
mod loop_naming_tests {
    /// The library-only loop is named for what it does and returns nothing but its failure, and
    /// the module list at the top of this file names the payload link. Fails when the loop is
    /// renamed, gains a result value or the list loses the entry.
    #[test]
    fn the_library_only_loop_returns_unit_and_the_module_list_names_link() {
        let loop_source = include_str!("library_only.rs").replace('\r', "");
        let signature = concat!(
            "fn serve_library_until",
            "_closed<S, C>(\n    stream: &mut S,\n    db: &LibraryHandle,\n    idle: Duration,\n    \
             replies: &ReplyWrites<C>,\n) -> Result<(), NetError>\n"
        );
        assert!(loop_source.contains(signature), "{signature}");
        let listed = concat!("\n//! - `li", "nk` (`worker` builds)");
        assert!(include_str!("mod.rs").replace('\r', "").contains(listed));
    }

    /// The read, end-of-file and idle-timeout step of the library loops exists once:
    /// `read_library_message` here, called by both builds' library loops. Fails when one of them
    /// reads its frames itself again.
    #[test]
    fn the_library_loops_read_through_the_one_shared_step() {
        let call = concat!("read_library", "_message(");
        let own_read = concat!("poll_control", "_frame");
        for (file, source) in [
            (
                "connection/library_only.rs",
                include_str!("library_only.rs"),
            ),
            ("connection/worker.rs", include_str!("worker.rs")),
        ] {
            assert!(source.contains(call), "{file} reads on its own");
            assert!(!source.contains(own_read), "{file} polls frames itself");
        }
    }

    /// The batch tests once built a message and asserted its own variant, which tests nothing
    /// of this crate. Fails when that assertion returns.
    #[test]
    fn the_batch_tests_assert_no_variant_of_their_own_making() {
        let tautology = concat!(
            "assert!(matches!(message, ClientMessage::",
            "BatchRenderRequest(_)))"
        );
        assert!(!include_str!("batch/tests.rs").contains(tautology));
    }

    /// Fails when the stale name or the optional never-type result returns to either file.
    #[test]
    fn the_library_loops_carry_no_stale_name_and_no_impossible_outcome() {
        let stale_name = concat!("serve_until_render", "_request_or_eof");
        let impossible = concat!("Option<std::convert::", "Infallible>");
        let impossible_short = concat!("Option<", "Infallible>");
        for (file, source) in [
            ("connection/mod.rs", include_str!("mod.rs")),
            ("connection/worker.rs", include_str!("worker.rs")),
        ] {
            for banned in [stale_name, impossible, impossible_short] {
                assert!(!source.contains(banned), "{file} still has `{banned}`");
            }
        }
    }
}
