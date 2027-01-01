//! `RI_RANGE` handling on a coordinator.
//!
//! It is traced on the own lane when there is one (the plain worker's handler, inline),
//! otherwise forwarded whole to one idle joined worker and its reply relayed under the viewer's
//! `request_id`. Same shape as `super::tilt`; the two share the relay in `super::forward`.

use super::{
    LaneTimeouts, ViewerSession,
    forward::{SingleRelay, SingleReplyKind, forward_single_reply, reply, wait_for_idle_worker},
};
use crate::{
    serve::{ConnectionTimeouts, library::LibraryHandle},
    stream_emit::{TimeoutRead, TimeoutWrite},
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
/// derived from this and [`RELAY`]'s timeouts (`pleochroma_net::messages::ri_range`), so it
/// outlasts the coordinator's own and sees its `ALL_WORKERS_LOST` answer.
const WORKER_WAIT: Duration = COORDINATOR_WORKER_WAIT;

/// A worker tracing a range sends nothing until its one reply (about 10 s in a release build,
/// minutes unoptimised), so silence is only judged against the whole computation.
const RELAY: SingleRelay = SingleRelay {
    timeouts: LaneTimeouts {
        first_event: COORDINATOR_TRACE_TIMEOUT,
        liveness: COORDINATOR_TRACE_TIMEOUT,
        cancel_wait: Duration::from_secs(10),
    },
    task: "trace the RI range",
    lost: "the joined worker tracing the RI range",
    failed: "RI range request failed",
};

impl SingleReplyKind for RiRangeResponse {
    fn named_id(&self) -> Option<u32> {
        match self {
            Self::Range(result) => Some(result.request_id),
            Self::Cancelled { request_id } => Some(*request_id),
            Self::Error(error) => error.request_id,
        }
    }

    fn under(self, request_id: u32) -> Result<Self, ErrorMsg> {
        match self {
            Self::Range(mut result) => {
                result.request_id = request_id;
                Ok(Self::Range(result))
            }
            Self::Cancelled { .. } => Ok(Self::Cancelled { request_id }),
            Self::Error(error) => Err(error),
        }
    }

    fn error(error: ErrorMsg) -> Self {
        Self::Error(error)
    }
}

/// Serves one `RiRangeRequest`, on the own lane or a joined worker (see the module doc).
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection.
pub fn serve_ri_range<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &RiRangeRequest,
    session: &ViewerSession,
    library: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    let coordinator = &session.coordinator;
    if coordinator.own().is_some() {
        return crate::serve::handle_ri_range_request(stream, request, library, timeouts);
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return reply(
            stream,
            &RiRangeResponse::Error(ErrorMsg {
                code: error_codes::VALIDATION_FAILED,
                message,
                request_id: Some(request.request_id),
            }),
            timeouts,
        );
    }
    let Some(handle) = coordinator
        .registry()
        .and_then(|registry| wait_for_idle_worker(registry, WORKER_WAIT, |_| true))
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
            timeouts,
        );
    };
    forward_single_reply::<_, RiRangeResponse>(
        stream,
        &RELAY,
        request.request_id,
        |local_id| {
            ClientMessage::RiRangeRequest(Box::new(RiRangeRequest {
                request_id: local_id,
                scene: request.scene.clone(),
                threshold_version: request.threshold_version,
            }))
        },
        handle,
        library,
        timeouts,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::forward::relabel;
    use pleochroma_net::messages::RiRangeResult;

    /// Without an own lane and without a joined worker the request is refused at once, under
    /// the viewer's id. Fails when it is dropped or answered with another code or no id.
    #[test]
    fn a_coordinator_without_a_worker_refuses_ri_range() {
        let session = ViewerSession {
            coordinator: std::sync::Arc::new(crate::coordinator::Coordinator::new(
                None,
                None,
                0,
                1 << 30,
            )),
            viewer: std::sync::Arc::from("laptop"),
            payload_encoding: pleochroma_net::messages::PayloadEncoding::Raw,
            link: None,
            advertised: None,
            own_capability: None,
            own_generation: None,
            timeouts: ConnectionTimeouts::default(),
        };
        let request = RiRangeRequest {
            request_id: 5,
            scene: crate::test_support::scene(8, 6),
            threshold_version: 1,
        };
        let mut wire = crate::test_support::wire::EndingWire::new(Vec::new(), None);
        serve_ri_range(&mut wire, &request, &session, None, &session.timeouts)
            .expect("the reply is written");
        let reply: RiRangeResponse =
            crate::test_support::wire::read_reply(&mut std::io::Cursor::new(wire.out.as_slice()));
        let RiRangeResponse::Error(error) = reply else {
            panic!("expected an error, got {reply:?}");
        };
        assert_eq!(error.code, error_codes::NO_RENDER_CAPACITY);
        assert_eq!(error.request_id, Some(5));
    }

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
            relabel(range, 7, 2, RELAY.task),
            RiRangeResponse::Range(RiRangeResult {
                request_id: 7,
                n_low: Some(1.63),
                n_high: None,
                threshold_version: 1,
            })
        );
        assert_eq!(
            relabel(
                RiRangeResponse::Cancelled { request_id: 900 },
                7,
                2,
                RELAY.task
            ),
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
            RELAY.task,
        ) else {
            panic!("expected an error");
        };
        assert_eq!(error.code, error_codes::UNSUPPORTED_REQUEST);
        assert_eq!(error.request_id, Some(7));
        assert!(error.message.contains("#2"), "{}", error.message);
        assert!(
            error.message.contains("trace the RI range"),
            "{}",
            error.message
        );
    }
}
