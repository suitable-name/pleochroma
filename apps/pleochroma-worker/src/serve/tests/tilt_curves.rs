//! `TILT_CURVES`: the handler's own behaviour (validation, the lighting standard, frosting,
//! `CANCEL`, the read timeout), the `CANCEL` poll's answers to what else arrives, and the
//! connection serving a later `LibraryRequest`.

use super::fixtures::{DuplexHalf, connect_client, test_db, tiny_scene};
use crate::{
    serve::{
        CancelPoll, connection::LibraryMode, handle_connection, handle_tilt_curves_request,
        poll_for_cancel,
    },
    stream_emit::TimeoutRead,
};
use pleochroma::{color::metrics::FIGURE_MODEL_VERSION, optics::raytracer::LightingPreset};
use pleochroma_net::{
    SceneState, handshake,
    messages::{
        AxisTiltCurves, Cancel, ClientMessage, ErrorMsg, TILT_CURVE_AXIS_COUNT, TiltCurvesRequest,
        TiltCurvesResponse, TiltCurvesResult, error_codes, read_message, write_message,
    },
};
use std::{
    io::{Cursor, Read, Write},
    net::TcpListener,
    sync::OnceLock,
    time::Duration,
};

/// The handler on a connection with no library: these tests exercise the analysis itself.
fn handle<S: Read + Write + TimeoutRead + crate::stream_emit::TimeoutWrite>(
    stream: &mut S,
    request: &TiltCurvesRequest,
) -> Result<(), pleochroma_net::messages::NetError> {
    handle_tilt_curves_request(
        stream,
        request,
        None,
        &crate::serve::ConnectionTimeouts::default(),
    )
}

/// The poll as a live pass makes it, which refuses a library request.
fn poll<S: Read + Write + TimeoutRead + crate::stream_emit::TimeoutWrite>(
    stream: &mut S,
    request_id: u32,
) -> Result<CancelPoll, pleochroma_net::messages::NetError> {
    let timeouts = crate::serve::ConnectionTimeouts::default();
    poll_for_cancel(
        stream,
        request_id,
        LibraryMode::Refuse,
        &timeouts.replies(timeouts.request_write),
    )
}

fn read_response(out: &[u8]) -> TiltCurvesResponse {
    crate::test_support::wire::read_reply(&mut Cursor::new(out.to_vec()))
}

fn cancel_bytes(request_id: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_message(&mut bytes, &ClientMessage::Cancel(Cancel { request_id })).unwrap();
    bytes
}

/// The curves a worker computes for `scene`.
fn curves_of(scene: SceneState) -> Box<TiltCurvesResult> {
    let request = TiltCurvesRequest {
        request_id: 3,
        scene,
        model_version: FIGURE_MODEL_VERSION,
    };
    let mut duplex = DuplexHalf::new(Vec::new());
    handle(&mut duplex, &request).unwrap();
    match read_response(&duplex.out) {
        TiltCurvesResponse::Curves(result) => result,
        other => panic!("expected TiltCurvesResponse::Curves, got {other:?}"),
    }
}

/// The curves of the plain test scene, swept once for every test that compares against them.
fn polished() -> &'static TiltCurvesResult {
    static POLISHED: OnceLock<Box<TiltCurvesResult>> = OnceLock::new();
    POLISHED.get_or_init(|| curves_of(tiny_scene()))
}

/// The plain geometry sweep of axis 0 of `scene`, on one thread.
fn plain_axis_zero(scene: &SceneState) -> AxisTiltCurves {
    let (brilliance, extinction, windowing) =
        pleochroma::color::metrics::evaluate_full_axis_profile_at_azimuth_geom_threaded(
            pleochroma::geometry::StoneGeometry::planes_only(&scene.planes),
            &scene.material,
            pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG[0],
            Some(1),
        );
    AxisTiltCurves::from_arrays(brilliance, extinction, windowing)
}

#[test]
fn rejects_an_invalid_scene_with_the_shared_validation_failed_code() {
    let mut scene = tiny_scene();
    scene.planes.clear(); // fails validate_scene: planes must not be empty
    let request = TiltCurvesRequest {
        request_id: 1,
        scene,
        model_version: FIGURE_MODEL_VERSION,
    };
    let mut duplex = DuplexHalf::new(Vec::new());

    handle(&mut duplex, &request).unwrap();

    match read_response(&duplex.out) {
        TiltCurvesResponse::Error(ErrorMsg {
            code,
            message,
            request_id,
        }) => {
            assert_eq!(code, crate::serve::connection::VALIDATION_FAILED_CODE);
            assert_eq!(request_id, Some(1));
            assert!(message.contains("planes"), "{message}");
        }
        other => panic!("expected TiltCurvesResponse::Error, got {other:?}"),
    }
}

