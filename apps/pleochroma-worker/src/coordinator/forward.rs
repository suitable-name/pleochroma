//! The steps `serve_tilt`, `serve_ri_range` and `serve_pattern_score` share when they forward
//! a request whole to one idle joined worker: arming the worker socket and writing the request,
//! waiting for an idle worker to check out, and relaying the worker's one reply under the viewer's
//! `request_id` ([`forward_single_reply`]). What differs between the kinds is a [`SingleRelay`]
//! and the [`SingleReplyKind`] of the reply.

use super::{
    LaneTimeouts, Registry, WorkerConn, WorkerHandle,
    budget::budgeted,
    lanes::{POLL, PatientReader, WRITE_TIMEOUT, next_worker_request_id},
    registry::WorkerInfo,
};
use crate::{
    blocks::clock::{Clock, SystemClock},
    serve::{CancelPoll, ConnectionTimeouts, LibraryMode, library::LibraryHandle, poll_for_cancel},
    stream_emit::{TimeoutRead, TimeoutWrite},
};
use pleochroma_net::messages::{
    ClientMessage, ErrorMsg, NetError, ReplyFrame, SingleReply, ZoningPayload, error_codes,
    read_single_reply_frame,
};
use std::{
    io::{Read, Write},
    sync::Arc,
    time::{Duration, Instant},
};

/// The zones of the zoned material `message` asks about, keyed by its request id: a tilt-curves,
/// RI-range or pattern-score request. `None` for an unzoned material and every other message.
///
/// A zoned material serialises without its zones (`serde(skip)`), so a joined worker is sent them
/// ahead of the request, as it is for every render chunk.
pub(super) fn zones_of(message: &ClientMessage) -> Option<ZoningPayload> {
    let (request_id, scene) = match message {
        ClientMessage::TiltCurvesRequest(r) => (r.request_id, &r.scene),
        ClientMessage::RiRangeRequest(r) => (r.request_id, &r.scene),
        ClientMessage::PatternScore(r) => (r.request_id, &r.scene),
        _ => return None,
    };
    ZoningPayload::for_scene(request_id, scene)
}

/// Arms the worker socket's deadlines and writes `message` to it, the zones of a zoned material
/// first (see [`zones_of`]).
pub(super) fn send_request(
    mut conn: &mut dyn WorkerConn,
    message: &ClientMessage,
) -> Result<(), String> {
    conn.set_timeouts(Some(POLL), Some(WRITE_TIMEOUT))
        .map_err(|e| e.to_string())?;
    if let Some(zones) = zones_of(message) {
        pleochroma_net::messages::write_control_message(
            &mut conn,
            &ClientMessage::ZoningPayload(Box::new(zones)),
        )
        .map_err(|e| e.to_string())?;
    }
    pleochroma_net::messages::write_message(&mut conn, message).map_err(|e| e.to_string())
}

/// Reads the one reply a joined worker sends to a forwarded request, under the control-frame
/// limit (the viewer reads it under the same limit). The reply is decided by its family tag: a
/// stream event (the worker is out of sync) or a reply of another family is an error text for
/// `WorkerHandle::discard`.
pub(super) fn read_relayed_reply<R: Read, T: SingleReply>(reader: &mut R) -> Result<T, String> {
    read_single_reply_frame::<R, T>(reader)
        .and_then(ReplyFrame::into_reply)
        .map_err(|e| e.to_string())
}

/// Refuses a reply that names another request than `local_id`: the connection is out of sync.
/// A reply that names none (a connection-level `ERROR`) passes.
pub(super) fn check_reply_id(named: Option<u32>, local_id: u32) -> Result<(), String> {
    match named {
        Some(id) if id != local_id => Err(format!(
            "the worker answered request {id} where request {local_id} was sent"
        )),
        _ => Ok(()),
    }
}

