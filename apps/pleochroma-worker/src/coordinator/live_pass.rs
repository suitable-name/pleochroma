//! `LIVE_PASS_REQUEST` on a coordinator without a render lane of its own.
//!
//! The request is forwarded whole to ONE idle joined worker and its reply is relayed under the
//! viewer's `request_id` (see `relay`). With a lane of its own the coordinator serves the request
//! itself, like a plain worker (`serve::connection::requests`).
//!
//! # Why whole, to one worker
//!
//! A live pass names the tiles to trace and the viewer has already split its pass between its
//! engines by tile. The coordinator passes the request on unchanged: the scene, the sample range
//! and the tile set are the viewer's, only the `request_id` is the coordinator's own (so a late
//! event of an earlier request on a held connection cannot be mistaken for this one's), and the
//! zones of a zoned scene go ahead of it as a `ZoningPayload`, as for every chunk. The
//! viewer that wants several joined workers' throughput sends several requests, each on a
//! connection of its own; the coordinator gives each the next idle worker.
//!
//! # What is relayed
//!
//! The worker's `PROGRESS` heartbeats (so the viewer's silence deadline holds), then its one
//! `LIVE_PASS` with the payload frame, or `DONE { cancelled: true }` after a `CANCEL`, or an
//! `ERROR` (re-worded, with the worker's code). A viewer `CANCEL` is passed on as the worker's
//! `CANCEL` and the viewer still receives the worker's terminal event; a hang-up is passed on
//! too, and nothing is written after it. A worker that stops answering is discarded and the
//! viewer gets `ALL_WORKERS_LOST`, which it handles like any lost remote chunk (those tiles run
//! on its own lane).

use super::{
    LaneNeed, ViewerSession,
    lanes::next_worker_request_id,
    relay::{self, Ids, Kind},
};
use crate::{
    stream_emit::{TimeoutRead, TimeoutWrite},
    validate,
};
use pleochroma_net::messages::{
    ClientMessage, LivePassRequest, NetError, StreamEvent, ZoningPayload,
};
use std::io::{Read, Write};

/// What the relay says of a live pass.
const KIND: Kind = Kind {
    task: "trace the live pass",
    lost: "the joined worker tracing the live pass",
    result: |event, request_id| match event {
        StreamEvent::LivePass(header) => {
            let mut header = *header;
            header.request_id = request_id;
            Some(StreamEvent::LivePass(header))
        }
        _ => None,
    },
};

/// Serves one `LivePassRequest` by forwarding it to a joined worker (see the module doc).
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection while answering a refusal.
pub fn serve_live_pass<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &LivePassRequest,
    session: &ViewerSession,
) -> Result<(), NetError> {
    if let Err(refusal) = validate::validate_live_pass(request) {
        return session.timeouts.standing_replies().write_error(
            stream,
            refusal.code(),
            refusal.message().to_owned(),
            request.request_id,
        );
    }
    let need = LaneNeed::pixels(request.scene.width.saturating_mul(request.scene.height));
    let Some(handle) = relay::checkout_or_refuse(
        stream,
        session,
        need,
        request.request_id,
        "trace the live pass on",
    )?
    else {
        return Ok(());
    };
    // The worker's id for this pass carries the viewer's path-cache request along
    // (`PATH_CACHE_FLAG`); the worker echoes it, so the reader matches it as it is.
    let local = pleochroma_net::messages::request_id_with_path_cache(
        next_worker_request_id(),
        request.path_cache(),
    );
    let ids = Ids {
        viewer: request.request_id,
        local,
    };
    let result = relay::forward(
        stream,
        &KIND,
        ids,
        |conn| send_request(conn, request, local),
        handle,
        &session.timeouts.replies(session.timeouts.request_write),
    );
    session.timeouts.arm_standing_write(stream);
    result
}

/// Writes the pass: the zones of a zoned scene first, then the request under `local_id`.
fn send_request(
    conn: &mut dyn Write,
    request: &LivePassRequest,
    local_id: u32,
) -> Result<(), String> {
    let mut conn = conn;
    if let Some(payload) = ZoningPayload::for_scene(local_id, &request.scene) {
        pleochroma_net::messages::write_control_message(
            &mut conn,
            &ClientMessage::ZoningPayload(Box::new(payload)),
        )
        .map_err(|e| e.to_string())?;
    }
    let message = ClientMessage::LivePassRequest(Box::new(LivePassRequest {
        request_id: local_id,
        scene: request.scene.clone(),
        first_sample: request.first_sample,
        samples: request.samples,
        live: request.live.clone(),
    }));
    pleochroma_net::messages::write_message(&mut conn, &message).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::messages::LivePassHeader;

    /// The kind relays its result under the viewer's id and nothing else.
    #[test]
    fn the_live_pass_result_is_relabelled_under_the_viewers_id() {
        let header = LivePassHeader {
            request_id: 5,
            first_sample: 1,
            samples: 2,
            live_pixels: 3,
            payload_len: 72,
            lost: pleochroma_net::messages::LostLight {
                solves: 4,
                pixels: 2,
            },
        };
        let relabelled = (KIND.result)(&StreamEvent::LivePass(header), 9);
        assert_eq!(
            relabelled,
            Some(StreamEvent::LivePass(LivePassHeader {
                request_id: 9,
                ..header
            }))
        );
        assert!((KIND.result)(&StreamEvent::Pong { nonce: 1 }, 9).is_none());
    }
}
