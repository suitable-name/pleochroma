//! `PATTERN_SCORE` handling on a coordinator.
//!
//! It is measured on the own lane when there is one (the plain worker's handler, inline), otherwise
//! forwarded whole to one idle joined worker and its reply relayed under the viewer's `request_id`.
//! Same shape as `super::ri_range`, which it mirrors; the two share the steps in `super::forward`.
//!
//! The coordinator does not look at the figures and does not refuse a pattern model itself: the worker
//! that measures decides, and its refusal is relayed (re-worded, with its code). Only the scene is
//! validated here, as for an RI range, so a request no worker could take is refused at once.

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
    ClientMessage, ErrorMsg, NetError, PatternScoreRequest, PatternScoreResponse, error_codes,
    ri_range::{COORDINATOR_TRACE_TIMEOUT, COORDINATOR_WORKER_WAIT},
};
use std::{
    io::{Read, Write},
    time::Duration,
};

/// How long a pattern score request waits for an idle joined worker.
///
/// The same wait as an RI range request (`pleochroma_net::messages::ri_range`): the viewer's reply
/// deadline is derived from it and [`PATTERN_SCORE_TIMEOUTS`], so it outlasts the coordinator's own
/// and sees its `ALL_WORKERS_LOST` answer.
const WORKER_WAIT: Duration = COORDINATOR_WORKER_WAIT;

/// A worker measuring a stone sends nothing until its one reply (seconds in a release build, minutes
/// unoptimised), so silence is only judged against the whole computation.
///
/// The bound is the RI range one: a pattern score is a few hundred pose evaluations too.
const PATTERN_SCORE_TIMEOUTS: LaneTimeouts = LaneTimeouts {
    first_event: COORDINATOR_TRACE_TIMEOUT,
    liveness: COORDINATOR_TRACE_TIMEOUT,
    cancel_wait: Duration::from_secs(10),
};

/// Serves one `PatternScoreRequest`, on the own lane or a joined worker (see the module doc).
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection.
pub fn serve_pattern_score<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    request: &PatternScoreRequest,
    session: &ViewerSession,
) -> Result<(), NetError> {
    let coordinator = &session.coordinator;
    if coordinator.own().is_some() {
        return crate::serve::handle_pattern_score_request(stream, request);
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return reply(
            stream,
            &PatternScoreResponse::Error(ErrorMsg {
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
            &PatternScoreResponse::Error(ErrorMsg {
                code: error_codes::NO_RENDER_CAPACITY,
                message: "no idle joined worker to score the pattern on, and this coordinator \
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

fn reply<S: Write>(stream: &mut S, response: &PatternScoreResponse) -> Result<(), NetError> {
    pleochroma_net::messages::write_message(stream, response)
}

/// Sends the request to the worker under a coordinator-local id and relays its reply; a viewer
/// `CANCEL` (or hang-up) is passed on as the worker's `CANCEL`.
fn forward<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    request: &PatternScoreRequest,
    mut handle: WorkerHandle,
) -> Result<(), NetError> {
    let worker_id = handle.info().worker_id;
    let local_id = next_worker_request_id();
    // The figures belong to the stone as designed: the pose is not sent on.
    let mut scene = request.scene.clone();
    crate::render_core::pose::clear_pose(&mut scene);
    let message = ClientMessage::PatternScore(Box::new(PatternScoreRequest {
        request_id: local_id,
        scene,
        model_version: request.model_version,
        tilt_rating_range_deg: request.tilt_rating_range_deg,
        rock: request.rock,
        second: request.second,
        dark_pocket_min_poses: request.dark_pocket_min_poses,
    }));
    let mut viewer_gone = false;
    let outcome = {
        let conn = handle.stream();
        send_request(conn, &message).and_then(|()| {
            let mut reader = PatientReader::new(conn, local_id, PATTERN_SCORE_TIMEOUTS, || {
                viewer_gone
                    || match poll_for_cancel(stream, request.request_id) {
                        Ok(CancelPoll::Pending) => false,
                        Ok(CancelPoll::Cancelled | CancelPoll::Closed) | Err(_) => {
                            viewer_gone = true;
                            true
                        }
                    }
            });
            pleochroma_net::messages::read_message::<_, PatternScoreResponse>(&mut reader)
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
            handle.discard(&format!("pattern score request failed: {why}"));
            PatternScoreResponse::Error(ErrorMsg {
                code: error_codes::ALL_WORKERS_LOST,
                message: format!("the joined worker scoring the pattern was lost ({why})"),
                request_id: Some(request.request_id),
            })
        }
    };
    // A viewer that cancelled gets the worker's `Cancelled` (or the figures if it finished first);
    // one that hung up makes the write fail, which is ignored.
    if viewer_gone {
        let _ = reply(stream, &response);
        return Ok(());
    }
    reply(stream, &response)
}

/// The worker's reply under the viewer's `request_id`; a worker `ERROR` is re-worded, never
/// forwarded verbatim.
fn relabel(
    response: PatternScoreResponse,
    request_id: u32,
    worker_id: u32,
) -> PatternScoreResponse {
    match response {
        PatternScoreResponse::Scored(mut result) => {
            result.request_id = request_id;
            PatternScoreResponse::Scored(result)
        }
        PatternScoreResponse::Cancelled { .. } => PatternScoreResponse::Cancelled { request_id },
        PatternScoreResponse::Error(e) => PatternScoreResponse::Error(ErrorMsg {
            code: e.code,
            message: format!(
                "joined worker #{worker_id} could not score the pattern (worker error code {})",
                e.code
            ),
            request_id: Some(request_id),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::color::metrics::{PATTERN_MODEL_VERSION, PatternFigures};
    use pleochroma_net::messages::{
        AxisWindowEntries, PatternScoreResult, TableUpMetrics, TiltWindowEntries,
    };

    /// A result with default figures and a one-degree window, under `request_id`.
    fn result(request_id: u32) -> PatternScoreResult {
        let axis = AxisWindowEntries {
            measured: false,
            brilliance: vec![0.0; 3],
            extinction: vec![0.0; 3],
            windowing: vec![0.0; 3],
        };
        PatternScoreResult {
            request_id,
            model_version: PATTERN_MODEL_VERSION,
            figures: PatternFigures::default(),
            second_figures: PatternFigures::default(),
            dark_pocket_pct: 1.5,
            region_lightness: None,
            table_up: TableUpMetrics {
                brilliance_pct: 90.0,
                fire_index: 1.0,
                scintillation_pct: 2.0,
                windowing_pct: 3.0,
                extinction_pct: 4.0,
                doubling_arcmin: 0.0,
                aset: None,
                measured: true,
                fire_and_scintillation_measured: true,
            },
            tilt: TiltWindowEntries {
                max_tilt_deg: 1,
                axes: vec![axis; 4],
            },
        }
    }

    /// A worker's figures come back under the viewer's id with every figure untouched, and a worker
    /// error keeps its code but is re-worded.
    #[test]
    fn a_relayed_reply_carries_the_viewers_request_id() {
        let relayed = relabel(PatternScoreResponse::Scored(Box::new(result(900))), 7, 2);
        assert_eq!(relayed, PatternScoreResponse::Scored(Box::new(result(7))));
        assert_eq!(
            relabel(PatternScoreResponse::Cancelled { request_id: 900 }, 7, 2),
            PatternScoreResponse::Cancelled { request_id: 7 }
        );
        let PatternScoreResponse::Error(error) = relabel(
            PatternScoreResponse::Error(ErrorMsg {
                code: error_codes::UNSUPPORTED_REQUEST,
                message: "other model".to_string(),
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