/// Checks out the idle worker whose info `accepts`, waiting up to `wait`.
pub(super) fn wait_for_idle_worker(
    registry: &Arc<Registry>,
    wait: Duration,
    accepts: impl Fn(&WorkerInfo) -> bool,
) -> Option<WorkerHandle> {
    let deadline = Instant::now() + wait;
    loop {
        if let Some(handle) = Registry::checkout(registry, &accepts) {
            return Some(handle);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(POLL);
    }
}

/// What differs between the single-reply kinds: the deadlines and the words of the viewer's
/// errors.
pub(super) struct SingleRelay {
    /// How long the worker may be silent: it sends nothing until its one reply.
    pub timeouts: LaneTimeouts,
    /// What the worker could not do, for the viewer's error: "compute the tilt curves".
    pub task: &'static str,
    /// What was lost with the worker, for the viewer's error: "the joined worker computing the
    /// tilt curves".
    pub lost: &'static str,
    /// What the discarded connection's log line says failed: "tilt-curves request failed".
    pub failed: &'static str,
}

/// A reply family a coordinator relays whole (`TiltCurvesResponse`, `RiRangeResponse`,
/// `PatternScoreResponse`): what the relay needs to know of it.
pub(super) trait SingleReplyKind: SingleReply + Sized {
    /// The request id the reply names (`None` for an `ERROR` that names none).
    fn named_id(&self) -> Option<u32>;

    /// The reply under `request_id`; the worker's `ERROR` comes back as the `Err`, to be
    /// re-worded.
    fn under(self, request_id: u32) -> Result<Self, ErrorMsg>;

    /// The family's `ERROR` reply.
    fn error(error: ErrorMsg) -> Self;
}

/// The worker's reply under the viewer's `request_id`; a worker `ERROR` is re-worded (its code
/// only), never forwarded verbatim.
pub(super) fn relabel<R: SingleReplyKind>(
    response: R,
    request_id: u32,
    worker_id: u32,
    task: &str,
) -> R {
    response.under(request_id).unwrap_or_else(|e| {
        R::error(ErrorMsg {
            code: e.code,
            message: format!(
                "joined worker #{worker_id} could not {task} (worker error code {})",
                e.code
            ),
            request_id: Some(request_id),
        })
    })
}

/// Writes `response` to the viewer as the one reply of its request, under one deadline for the
/// whole reply ([`ConnectionTimeouts::write_reply_on`]).
pub(super) fn reply<S: Write + TimeoutWrite, R: SingleReplyKind>(
    stream: &mut S,
    response: &R,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    reply_on(stream, response, timeouts, SystemClock)
}

/// [`reply`] with the deadline read against `clock`.
pub(super) fn reply_on<S, R, C>(
    stream: &mut S,
    response: &R,
    timeouts: &ConnectionTimeouts,
    clock: C,
) -> Result<(), NetError>
where
    S: Write + TimeoutWrite,
    R: SingleReplyKind,
    C: Clock,
{
    timeouts.write_reply_on(stream, 0, clock, "relayed reply", |mut out| {
        pleochroma_net::messages::write_single_reply(&mut out, response)
    })
}

/// Sends the request `build` makes (given a coordinator-local id) to the worker and relays its one
/// reply under the viewer's `viewer_id`; a viewer `CANCEL` (or hang-up) is passed on as the
/// worker's `CANCEL`.
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection.
pub(super) fn forward_single_reply<S, R>(
    stream: &mut S,
    relay: &SingleRelay,
    viewer_id: u32,
    build: impl FnOnce(u32) -> ClientMessage,
    mut handle: WorkerHandle,
    library: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    R: SingleReplyKind,
{
    let worker_id = handle.info().worker_id;
    let local_id = next_worker_request_id();
    let message = build(local_id);
    let mut viewer_gone = false;
    // The viewer's write bound while the worker computes is the standing one.
    let replies = timeouts.replies(timeouts.standing_write);
    let outcome = {
        let conn = handle.stream();
        send_request(conn, &message).and_then(|()| {
            let mut reader = PatientReader::new(conn, local_id, relay.timeouts, || {
                viewer_gone
                    || match poll_for_cancel(
                        &mut budgeted(stream),
                        viewer_id,
                        LibraryMode::Serve(library),
                        &replies,
                    ) {
                        Ok(CancelPoll::Pending) => false,
                        Ok(CancelPoll::Cancelled | CancelPoll::Closed) | Err(_) => {
                            viewer_gone = true;
                            true
                        }
                    }
            });
            // One bounded reply (the viewer reads it under the same limit), and it must answer
            // this request: another id means the connection is out of sync.
            read_relayed_reply::<_, R>(&mut reader).and_then(|response| {
                check_reply_id(response.named_id(), local_id).map(|()| response)
            })
        })
    };
    let response = match outcome {
        Ok(response) => {
            let _ = handle.stream().set_timeouts(None, None);
            drop(handle);
            relabel(response, viewer_id, worker_id, relay.task)
        }
        Err(why) => {
            handle.discard(&format!("{}: {why}", relay.failed));
            R::error(ErrorMsg {
                code: error_codes::ALL_WORKERS_LOST,
                message: format!("{} was lost ({why})", relay.lost),
                request_id: Some(viewer_id),
            })
        }
    };
    // A viewer that cancelled gets the worker's `Cancelled` (or the result if it finished first);
    // one that hung up makes the write fail, which is ignored.
    if viewer_gone {
        let _ = reply(stream, &response, timeouts);
        return Ok(());
    }
    reply(stream, &response, timeouts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::{
        absorption::AbsorptionTensor,
        zoning::{ZoneAbsorption, ZonedAbsorption},
    };
    use pleochroma_net::messages::{RiRangeRequest, TiltCurvesRequest};

    /// A reply of another request is refused, one of this request or none passes.
    #[test]
    fn a_reply_of_another_request_is_refused() {
        assert!(check_reply_id(Some(7), 7).is_ok());
        assert!(check_reply_id(None, 7).is_ok());
        let why = check_reply_id(Some(6), 7).expect_err("another request's reply");
        assert!(why.contains('6') && why.contains('7'), "{why}");
    }

    /// The one relay serves every family the same way: a worker's `ERROR` is re-worded with its
    /// code and the family's task under the viewer's id, never with the worker's own words, and a
    /// `Cancelled` comes back under the viewer's id.
    #[test]
    fn every_single_reply_family_is_relabeled_by_the_same_rules() {
        use pleochroma_net::messages::{PatternScoreResponse, RiRangeResponse, TiltCurvesResponse};
        fn check<R: SingleReplyKind + std::fmt::Debug + PartialEq>(
            error: fn(ErrorMsg) -> R,
            cancelled: fn(u32) -> R,
            task: &str,
        ) {
            let worker_error = ErrorMsg {
                code: error_codes::UNSUPPORTED_REQUEST,
                message: "the worker's own words".to_string(),
                request_id: Some(900),
            };
            assert_eq!(error(worker_error.clone()).named_id(), Some(900));
            let relabeled = relabel(error(worker_error), 7, 2, task);
            assert_eq!(relabeled.named_id(), Some(7));
            let Err(text) = relabeled.under(7) else {
                panic!("an error stays an error");
            };
            assert_eq!(text.code, error_codes::UNSUPPORTED_REQUEST);
            assert!(text.message.contains("#2") && text.message.contains(task));
            assert!(!text.message.contains("own words"), "{}", text.message);
            assert_eq!(relabel(cancelled(900), 7, 2, task), cancelled(7));
        }
        check(
            TiltCurvesResponse::Error,
            |request_id| TiltCurvesResponse::Cancelled { request_id },
            "compute the tilt curves",
        );
        check(
            RiRangeResponse::Error,
            |request_id| RiRangeResponse::Cancelled { request_id },
            "trace the RI range",
        );
        check(
            PatternScoreResponse::Error,
            |request_id| PatternScoreResponse::Cancelled { request_id },
            "score the pattern",
        );
    }

    /// The wait for an idle worker honours its filter: a worker the filter refuses is never
    /// checked out, however long the wait.
    #[test]
    fn the_wait_for_an_idle_worker_applies_its_filter() {
        use crate::coordinator::lanes::fixtures::insert_worker;
        let registry = Registry::new(crate::coordinator::LivenessConfig::default());
        let (_, _far) = insert_worker(&registry, None);
        assert!(
            wait_for_idle_worker(&registry, Duration::ZERO, |_| false).is_none(),
            "the filter refuses the only worker"
        );
        assert!(wait_for_idle_worker(&registry, Duration::ZERO, |_| true).is_some());
    }

    /// The single reply of a forwarded request is read under the
    /// control-frame limit, as the viewer reads it: a frame declared over it is refused unread.
    #[test]
    fn a_single_reply_over_the_control_limit_is_refused() {
        use pleochroma_net::messages::{TiltCurvesResponse, read_single_reply_frame};
        let declared = pleochroma_net::framing::MAX_CONTROL_FRAME_LEN + 1;
        let mut bytes = declared.to_le_bytes().to_vec();
        bytes.extend_from_slice(&[0_u8; 16]);
        let result =
            read_single_reply_frame::<_, TiltCurvesResponse>(&mut std::io::Cursor::new(bytes));
        assert!(result.is_err(), "an oversize control frame is refused");
    }

    /// NC-reply-families: a joined worker's frame that is a stream event is an error text (the
    /// connection is out of sync), a reply of the awaited family is returned.
    #[test]
    fn a_relayed_stream_frame_is_an_error_and_a_reply_is_returned() {
        use pleochroma_net::messages::{
            Progress, StreamEvent, TiltCurvesResponse, write_message, write_single_reply,
        };
        let mut stream = Vec::new();
        write_message(
            &mut stream,
            &StreamEvent::Progress(Progress {
                request_id: 7,
                samples_done: 0,
                rows_done: 0,
            }),
        )
        .unwrap();
        let why = read_relayed_reply::<_, TiltCurvesResponse>(&mut std::io::Cursor::new(stream))
            .expect_err("a stream event is not a reply");
        assert!(why.contains("Progress"), "{why}");
        let mut reply = Vec::new();
        write_single_reply(&mut reply, &TiltCurvesResponse::Cancelled { request_id: 7 }).unwrap();
        assert_eq!(
            read_relayed_reply::<_, TiltCurvesResponse>(&mut std::io::Cursor::new(reply)),
            Ok(TiltCurvesResponse::Cancelled { request_id: 7 })
        );
    }

    /// A coordinator forwarding a zoned analysis request to a joined worker sends the zones ahead
    /// of it under the forwarded (coordinator-local) id; an unzoned one sends none.
    #[test]
    fn a_forwarded_analysis_request_of_a_zoned_material_is_preceded_by_its_zones() {
        let plain = crate::serve::tests::fixtures::tiny_scene();
        let mut zoned = plain.clone();
        zoned.material = zoned
            .material
            .with_zoning(ZonedAbsorption::new(ZoneAbsorption::per_mm(
                AbsorptionTensor::isotropic(vec![]),
            )));
        let tilt = |scene| {
            ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
                request_id: 91,
                scene,
                model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
            }))
        };
        assert_eq!(
            zones_of(&tilt(zoned.clone())),
            ZoningPayload::for_scene(91, &zoned)
        );
        assert!(zones_of(&tilt(zoned.clone())).is_some());
        assert!(zones_of(&tilt(plain)).is_none());
        let ri = ClientMessage::RiRangeRequest(Box::new(RiRangeRequest {
            request_id: 92,
            scene: zoned,
            threshold_version: 1,
        }));
        assert_eq!(zones_of(&ri).map(|zones| zones.request_id), Some(92));
        assert!(zones_of(&ClientMessage::Ping { nonce: 1 }).is_none());
    }
}
