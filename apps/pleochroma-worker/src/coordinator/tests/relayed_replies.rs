//! The three analysis requests a coordinator without a render lane forwards whole to one joined
//! worker (tilt curves, RI range, pattern score), end to end over real TLS on loopback with a
//! scripted worker: its one reply is read under the control-frame limit and must answer the
//! forwarded (coordinator-local) request, whatever the worker sends.

use super::{
    fake_workers::{Step, cpu_capability, spawn_fake},
    fixtures::{bundles, coordinator},
    support::{ViewerStream, send, viewer},
};
use crate::test_support::{WAIT, scene, server::wait_for};
use pleochroma::color::metrics::{FIGURE_MODEL_VERSION, PATTERN_MODEL_VERSION, PatternRequest};
use pleochroma_net::{
    framing::{self, MAX_CONTROL_FRAME_LEN},
    messages::{
        ClientMessage, ErrorMsg, PatternScoreRequest, PatternScoreResponse, Progress, ReplyFrame,
        RiRangeRequest, RiRangeResponse, SingleReply, StreamEvent, TiltCurvesRequest,
        TiltCurvesResponse, error_codes, read_single_reply_frame, write_message,
        write_single_reply,
    },
};
use std::{path::Path, sync::Arc};

/// What the scripted worker answers.
#[derive(Clone, Copy)]
enum Mode {
    /// A reply that names the forwarded request.
    Matching,
    /// A reply that names another request (the connection is out of sync).
    OtherId,
    /// A frame that declares one byte more than a control message may be.
    OverLimit,
    /// A stream event (`Progress`) where the reply is awaited.
    StreamFrame,
}

/// The three forwarded request kinds.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Tilt,
    RiRange,
    PatternScore,
}

const KINDS: [Kind; 3] = [Kind::Tilt, Kind::RiRange, Kind::PatternScore];

/// What the viewer got back.
enum Answer {
    /// The worker's `Cancelled` relayed under this id.
    Relabelled(u32),
    /// The coordinator's refusal.
    Refused(ErrorMsg),
}

fn reply_with(tls: &mut ViewerStream, mode: Mode, id: u32, write: impl Fn(&mut ViewerStream, u32)) {
    match mode {
        Mode::Matching => write(tls, id),
        Mode::OtherId => write(tls, id.wrapping_add(1000)),
        Mode::OverLimit => {
            let oversize = vec![0_u8; MAX_CONTROL_FRAME_LEN as usize + 1];
            let _ = framing::write_frame(tls, &oversize);
        }
        Mode::StreamFrame => {
            let progress = Progress {
                request_id: id,
                samples_done: 0,
                rows_done: 0,
            };
            let _ = write_message(tls, &StreamEvent::Progress(progress));
        }
    }
}

/// Reads one single reply of family `T` the way a viewer does.
fn reply_of<T: SingleReply>(client: &mut ViewerStream) -> T {
    match read_single_reply_frame::<_, T>(client).expect("a reply") {
        ReplyFrame::Reply(reply) => reply,
        ReplyFrame::Stream(event) => panic!("a stream event where a reply was expected: {event:?}"),
    }
}

/// Joins a scripted worker that answers every analysis request as `mode` says.
fn spawn_answering(at: (std::net::SocketAddr, &Path), mode: Mode) {
    spawn_fake(
        at,
        "fake-analysis-worker",
        (cpu_capability(), 0),
        move |tls, message| {
            match message {
                ClientMessage::TiltCurvesRequest(request) => {
                    reply_with(tls, mode, request.request_id, |tls, request_id| {
                        let _ =
                            write_single_reply(tls, &TiltCurvesResponse::Cancelled { request_id });
                    });
                }
                ClientMessage::RiRangeRequest(request) => {
                    reply_with(tls, mode, request.request_id, |tls, request_id| {
                        let _ = write_single_reply(tls, &RiRangeResponse::Cancelled { request_id });
                    });
                }
                ClientMessage::PatternScore(request) => {
                    reply_with(tls, mode, request.request_id, |tls, request_id| {
                        let _ = write_single_reply(
                            tls,
                            &PatternScoreResponse::Cancelled { request_id },
                        );
                    });
                }
                _ => {}
            }
            Step::Stay
        },
    );
}

fn ask(client: &mut ViewerStream, kind: Kind, request_id: u32) {
    let scene = scene(8, 6);
    let message = match kind {
        Kind::Tilt => ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
            request_id,
            scene,
            model_version: FIGURE_MODEL_VERSION,
        })),
        Kind::RiRange => ClientMessage::RiRangeRequest(Box::new(RiRangeRequest {
            request_id,
            scene,
            threshold_version: 1,
        })),
        Kind::PatternScore => ClientMessage::PatternScore(Box::new(PatternScoreRequest {
            request_id,
            scene,
            model_version: PATTERN_MODEL_VERSION,
            figure_model_version: FIGURE_MODEL_VERSION,
            tilt_rating_range_deg: 3,
            rock: PatternRequest::rock(),
            second: PatternRequest::second_grid(),
            dark_pocket_min_poses: 10,
        })),
    };
    send(client, &message);
}

