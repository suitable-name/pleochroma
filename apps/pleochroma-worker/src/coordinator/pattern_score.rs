//! `PATTERN_SCORE` handling on a coordinator.
//!
//! It is measured on the own lane when there is one (the plain worker's handler, inline), otherwise
//! forwarded whole to one idle joined worker and its reply relayed under the viewer's `request_id`.
//! Same shape as `super::ri_range`; the two share the relay in `super::forward`.
//!
//! The coordinator does not look at the figures. It refuses a request of another pattern or figure
//! model and forwards nothing then. The
//! scene is validated here, as for an RI range, so a request no worker could take is refused at once.
//! A worker's own refusal is relayed (re-worded, with its code).

use super::{
    LaneTimeouts, ViewerSession,
    forward::{SingleRelay, SingleReplyKind, forward_single_reply, reply, wait_for_idle_worker},
};
use crate::{
    serve::{ConnectionTimeouts, library::LibraryHandle, pattern_version_refusal},
    stream_emit::{TimeoutRead, TimeoutWrite},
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
/// deadline is derived from it and [`RELAY`]'s timeouts, so it outlasts the coordinator's own
/// and sees its `ALL_WORKERS_LOST` answer.
const WORKER_WAIT: Duration = COORDINATOR_WORKER_WAIT;

/// A worker measuring a stone sends nothing until its one reply (seconds in a release build, minutes
/// unoptimised), so silence is only judged against the whole computation.
///
/// The bound is the RI range one: a pattern score is a few hundred pose evaluations too.
const RELAY: SingleRelay = SingleRelay {
    timeouts: LaneTimeouts {
        first_event: COORDINATOR_TRACE_TIMEOUT,
        liveness: COORDINATOR_TRACE_TIMEOUT,
        cancel_wait: Duration::from_secs(10),
    },
    task: "score the pattern",
    lost: "the joined worker scoring the pattern",
    failed: "pattern score request failed",
};

impl SingleReplyKind for PatternScoreResponse {
    fn named_id(&self) -> Option<u32> {
        match self {
            Self::Scored(result) => Some(result.request_id),
            Self::Cancelled { request_id } => Some(*request_id),
            Self::Error(error) => error.request_id,
        }
    }

    fn under(self, request_id: u32) -> Result<Self, ErrorMsg> {
        match self {
            Self::Scored(mut result) => {
                result.request_id = request_id;
                Ok(Self::Scored(result))
            }
            Self::Cancelled { .. } => Ok(Self::Cancelled { request_id }),
            Self::Error(error) => Err(error),
        }
    }

    fn error(error: ErrorMsg) -> Self {
        Self::Error(error)
    }
}

/// Serves one `PatternScoreRequest`, on the own lane or a joined worker (see the module doc).
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection.
pub fn serve_pattern_score<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &PatternScoreRequest,
    session: &ViewerSession,
    library: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    if let Some(message) = pattern_version_refusal(request) {
        return reply(
            stream,
            &PatternScoreResponse::Error(ErrorMsg {
                code: error_codes::UNSUPPORTED_REQUEST,
                message,
                request_id: Some(request.request_id),
            }),
            timeouts,
        );
    }
    let coordinator = &session.coordinator;
    if coordinator.own().is_some() {
        return crate::serve::handle_pattern_score_request(stream, request, library, timeouts);
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return reply(
            stream,
            &PatternScoreResponse::Error(ErrorMsg {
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
            &PatternScoreResponse::Error(ErrorMsg {
                code: error_codes::NO_RENDER_CAPACITY,
                message: "no idle joined worker to score the pattern on, and this coordinator \
                          has no own render lane (--render)"
                    .to_string(),
                request_id: Some(request.request_id),
            }),
            timeouts,
        );
    };
    forward_single_reply::<_, PatternScoreResponse>(
        stream,
        &RELAY,
        request.request_id,
        |local_id| forwarded(request, local_id),
        handle,
        library,
        timeouts,
    )
}

/// The message that forwards `request` to a joined worker under `local_id`: both model numbers
/// are the ones the viewer named.
fn forwarded(request: &PatternScoreRequest, local_id: u32) -> ClientMessage {
    ClientMessage::PatternScore(Box::new(PatternScoreRequest {
        request_id: local_id,
        scene: request.scene.clone(),
        model_version: request.model_version,
        figure_model_version: request.figure_model_version,
        tilt_rating_range_deg: request.tilt_rating_range_deg,
        rock: request.rock,
        second: request.second,
        dark_pocket_min_poses: request.dark_pocket_min_poses,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::forward::relabel;
    use pleochroma::color::metrics::{
        FIGURE_MODEL_VERSION, PATTERN_MODEL_VERSION, PatternFigures, PatternRequest,
    };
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
                active_energy: None,
                budget: None,
                appearance: None,
                ladder: None,
            },
            tilt: TiltWindowEntries {
                max_tilt_deg: 1,
                axes: vec![axis; 4],
            },
        }
    }

    /// A request for the small test scene naming these two model numbers.
    fn ask(model_version: u32, figure_model_version: u32) -> PatternScoreRequest {
        PatternScoreRequest {
            request_id: 5,
            scene: crate::test_support::scene(8, 6),
            model_version,
            figure_model_version,
            tilt_rating_range_deg: 3,
            rock: PatternRequest::rock(),
            second: PatternRequest::second_grid(),
            dark_pocket_min_poses: 10,
        }
    }

    /// The forwarded request carries both of the viewer's numbers, different ones that no
    /// build runs, under the coordinator's id. Fails when one is replaced or they are swapped.
    #[test]
    fn the_forwarded_pattern_request_keeps_its_figure_model() {
        let request = ask(11, 7);
        let ClientMessage::PatternScore(sent) = forwarded(&request, 900) else {
            panic!("a pattern request is forwarded as one");
        };
        assert_eq!(sent.model_version, 11);
        assert_eq!(sent.figure_model_version, 7);
        assert_eq!(sent.request_id, 900);
        assert_eq!(sent.tilt_rating_range_deg, 3);
        assert_eq!(sent.scene, request.scene);
    }

    /// The coordinator itself refuses a request of another model; a current one goes on to
    /// look for a worker (there is none here, so it says so).
    #[test]
    fn a_coordinator_refuses_a_pattern_of_another_model() {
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
        let code = |request: &PatternScoreRequest| {
            let mut wire = crate::test_support::wire::EndingWire::new(Vec::new(), None);
            serve_pattern_score(&mut wire, request, &session, None, &session.timeouts)
                .expect("the reply is written");
            let reply: PatternScoreResponse = crate::test_support::wire::read_reply(
                &mut std::io::Cursor::new(wire.out.as_slice()),
            );
            let PatternScoreResponse::Error(error) = reply else {
                panic!("expected an error, got {reply:?}");
            };
            assert_eq!(error.request_id, Some(5));
            error.code
        };
        let unsupported = error_codes::UNSUPPORTED_REQUEST;
        let current = ask(PATTERN_MODEL_VERSION, FIGURE_MODEL_VERSION);
        assert_eq!(code(&current), error_codes::NO_RENDER_CAPACITY);
        assert_eq!(code(&ask(PATTERN_MODEL_VERSION + 1, 2)), unsupported);
        assert_eq!(code(&ask(PATTERN_MODEL_VERSION, 1)), unsupported);
    }

    /// A worker's figures come back under the viewer's id with every figure untouched, and a worker
    /// error keeps its code but is re-worded.
    #[test]
    fn a_relayed_reply_carries_the_viewers_request_id() {
        let relayed = relabel(
            PatternScoreResponse::Scored(Box::new(result(900))),
            7,
            2,
            RELAY.task,
        );
        assert_eq!(relayed, PatternScoreResponse::Scored(Box::new(result(7))));
        assert_eq!(
            relabel(
                PatternScoreResponse::Cancelled { request_id: 900 },
                7,
                2,
                RELAY.task
            ),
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
            RELAY.task,
        ) else {
            panic!("expected an error");
        };
        assert_eq!(error.code, error_codes::UNSUPPORTED_REQUEST);
        assert_eq!(error.request_id, Some(7));
        assert!(error.message.contains("#2"), "{}", error.message);
    }
}