#[test]
fn a_matching_cancel_already_on_the_wire_is_honored() {
    let request = TiltCurvesRequest {
        request_id: 5,
        scene: tiny_scene(),
        model_version: FIGURE_MODEL_VERSION,
    };
    // Already sitting in the input buffer; the first poll must catch it.
    let mut duplex = DuplexHalf::new(cancel_bytes(5));

    handle(&mut duplex, &request).unwrap();

    assert_eq!(
        read_response(&duplex.out),
        TiltCurvesResponse::Cancelled { request_id: 5 }
    );
}

#[test]
fn a_cancel_for_a_different_request_id_is_ignored_and_the_request_completes() {
    let request = TiltCurvesRequest {
        request_id: 5,
        scene: tiny_scene(),
        model_version: FIGURE_MODEL_VERSION,
    };
    let mut duplex = DuplexHalf::new(cancel_bytes(999));

    handle(&mut duplex, &request).unwrap();

    match read_response(&duplex.out) {
        TiltCurvesResponse::Curves(result) => {
            assert_eq!(result.request_id, 5);
            assert_eq!(result.axes.len(), TILT_CURVE_AXIS_COUNT);
        }
        other => panic!("expected TiltCurvesResponse::Curves, got {other:?}"),
    }
}

#[test]
fn a_closed_connection_writes_nothing() {
    let request = TiltCurvesRequest {
        request_id: 1,
        scene: tiny_scene(),
        model_version: FIGURE_MODEL_VERSION,
    };
    let mut duplex = DuplexHalf::hung_up();

    handle(&mut duplex, &request).unwrap();

    assert!(
        duplex.out.is_empty(),
        "a peer that already closed the connection gets no reply written"
    );
}

/// A polished scene is swept exactly as the plain-geometry sweep does (an empty finish list
/// changes nothing), and the frosting of the scene -- the girdle toggle or authored frosted
/// planes -- reaches the sweep: the curves of a frosted scene differ.
#[test]
fn a_frosted_scene_gets_different_curves_than_the_polished_one() {
    let scene = tiny_scene();
    assert_eq!(
        polished().axes[0],
        plain_axis_zero(&scene),
        "a polished scene is the plain sweep"
    );

    let mut girdle = tiny_scene();
    girdle.girdle_frosted = true;
    assert_ne!(
        curves_of(girdle).axes,
        polished().axes,
        "a frosted girdle changes the curves"
    );

    let mut authored = tiny_scene();
    authored.frosted_planes = (0..u32::try_from(authored.planes.len()).unwrap()).collect();
    assert_ne!(
        curves_of(authored).axes,
        polished().axes,
        "authored frosting changes the curves"
    );
}

/// The curves are scored under the grading standard whatever lighting the scene carries:
/// the lighting preset, the light pose and the exposure of the request change
/// nothing, and the result is the standard sweep. Under the scene's own lighting a client with
/// other preview lighting would store non-standard curves as standard ones.
#[test]
fn the_curves_are_scored_under_the_grading_standard_whatever_the_scenes_lighting() {
    let scene = tiny_scene();
    let standard = plain_axis_zero(&scene);
    assert_eq!(polished().axes[0], standard, "the plain scene's lighting");

    let mut other_lighting = tiny_scene();
    other_lighting.lighting_preset = LightingPreset::IsoHemisphere;
    other_lighting.exposure = 3.0;
    other_lighting.light_yaw = 2.1;
    other_lighting.light_pitch = 0.2;
    assert_eq!(
        curves_of(other_lighting).axes[0],
        standard,
        "the sweep ran under the scene's lighting, not the standard"
    );
}