fn read_answer(client: &mut ViewerStream, kind: Kind) -> Answer {
    match kind {
        Kind::Tilt => match reply_of::<TiltCurvesResponse>(client) {
            TiltCurvesResponse::Cancelled { request_id } => Answer::Relabelled(request_id),
            TiltCurvesResponse::Error(error) => Answer::Refused(error),
            other @ TiltCurvesResponse::Curves(_) => panic!("unexpected tilt reply {other:?}"),
        },
        Kind::RiRange => match reply_of::<RiRangeResponse>(client) {
            RiRangeResponse::Cancelled { request_id } => Answer::Relabelled(request_id),
            RiRangeResponse::Error(error) => Answer::Refused(error),
            other @ RiRangeResponse::Range(_) => panic!("unexpected RI range reply {other:?}"),
        },
        Kind::PatternScore => match reply_of::<PatternScoreResponse>(client) {
            PatternScoreResponse::Cancelled { request_id } => Answer::Relabelled(request_id),
            PatternScoreResponse::Error(error) => Answer::Refused(error),
            other @ PatternScoreResponse::Scored(_) => {
                panic!("unexpected pattern score reply {other:?}")
            }
        },
    }
}

/// Runs every kind of forwarded request against a worker answering as `mode` says; `check`
/// judges each answer. Every refusal also drops the worker's connection (it is out of sync).
fn run_each_kind(label: &str, mode: Mode, check: impl Fn(Kind, u32, Answer)) {
    let handle = coordinator(label);
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    // Workers that stay joined (a matching reply keeps the connection); a refused one leaves.
    let mut joined = 0;
    for (kind, request_id) in KINDS.into_iter().zip([31_u32, 32, 33]) {
        spawn_answering((handle.worker_addr.unwrap(), &worker_bundle), mode);
        joined += 1;
        assert!(
            wait_for(WAIT, || registry.capacity().workers == joined),
            "{kind:?}"
        );
        ask(&mut client, kind, request_id);
        let answer = read_answer(&mut client, kind);
        if matches!(answer, Answer::Refused(_)) {
            joined -= 1;
            assert!(
                wait_for(WAIT, || registry.capacity().workers == joined),
                "{kind:?}: the out-of-sync worker is dropped"
            );
        }
        check(kind, request_id, answer);
    }
}

/// The control case. A reply that names the forwarded request comes back to the viewer
/// under the viewer's own id, for each of the three kinds.
///
/// Fails when the relay does not relabel the worker's reply.
#[test]
fn a_forwarded_analysis_reply_comes_back_under_the_viewers_id() {
    run_each_kind(
        "relay-matching",
        Mode::Matching,
        |kind, request_id, answer| {
            let Answer::Relabelled(id) = answer else {
                panic!("{kind:?}: the matching reply must be relayed");
            };
            assert_eq!(id, request_id, "{kind:?}");
        },
    );
}

/// A worker's reply that names another request than the forwarded one is refused for
/// every kind: the viewer gets `ALL_WORKERS_LOST` naming its own request and the connection of
/// that worker is dropped, not used again.
///
/// Fails when the reply's id is overwritten without being compared with the local id.
#[test]
fn a_reply_of_another_request_is_refused_end_to_end() {
    run_each_kind(
        "relay-other-id",
        Mode::OtherId,
        |kind, request_id, answer| {
            let Answer::Refused(error) = answer else {
                panic!("{kind:?}: a reply of another request must not be relayed");
            };
            assert_eq!(error.code, error_codes::ALL_WORKERS_LOST, "{kind:?}");
            assert_eq!(error.request_id, Some(request_id), "{kind:?}");
            assert!(
                error.message.contains("answered request"),
                "{kind:?}: {}",
                error.message
            );
        },
    );
}

/// A reply frame over the control-frame limit is refused unread for every kind (the
/// viewer reads the same replies under that limit), and the worker is dropped.
///
/// Fails when the single reply is read under the 512 MiB framing cap instead.
#[test]
fn a_reply_over_the_control_limit_is_refused_end_to_end() {
    run_each_kind(
        "relay-over-limit",
        Mode::OverLimit,
        |kind, request_id, answer| {
            let Answer::Refused(error) = answer else {
                panic!("{kind:?}: an oversize reply must not be relayed");
            };
            assert_eq!(error.code, error_codes::ALL_WORKERS_LOST, "{kind:?}");
            assert_eq!(error.request_id, Some(request_id), "{kind:?}");
            assert!(
                error.message.contains("exceeds max"),
                "{kind:?}: {}",
                error.message
            );
        },
    );
}

/// NC-reply-families: a stream event from the joined worker where the reply is awaited (a
/// stale `Progress`, whose bytes read as an `Error` reply before the tag) discards the worker
/// and the viewer gets `ALL_WORKERS_LOST` naming the stray event, for every kind.
#[test]
fn a_stream_frame_from_the_worker_discards_it_and_the_viewer_gets_all_workers_lost() {
    run_each_kind(
        "relay-stream-frame",
        Mode::StreamFrame,
        |kind, request_id, answer| {
            let Answer::Refused(error) = answer else {
                panic!("{kind:?}: a stream event must not be relayed as a reply");
            };
            assert_eq!(error.code, error_codes::ALL_WORKERS_LOST, "{kind:?}");
            assert_eq!(error.request_id, Some(request_id), "{kind:?}");
            assert!(
                error.message.contains("Progress"),
                "{kind:?}: {}",
                error.message
            );
        },
    );
}
