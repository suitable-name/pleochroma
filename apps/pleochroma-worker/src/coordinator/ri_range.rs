//! `RI_RANGE` handling on a coordinator.
//!
//! It is traced on the own lane when there is one (the plain worker's handler, inline),
//! otherwise forwarded whole to one idle joined worker and its reply relayed under the viewer's
//! `request_id`. Same shape as `super::tilt`, which it mirrors; the two share the steps in
//! `super::forward`.

use super::{
    LaneTimeouts, ViewerSession, WorkerHandle,
    forward::{send_request, wait_for_idle_worker},
    lanes::{PatientReader, next_worker_request_id},
};
use crate::{
    serve::{CancelPoll, poll_for_cancel},
    stream_emit::TimeoutRead,
    validate,
};
use pleochroma_net::messages::{
    ClientMessage, ErrorMsg, NetError, RiRangeRequest, RiRangeResponse, error_codes,
    ri_range::{COORDINATOR_TRACE_TIMEOUT, COORDINATOR_WORKER_WAIT},
};
use std::{
    io::{Read, Write},
    time::Duration,
};

/// How long an RI range request waits for an idle joined worker. The viewer's reply deadline is
/// derived from this and [`RI_RANGE_TIMEOUTS`] (`pleochroma_net::messages::ri_range`), so it
/// outlasts the coordinator's own and sees its `ALL_WORKERS_LOST` answer.
const WORKER_WAIT: Duration = COORDINATOR_WORKER_WAIT;

/// A worker tracing a range sends nothing until its one reply (about 10 s in a release build,
/// minutes unoptimised), so silence is only judged against the whole computation.
const RI_RANGE_TIMEOUTS: LaneTimeouts = LaneTimeouts {
    first_event: COORDINATOR_TRACE_TIMEOUT,
    liveness: COORDINATOR_TRACE_TIMEOUT,
    cancel_wait: Duration::from_secs(10),
};

/// Serves one `RiRangeRequest`, on the own lane or a joined worker (see the module doc).
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection.
pub fn serve_ri_range<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    request: &RiRangeRequest,
    session: &ViewerSession,
) -> Result<(), NetError> {
    let coordinator = &session.coordinator;
    if coordinator.own().is_some() {
        return crate::serve::handle_ri_range_request(stream, request);
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return reply(
            stream,
            &RiRangeResponse::Error(ErrorMsg {
                code: error_codes::VALIDATION_FAILED,
                message,
                request_id: Some(request.request_id),
            }),
        );
    }
    let Some(handle) = coordinator
        .registry()
        .and_then(|registry| wait_for_idle_worker(registry, WORKER_WAIT))
    else {
        return reply(
            stream,
            &RiRangeResponse::Error(ErrorMsg {
                code: error_codes::NO_RENDER_CAPACITY,
                message: "no idle joined worker to trace the RI range on, and this coordinator \
                          has no own render lane (--render)"
                    .to_string(),
                request_id: Some(request.request_id),
            }),
        );
    };
    let result = forward(stream, request, handle);
    let _ = stream.set_read_timeout(None);
    result
}

fn reply<S: Write>(stream: &mut S, response: &RiRangeResponse) -> Result<(), NetError> {
    pleochroma_net::messages::write_message(stream, response)
}

/// Sends the request to the worker under a coordinator-local id and relays its reply; a viewer
/// `CANCEL` (or hang-up) is passed on as the worker's `CANCEL`.
fn forward<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    request: &RiRangeRequest,
    mut handle: WorkerHandle,
) -> Result<(), NetError> {
    let worker_id = handle.info().worker_id;
    let local_id = next_worker_request_id();
    // The range belongs to the stone as designed: the pose is not sent on.
    let mut scene = request.scene.clone();
    crate::render_core::pose::clear_pose(&mut scene);
    let message = ClientMessage::RiRangeRequest(Box::new(RiRangeRequest {
        request_id: local_id,
        scene,
        threshold_version: request.threshold_version,
    }));
    let mut viewer_gone = false;
    let outcome = {
        let conn = handle.stream();
        send_request(conn, &message).and_then(|()| {
            let mut reader = PatientReader::new(conn, local_id, RI_RANGE_TIMEOUTS, || {
                viewer_gone
                    || match poll_for_cancel(stream, request.request_id) {
                        Ok(CancelPoll::Pending) => false,
                        Ok(CancelPoll::Cancelled | CancelPoll::Closed) | Err(_) => {
                            viewer_gone = true;
                            true
                        }
                    }
            });
            pleochroma_net::messages::read_message::<_, RiRangeResponse>(&mut reader)
                .map_err(|e| e.to_string())
        })
    };
    let response = match outcome {
        Ok(response) => {
            let _ = handle.stream().set_timeouts(None, None);
            drop(handle);
            relabel(response, request.request_id, worker_id)
        }
        Err(why) => {
            handle.discard(&format!("RI range request failed: {why}"));
            RiRangeResponse::Error(ErrorMsg {
                code: error_codes::ALL_WORKERS_LOST,
                message: format!("the joined worker tracing the RI range was lost ({why})"),
                request_id: Some(request.request_id),
            })
        }
    };
    // A viewer that cancelled gets the worker's `Cancelled` (or the range if it finished first);
    // one that hung up makes the write fail, which is ignored.
    if viewer_gone {
        let _ = reply(stream, &response);
        return Ok(());
    }
    reply(stream, &response)
}

/// The worker's reply under the viewer's `request_id`; a worker `ERROR` is re-worded, never
/// forwarded verbatim.
fn relabel(response: RiRangeResponse, request_id: u32, worker_id: u32) -> RiRangeResponse {
    match response {
        RiRangeResponse::Range(mut result) => {
            result.request_id = request_id;
            RiRangeResponse::Range(result)
        }
        RiRangeResponse::Cancelled { .. } => RiRangeResponse::Cancelled { request_id },
        RiRangeResponse::Error(e) => RiRangeResponse::Error(ErrorMsg {
            code: e.code,
            message: format!(
                "joined worker #{worker_id} could not trace the RI range (worker error code {})",
                e.code
            ),
            request_id: Some(request_id),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::messages::RiRangeResult;

    /// A worker's range comes back under the viewer's id with its bounds untouched, and a worker
    /// error keeps its code but is re-worded.
    #[test]
    fn a_relayed_reply_carries_the_viewers_request_id() {
        let range = RiRangeResponse::Range(RiRangeResult {
            request_id: 900,
            n_low: Some(1.63),
            n_high: None,
            threshold_version: 1,
        });
        assert_eq!(
            relabel(range, 7, 2),
            RiRangeResponse::Range(RiRangeResult {
                request_id: 7,
                n_low: Some(1.63),
                n_high: None,
                threshold_version: 1,
            })
        );
        assert_eq!(
            relabel(RiRangeResponse::Cancelled { request_id: 900 }, 7, 2),
            RiRangeResponse::Cancelled { request_id: 7 }
        );
        let RiRangeResponse::Error(error) = relabel(
            RiRangeResponse::Error(ErrorMsg {
                code: error_codes::UNSUPPORTED_REQUEST,
                message: "other thresholds".to_string(),
                request_id: Some(900),
            }),
            7,
            2,
        ) else {
            panic!("expected an error");
        };
        assert_eq!(error.code, error_codes::UNSUPPORTED_REQUEST);
        assert_eq!(error.request_id, Some(7));
        assert!(error.message.contains("#2"), "{}", error.message);
    }
}