/// The sweep asks `keep_going` before every pose, so an answer of `false` at the very last pose of
/// the last axis ends it: a `CANCEL` during the last axis is seen (a check per axis would run that
/// axis to its end and return the curves). Without a stop the sweep gives the handler's curves.
#[test]
fn a_cancel_during_the_last_pose_of_the_last_axis_stops_the_sweep() {
    use pleochroma::{
        color::metrics::{EVALUATIONS_PER_AXIS, FinishedStone, PROFILE_AZIMUTHS_DEG, StoneOutline},
        geometry::StoneGeometry,
    };
    let scene = tiny_scene();
    let finishes = crate::render_core::resolve_facet_finishes(&scene);
    let outline = StoneOutline::measure(&scene.planes);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: &scene.planes,
            tools: &scene.tools,
        },
        &finishes,
    )
    .with_outline(&outline);
    let azimuths = [PROFILE_AZIMUTHS_DEG[0], PROFILE_AZIMUTHS_DEG[1]];
    let last_pose = azimuths.len() * EVALUATIONS_PER_AXIS;

    let mut asked = 0;
    let stopped = crate::serve::tilt::sweep_axes(stone, &scene.material, &azimuths, 1, &mut || {
        asked += 1;
        asked < last_pose
    })
    .expect("the pose workers start");
    assert!(
        stopped.is_none(),
        "the cancel in the last axis was not seen"
    );
    assert_eq!(asked, last_pose, "every pose before it was asked");

    let uninterrupted =
        crate::serve::tilt::sweep_axes(stone, &scene.material, &azimuths, 1, &mut || true)
            .expect("the pose workers start")
            .expect("a sweep nothing stops finishes");
    assert_eq!(uninterrupted.as_slice(), &polished().axes[..2]);
}

/// The reply of the worker to `request`, and how many sweeps it started.
fn served(request: &TiltCurvesRequest) -> (TiltCurvesResponse, usize) {
    let mut duplex = DuplexHalf::new(Vec::new());
    let (served, measured) =
        crate::serve::analysis::measurement_count(|| handle(&mut duplex, request));
    served.unwrap();
    (read_response(&duplex.out), measured)
}

/// The error a response carries, and its id checked.
fn refusal_of(response: TiltCurvesResponse, request_id: u32) -> ErrorMsg {
    let TiltCurvesResponse::Error(error) = response else {
        panic!("expected a refusal, got {response:?}");
    };
    assert_eq!(error.request_id, Some(request_id));
    error
}

/// A request of the old figure model is refused as unsupported, with both numbers.
#[test]
fn an_old_model_request_gets_unsupported_request() {
    let request = TiltCurvesRequest {
        request_id: 41,
        scene: tiny_scene(),
        model_version: 1,
    };
    let mut duplex = DuplexHalf::new(Vec::new());

    handle(&mut duplex, &request).unwrap();

    let error = refusal_of(read_response(&duplex.out), 41);
    assert_eq!(error.code, error_codes::UNSUPPORTED_REQUEST);
    assert_eq!(
        error.message,
        "the request is for figure model 1, this build runs model 2"
    );
}

/// The model is checked before the scene, and nothing is swept for a refused request. A
/// request of this worker's own model is judged by its scene. Fails when the scene is
/// validated first.
#[test]
fn model_rejection_precedes_work() {
    let mut bad = tiny_scene();
    bad.planes.clear();
    let request = |model_version: u32, scene: SceneState| TiltCurvesRequest {
        request_id: 42,
        scene,
        model_version,
    };

    let (reply, swept) = served(&request(1, bad.clone()));
    assert_eq!(refusal_of(reply, 42).code, error_codes::UNSUPPORTED_REQUEST);
    assert_eq!(swept, 0);

    let (reply, swept) = served(&request(2, bad));
    assert_eq!(
        refusal_of(reply, 42).code,
        crate::serve::connection::VALIDATION_FAILED_CODE
    );
    assert_eq!(swept, 0);

    let (reply, swept) = served(&request(2, tiny_scene()));
    assert!(matches!(reply, TiltCurvesResponse::Curves(_)), "{reply:?}");
    assert_eq!(swept, 1);
}

/// The reply holds, sample for sample, the curves of the all-axes sweep the tilt dialog
/// runs, under the grading standard whatever the scene's lighting; the table-up sample has the
/// same bits on all four axes. Fails when an axis is swept at another azimuth or light.
#[test]
fn the_reply_equals_the_all_axes_sweep_bit_for_bit() {
    use pleochroma::{
        color::metrics::{FinishedStone, evaluate_all_axes_profiles_stepped_finished_threaded},
        geometry::StoneGeometry,
    };
    let scene = tiny_scene();
    let finishes = crate::render_core::resolve_facet_finishes(&scene);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: &scene.planes,
            tools: &scene.tools,
        },
        &finishes,
    );
    let profiles = evaluate_all_axes_profiles_stepped_finished_threaded(
        stone,
        &scene.material,
        Some(1),
        &mut |_| true,
    )
    .expect("the pose workers start")
    .expect("a sweep nothing stops finishes");
    let expected: Vec<AxisTiltCurves> = profiles
        .iter()
        .map(|axis| AxisTiltCurves::from_arrays(axis.brilliance, axis.extinction, axis.windowing))
        .collect();

    let reply = polished();
    assert_eq!(reply.axes.as_slice(), expected.as_slice());
    let samples: usize = reply
        .axes
        .iter()
        .map(|axis| {
            axis.brilliance_pct.len() + axis.extinction_pct.len() + axis.windowing_pct.len()
        })
        .sum();
    assert_eq!(samples, 2172);
    let poles = |axis: &AxisTiltCurves| {
        [
            axis.brilliance_pct[90].to_bits(),
            axis.extinction_pct[90].to_bits(),
            axis.windowing_pct[90].to_bits(),
        ]
    };
    for axis in &reply.axes {
        assert_eq!(poles(axis), poles(&reply.axes[0]));
    }

    let mut other_lighting = tiny_scene();
    other_lighting.lighting_preset = LightingPreset::Daylight;
    other_lighting.exposure = 3.0;
    assert_eq!(
        curves_of(other_lighting).axes.as_slice(),
        expected.as_slice()
    );
}

