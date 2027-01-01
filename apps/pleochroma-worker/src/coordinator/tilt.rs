//! `TILT_CURVES` handling on a coordinator.
//!
//! It is computed on the own lane when there is one
//! (the plain worker's handler, inline), otherwise forwarded whole to one idle joined worker
//! and its reply relayed under the viewer's `request_id` (`super::forward`). A request for
//! another figure model is refused here, and nothing is forwarded.

use super::{
    LaneTimeouts, ViewerSession,
    forward::{SingleRelay, SingleReplyKind, forward_single_reply, reply, wait_for_idle_worker},
};
use crate::{
    serve::{ConnectionTimeouts, library::LibraryHandle},
    stream_emit::{TimeoutRead, TimeoutWrite},
    validate,
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_net::messages::{
    ClientMessage, ErrorMsg, NetError, TiltCurvesRequest, TiltCurvesResponse, error_codes,
    ri_range::COORDINATOR_TRACE_TIMEOUT,
};
use std::{
    io::{Read, Write},
    time::Duration,
};

/// How long a tilt request waits for an idle joined worker.
const WORKER_WAIT: Duration = Duration::from_secs(5);

/// A worker computing tilt curves sends nothing until its one reply, so silence is only judged
/// against the whole computation: the bound the viewer's reply deadline is derived from.
const RELAY: SingleRelay = SingleRelay {
    timeouts: LaneTimeouts {
        first_event: COORDINATOR_TRACE_TIMEOUT,
        liveness: COORDINATOR_TRACE_TIMEOUT,
        cancel_wait: Duration::from_secs(10),
    },
    task: "compute the tilt curves",
    lost: "the joined worker computing the tilt curves",
    failed: "tilt-curves request failed",
};

// The desktop waits longer than this constant says (its wait for a worker on top), so a lost
// joined worker is answered and not cut off.
const _: () = assert!(RELAY.timeouts.first_event.as_secs() == COORDINATOR_TRACE_TIMEOUT.as_secs());

impl SingleReplyKind for TiltCurvesResponse {
    fn named_id(&self) -> Option<u32> {
        match self {
            Self::Curves(result) => Some(result.request_id),
            Self::Cancelled { request_id } => Some(*request_id),
            Self::Error(error) => error.request_id,
        }
    }

    fn under(self, request_id: u32) -> Result<Self, ErrorMsg> {
        match self {
            Self::Curves(mut result) => {
                result.request_id = request_id;
                Ok(Self::Curves(result))
            }
            Self::Cancelled { .. } => Ok(Self::Cancelled { request_id }),
            Self::Error(error) => Err(error),
        }
    }

    fn error(error: ErrorMsg) -> Self {
        Self::Error(error)
    }
}

/// Serves one `TiltCurvesRequest`, on the own lane or a joined worker (see the module doc).
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection.
pub fn serve_tilt<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &TiltCurvesRequest,
    session: &ViewerSession,
    library: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    if let Err(message) = request.validate(FIGURE_MODEL_VERSION) {
        return reply(
            stream,
            &TiltCurvesResponse::Error(ErrorMsg {
                code: error_codes::UNSUPPORTED_REQUEST,
                message,
                request_id: Some(request.request_id),
            }),
            timeouts,
        );
    }
    let coordinator = &session.coordinator;
    if coordinator.own().is_some() {
        return crate::serve::handle_tilt_curves_request(stream, request, library, timeouts);
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return reply(
            stream,
            &TiltCurvesResponse::Error(ErrorMsg {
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
            &TiltCurvesResponse::Error(ErrorMsg {
                code: error_codes::NO_RENDER_CAPACITY,
                message:
                    "no idle joined worker to compute the tilt curves on, and this coordinator \
                          has no own render lane (--render)"
                        .to_string(),
                request_id: Some(request.request_id),
            }),
            timeouts,
        );
    };
    forward_single_reply::<_, TiltCurvesResponse>(
        stream,
        &RELAY,
        request.request_id,
        |local_id| forwarded(request, local_id),
        handle,
        library,
        timeouts,
    )
}

/// The message that forwards `request` to a joined worker under `local_id`: the figure model is
/// the one the viewer named, never this computer's.
fn forwarded(request: &TiltCurvesRequest, local_id: u32) -> ClientMessage {
    ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
        request_id: local_id,
        scene: request.scene.clone(),
        model_version: request.model_version,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request for the small test scene, for figure model `model_version`.
    fn request(model_version: u32) -> TiltCurvesRequest {
        TiltCurvesRequest {
            request_id: 5,
            scene: crate::test_support::scene(8, 6),
            model_version,
        }
    }

    /// The forwarded request carries the viewer's figure model (7, which no build runs)
    /// under the coordinator's id. Fails when the coordinator puts its own number in.
    #[test]
    fn the_forwarded_tilt_request_keeps_its_figure_model() {
        let ask = request(7);
        let ClientMessage::TiltCurvesRequest(sent) = forwarded(&ask, 900) else {
            panic!("a tilt request is forwarded as one");
        };
        assert_eq!(sent.model_version, 7);
        assert_eq!(sent.request_id, 900);
        assert_eq!(sent.scene, ask.scene);
    }

    /// A request for another figure model is refused by the coordinator itself; one for
    /// its own model goes on to look for a worker (there is none here, so it says so).
    #[test]
    fn a_coordinator_refuses_tilt_curves_of_another_figure_model() {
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
        let code = |asked: u32| {
            let mut wire = crate::test_support::wire::EndingWire::new(Vec::new(), None);
            serve_tilt(
                &mut wire,
                &request(asked),
                &session,
                None,
                &session.timeouts,
            )
            .expect("the reply is written");
            let reply: TiltCurvesResponse = crate::test_support::wire::read_reply(
                &mut std::io::Cursor::new(wire.out.as_slice()),
            );
            let TiltCurvesResponse::Error(error) = reply else {
                panic!("expected an error, got {reply:?}");
            };
            assert_eq!(error.request_id, Some(5));
            error.code
        };
        assert_eq!(code(1), error_codes::UNSUPPORTED_REQUEST);
        assert_eq!(code(2), error_codes::NO_RENDER_CAPACITY);
    }
}