/// The pose of a scene plays no role: the curves are those of the stone as designed.
#[test]
fn a_posed_scene_gets_the_curves_of_the_stone_as_designed() {
    let mut posed = tiny_scene();
    posed.stone_pose = [30.0, 200.0, 10.0];
    assert_eq!(curves_of(posed).axes, polished().axes);
}

/// Pins that `poll_for_cancel` tolerates a `WriteZero` (which a real TLS stream can surface for a
/// socket timeout even from a read) exactly like `WouldBlock`/`TimedOut`, rather than tearing the
/// connection down.
struct WriteZeroOnFirstRead;

impl Read for WriteZeroOnFirstRead {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            std::io::ErrorKind::WriteZero,
            "scripted: TLS complete_io() swallowed an inner write timeout",
        ))
    }
}

impl TimeoutRead for WriteZeroOnFirstRead {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::stream_emit::TimeoutWrite for WriteZeroOnFirstRead {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl Write for WriteZeroOnFirstRead {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A `PING` that arrives during an analysis request gets its `PONG`: the peer's liveness check
/// must not declare the worker dead in the middle of a computation.
#[test]
fn a_ping_pipelined_during_an_analysis_request_gets_its_pong() {
    let mut bytes = Vec::new();
    write_message(&mut bytes, &ClientMessage::Ping { nonce: 8 }).unwrap();
    let mut duplex = DuplexHalf::new(bytes);

    let polled = poll(&mut duplex, 1).unwrap();

    assert!(matches!(polled, CancelPoll::Pending));
    let (event, _) =
        pleochroma_net::messages::read_stream_event(&mut Cursor::new(duplex.out)).unwrap();
    assert_eq!(
        event,
        pleochroma_net::messages::StreamEvent::Pong { nonce: 8 }
    );
}

/// A request pipelined behind an analysis request is refused in the envelope its client reads,
/// with `REQUEST_IN_FLIGHT` and its own id, not dropped.
#[test]
fn a_request_pipelined_during_an_analysis_request_is_refused_with_its_id() {
    let mut bytes = Vec::new();
    write_message(
        &mut bytes,
        &ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
            request_id: 77,
            scene: tiny_scene(),
            model_version: FIGURE_MODEL_VERSION,
        })),
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(bytes);

    let polled = poll(&mut duplex, 1).unwrap();

    assert!(matches!(polled, CancelPoll::Pending));
    match read_response(&duplex.out) {
        TiltCurvesResponse::Error(error) => {
            assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
            assert_eq!(error.request_id, Some(77));
        }
        other => panic!("expected TiltCurvesResponse::Error, got {other:?}"),
    }
}

/// A library request met by the poll of a live pass is refused with `REQUEST_IN_FLIGHT`, and one
/// met by an analysis request is served: the two modes of `LibraryMode`.
#[test]
fn a_library_request_is_refused_by_a_live_pass_poll() {
    let mut bytes = Vec::new();
    write_message(
        &mut bytes,
        &ClientMessage::Library(Box::new(
            pleochroma_net::library::LibraryRequest::FilterOptions,
        )),
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(bytes);

    let polled = poll(&mut duplex, 1).unwrap();

    assert!(matches!(polled, CancelPoll::Pending));
    let response: pleochroma_net::library::LibraryResponse =
        read_message(&mut Cursor::new(duplex.out)).unwrap();
    match response {
        pleochroma_net::library::LibraryResponse::Error(error) => {
            assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
        }
        other => panic!("expected the refusal, got {other:?}"),
    }
}

#[test]
fn poll_for_cancel_tolerates_a_write_zero_on_the_first_byte() {
    let mut stream = WriteZeroOnFirstRead;
    let result = poll(&mut stream, 1);
    assert!(
        matches!(result, Ok(CancelPoll::Pending)),
        "a WriteZero on the very first read must be tolerated as \"nothing pending yet\", not a \
         fatal protocol error"
    );
}

/// A library request pipelined behind an analysis request is served at once (a
/// `LibraryResponse`, never `REQUEST_IN_FLIGHT`), and the analysis still completes after it.
#[test]
fn a_library_request_during_an_analysis_request_is_served_and_the_analysis_completes() {
    let mut input = Vec::new();
    pleochroma_net::messages::write_message(&mut input, &handshake::local_hello()).unwrap();
    pleochroma_net::messages::write_message(
        &mut input,
        &ClientMessage::TiltCurvesRequest(Box::new(pleochroma_net::messages::TiltCurvesRequest {
            request_id: 1,
            scene: tiny_scene(),
            model_version: FIGURE_MODEL_VERSION,
        })),
    )
    .unwrap();
    pleochroma_net::messages::write_message(
        &mut input,
        &ClientMessage::Library(Box::new(
            pleochroma_net::library::LibraryRequest::FilterOptions,
        )),
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);

    handle_connection(&mut duplex, 2, &test_db()).unwrap();

    let mut out = Cursor::new(duplex.out);
    let _welcome: pleochroma_net::messages::Welcome =
        pleochroma_net::messages::read_message(&mut out).unwrap();
    let library: pleochroma_net::library::LibraryResponse =
        pleochroma_net::messages::read_message(&mut out).unwrap();
    assert!(
        matches!(
            library,
            pleochroma_net::library::LibraryResponse::FilterOptions { .. }
        ),
        "{library:?}"
    );
    let tilt: pleochroma_net::messages::TiltCurvesResponse =
        crate::test_support::wire::read_reply(&mut out);
    assert!(
        matches!(
            tilt,
            pleochroma_net::messages::TiltCurvesResponse::Curves(_)
        ),
        "{tilt:?}"
    );
}

/// A connection serves a `LibraryRequest` sent only after the reply to a `TILT_CURVES` request.
///
/// Runs over a real loopback `TcpStream`, because the `DuplexHalf` doubles cannot time out a
/// read, and sends the second message only after the first reply, so it cannot already be
/// buffered. Fails when the analysis leaves the connection unable to read the next request (the
/// restore itself is pinned in `analysis.rs`).
#[test]
fn a_connection_serves_a_library_request_after_a_tilt_curves_reply_over_a_real_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let server = crate::blocks::thread_start::spawn_named("test-tilt-server", move || {
        let (stream, _) = listener.accept().unwrap();
        handle_connection(stream, 2, &test_db()).unwrap();
    })
    .expect("the server thread starts");

    let mut client = connect_client(addr);
    pleochroma_net::messages::write_message(&mut client, &handshake::local_hello()).unwrap();
    let welcome: pleochroma_net::messages::Welcome =
        pleochroma_net::messages::read_message(&mut client).unwrap();
    assert!(welcome.tilt_curves);

    let tilt_request = pleochroma_net::messages::TiltCurvesRequest {
        request_id: 1,
        scene: tiny_scene(),
        model_version: FIGURE_MODEL_VERSION,
    };
    pleochroma_net::messages::write_message(
        &mut client,
        &ClientMessage::TiltCurvesRequest(Box::new(tilt_request)),
    )
    .unwrap();
    let tilt_response: pleochroma_net::messages::TiltCurvesResponse =
        crate::test_support::wire::read_reply(&mut client);
    assert!(
        matches!(
            tilt_response,
            pleochroma_net::messages::TiltCurvesResponse::Curves(_)
        ),
        "{tilt_response:?}"
    );

    // Sent only after the TILT_CURVES reply, so it cannot already be buffered.
    pleochroma_net::messages::write_message(
        &mut client,
        &ClientMessage::Library(Box::new(
            pleochroma_net::library::LibraryRequest::FilterOptions,
        )),
    )
    .unwrap();
    let library_response: pleochroma_net::library::LibraryResponse =
        pleochroma_net::messages::read_message(&mut client).unwrap();
    assert!(
        matches!(
            library_response,
            pleochroma_net::library::LibraryResponse::FilterOptions { .. }
        ),
        "{library_response:?}"
    );

    drop(client);
    server.join().unwrap();
}
