//! The zones of a zoned material reach a tilt-curves, RI-range or pattern-score request.
//!
//! A zoned material serialises WITHOUT its zones, so the client sends them ahead as a
//! `ZoningPayload`; before this fix those three requests dropped it and the worker measured the
//! base material. Runs through the real connection loop.
//!
//! The tests compare the material reaching each computation with and without a zoning payload.
//! The answers themselves cannot show the zones: tilt curves are geometric, the pattern figures
//! tone their paths with the base tensor and the RI range reads the stone and its index only, so
//! a zoned stone and its base material give the same ones.

use super::fixtures::{DuplexHalf, test_db, tiny_scene};
use crate::{
    serve::{
        handle_connection, handle_ri_range_request, handle_tilt_curves_request,
        pattern_score::{SCORE_THREADS, measure_request},
    },
    stream_emit::{TimeoutRead, TimeoutWrite},
    test_support::zoned_material,
};
use pleochroma::{
    color::metrics::{FIGURE_MODEL_VERSION, PATTERN_MODEL_VERSION, PatternRequest},
    optics::materials::AbsorptionUnit,
};
use pleochroma_editor::ri_range::THRESHOLD_VERSION;
use pleochroma_net::{
    SceneState,
    client::{
        send_pattern_score_request_for_peer, send_ri_range_request_for_peer,
        send_tilt_curves_request_for_peer,
    },
    framing, handshake,
    messages::{
        ClientMessage, FinalImageRequest, FinalOutput, PatternScoreRequest, PatternScoreResponse,
        RiRangeRequest, RiRangeResponse, StreamEvent, TiltCurvesRequest, TiltCurvesResponse,
        WireColorSpace, ZoningPayload, error_codes, read_stream_event, write_hello_message,
        write_message, write_zoning_payload,
    },
};
use std::{
    io::{Cursor, Read, Write},
    sync::atomic::AtomicBool,
};

fn zoned_scene() -> SceneState {
    SceneState {
        material: zoned_material(),
        ..tiny_scene()
    }
}

const fn tilt_request(request_id: u32, scene: SceneState) -> TiltCurvesRequest {
    TiltCurvesRequest {
        request_id,
        scene,
        model_version: FIGURE_MODEL_VERSION,
    }
}

const fn ri_request(request_id: u32, scene: SceneState) -> RiRangeRequest {
    RiRangeRequest {
        request_id,
        scene,
        threshold_version: THRESHOLD_VERSION,
    }
}

/// The production grids shrunk to 16 cells and a 3 degree window, as in `pattern_score` tests.
const fn pattern_request(request_id: u32, scene: SceneState) -> PatternScoreRequest {
    PatternScoreRequest {
        request_id,
        scene,
        model_version: PATTERN_MODEL_VERSION,
        figure_model_version: FIGURE_MODEL_VERSION,
        tilt_rating_range_deg: 3,
        rock: PatternRequest {
            grid: 16,
            ..PatternRequest::rock()
        },
        second: PatternRequest {
            grid: 16,
            ..PatternRequest::second_grid()
        },
        dark_pocket_min_poses: 10,
    }
}

/// A zoning `HELLO`, then `build` writes the rest; returns the reply with the `WELCOME` read.
fn run(build: impl FnOnce(&mut Vec<u8>)) -> Cursor<Vec<u8>> {
    let mut input = Vec::new();
    write_hello_message(&mut input, &handshake::local_hello_zoning()).unwrap();
    build(&mut input);
    let mut duplex = DuplexHalf::new(input);
    handle_connection(&mut duplex, 2, &test_db()).unwrap();
    let mut out = Cursor::new(duplex.out);
    framing::read_frame(&mut out).expect("the WELCOME");
    out
}

/// The base tensor stays the same on both trips. Only the first measurement should
/// have the full ordered set of zones, including its shapes and absorption tensors.
fn compare_measured_materials(
    mut scene: SceneState,
    send_request: impl Fn(&mut Vec<u8>, SceneState),
) -> Cursor<Vec<u8>> {
    let measure = |scene| {
        crate::serve::analysis::measured_material(|| run(|input| send_request(input, scene)))
    };
    let (reply, zoned) = measure(scene.clone());
    let expected = scene.material.zoning.take().expect("zoned fixture");
    assert_eq!(
        expected.zones.len(),
        1,
        "the fixture has one half-space zone"
    );
    assert_eq!(zoned.zoning.as_ref(), Some(&expected));
    let (_, base) = measure(scene);
    assert!(base.zoning.is_none());
    assert_eq!(base.absorption, expected.base.tensor);
    assert_eq!(zoned.absorption, base.absorption);
    reply
}

/// A zoned pattern score over the wire is the local measure of the zoned stone.
#[test]
fn a_zoned_pattern_score_equals_the_local_measure() {
    let ask = pattern_request(61, zoned_scene());
    let mut out = compare_measured_materials(ask.scene.clone(), |input, scene| {
        send_pattern_score_request_for_peer(input, &pattern_request(ask.request_id, scene), true)
            .unwrap();
    });
    let PatternScoreResponse::Scored(result) = crate::test_support::wire::read_reply(&mut out)
    else {
        panic!("expected the figures");
    };
    let measure = |request: &PatternScoreRequest| {
        measure_request(request, SCORE_THREADS, &AtomicBool::new(false))
            .expect("nothing cancelled the work")
    };
    assert_eq!(*result, measure(&ask), "the wire carried the zoned figures");
}

/// A zoned scene's RI range over the wire is the local one: the range reads the stone and its
/// index only, never the zones, so this pins the transport and not any zone effect.
#[test]
fn the_ri_range_of_a_zoned_scene_over_the_wire_equals_the_local_one_and_ignores_the_zones() {
    let ask = ri_request(62, zoned_scene());
    let mut out = run(|input| send_ri_range_request_for_peer(input, &ask, true).unwrap());
    let wire: RiRangeResponse = crate::test_support::wire::read_reply(&mut out);
    let mut local = DuplexHalf::new(Vec::new());
    handle_ri_range_request(
        &mut local,
        &ask,
        None,
        &crate::serve::ConnectionTimeouts::default(),
    )
    .unwrap();
    let local: RiRangeResponse = crate::test_support::wire::read_reply(&mut Cursor::new(local.out));
    assert!(matches!(wire, RiRangeResponse::Range(_)), "{wire:?}");
    assert_eq!(wire, local);
}

/// The RI-range handler traces the material with the zones the client sent ahead. Fails when
/// the zones are not attached before the trace.
#[test]
fn a_zoned_ri_range_request_reaches_the_trace_with_its_zones() {
    let ask = ri_request(69, zoned_scene());
    let mut out = compare_measured_materials(ask.scene.clone(), |input, scene| {
        send_ri_range_request_for_peer(input, &ri_request(ask.request_id, scene), true).unwrap();
    });
    let wire: RiRangeResponse = crate::test_support::wire::read_reply(&mut out);
    assert!(matches!(wire, RiRangeResponse::Range(_)), "{wire:?}");
}

/// Zoned tilt curves over the wire are the local curves of the zoned stone.
#[test]
fn zoned_tilt_curves_equal_the_local_ones() {
    let ask = tilt_request(63, zoned_scene());
    let mut out = compare_measured_materials(ask.scene.clone(), |input, scene| {
        send_tilt_curves_request_for_peer(input, &tilt_request(ask.request_id, scene), true)
            .unwrap();
    });
    let wire: TiltCurvesResponse = crate::test_support::wire::read_reply(&mut out);
    let local_of = |request: &TiltCurvesRequest| {
        let mut duplex = DuplexHalf::new(Vec::new());
        handle_tilt_curves_request(
            &mut duplex,
            request,
            None,
            &crate::serve::ConnectionTimeouts::default(),
        )
        .unwrap();
        crate::test_support::wire::read_reply::<_, TiltCurvesResponse>(&mut Cursor::new(duplex.out))
    };
    assert!(matches!(wire, TiltCurvesResponse::Curves(_)), "{wire:?}");
    assert_eq!(wire, local_of(&ask), "the wire carried the zoned curves");
}

/// Each of the three analysis handlers attaches the zones it was sent
/// before it validates the scene. The measuring handlers reach their computation with the
/// zoned material; the RI range, which reads no zones, refuses a payload that does not fit.
/// Fails when one handler drops the payload.
#[test]
fn all_three_analysis_handlers_attach_the_zones_they_were_sent() {
    compare_measured_materials(zoned_scene(), |input, scene| {
        send_tilt_curves_request_for_peer(input, &tilt_request(71, scene), true).unwrap();
    });
    compare_measured_materials(zoned_scene(), |input, scene| {
        send_pattern_score_request_for_peer(input, &pattern_request(72, scene), true).unwrap();
    });
    let mut out = run_with_a_bad_payload(73, |scene| {
        ClientMessage::RiRangeRequest(Box::new(ri_request(73, scene)))
    });
    let RiRangeResponse::Error(error) = crate::test_support::wire::read_reply(&mut out) else {
        panic!("expected the RI-range refusal");
    };
    assert_refused_for_its_zones(&error, 73);
}

/// Writes the zones of a zoned scene under `request_id`, then the request `build` makes from a
/// scene whose material is switched to a unit the zones cannot apply to: the payload does not fit.
fn run_with_a_bad_payload(
    request_id: u32,
    build: impl FnOnce(SceneState) -> ClientMessage,
) -> Cursor<Vec<u8>> {
    let mut scene = zoned_scene();
    let payload = ZoningPayload::for_scene(request_id, &scene).unwrap();
    scene.material.absorption_unit = AbsorptionUnit::ModelUnit;
    run(|input| {
        write_zoning_payload(input, &payload).unwrap();
        write_message(input, &build(scene)).unwrap();
    })
}

fn assert_refused_for_its_zones(error: &pleochroma_net::messages::ErrorMsg, request_id: u32) {
    assert_eq!(error.code, error_codes::VALIDATION_FAILED);
    assert_eq!(error.request_id, Some(request_id));
    assert!(
        error.message.contains("per-millimeter"),
        "{}",
        error.message
    );
}

/// A payload that does not fit the scene refuses the request, in its own reply envelope, before
/// anything is measured.
#[test]
fn a_payload_that_does_not_fit_refuses_each_analysis_request() {
    let mut out = run_with_a_bad_payload(64, |scene| {
        ClientMessage::TiltCurvesRequest(Box::new(tilt_request(64, scene)))
    });
    let TiltCurvesResponse::Error(error) = crate::test_support::wire::read_reply(&mut out) else {
        panic!("expected the tilt-curves refusal");
    };
    assert_refused_for_its_zones(&error, 64);

    let mut out = run_with_a_bad_payload(65, |scene| {
        ClientMessage::RiRangeRequest(Box::new(ri_request(65, scene)))
    });
    let RiRangeResponse::Error(error) = crate::test_support::wire::read_reply(&mut out) else {
        panic!("expected the RI-range refusal");
    };
    assert_refused_for_its_zones(&error, 65);

    let mut out = run_with_a_bad_payload(66, |scene| {
        ClientMessage::PatternScore(Box::new(pattern_request(66, scene)))
    });
    let PatternScoreResponse::Error(error) = crate::test_support::wire::read_reply(&mut out) else {
        panic!("expected the pattern-score refusal");
    };
    assert_refused_for_its_zones(&error, 66);
}

/// A connection whose peer sends `first`, and `later` only once the server has written its
/// `WELCOME` and one reply: a client that waits for each answer before it asks again, as the
/// connection requires (a request that arrives while another is in flight is refused).
struct AnswerGatedDuplex {
    first: DuplexHalf,
    later: Cursor<Vec<u8>>,
}

impl AnswerGatedDuplex {
    /// Whether the `WELCOME` and the first reply are written.
    fn answered(&self) -> bool {
        let mut written = Cursor::new(self.first.out.as_slice());
        (0..2).all(|_| framing::read_frame(&mut written).is_ok())
    }
}

impl Read for AnswerGatedDuplex {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // What the first part says once it is spent: end of file, or "nothing yet".
        let spent = match self.first.read(buf) {
            Ok(0) => Ok(0),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Err(error),
            other => return other,
        };
        if self.answered() {
            let n = self.later.read(buf)?;
            if n > 0 {
                return Ok(n);
            }
        }
        spent
    }
}

impl Write for AnswerGatedDuplex {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.first.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.first.flush()
    }
}

impl TimeoutRead for AnswerGatedDuplex {
    fn set_read_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.first.set_read_timeout(duration)
    }
}

impl TimeoutWrite for AnswerGatedDuplex {
    fn set_write_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.first.set_write_timeout(duration)
    }
}

/// The analysis request that follows a zoning payload claims it (`zoning::discard` or
/// the attach), so a second request with the same id gets no foreign zones: it is answered as
/// the plain stone is, exactly as a local call answers it. Fails when an analysis request leaves
/// the payload in the stash. The second request is sent once the first is answered.
#[test]
fn a_zoning_payload_ahead_of_an_analysis_request_is_claimed_by_it() {
    let zones = ZoningPayload::for_scene(68, &zoned_scene()).unwrap();
    let ri_range = |scene| ClientMessage::RiRangeRequest(Box::new(ri_request(68, scene)));
    let mut first = Vec::new();
    write_hello_message(&mut first, &handshake::local_hello_zoning()).unwrap();
    write_zoning_payload(&mut first, &zones).unwrap();
    write_message(&mut first, &ri_range(zoned_scene())).unwrap();
    let mut later = Vec::new();
    write_message(&mut later, &ri_range(tiny_scene())).unwrap();
    let mut duplex = AnswerGatedDuplex {
        first: DuplexHalf::new(first),
        later: Cursor::new(later),
    };
    handle_connection(&mut duplex, 2, &test_db()).unwrap();
    let mut out = Cursor::new(duplex.first.out);
    framing::read_frame(&mut out).expect("the WELCOME");
    let first: RiRangeResponse = crate::test_support::wire::read_reply(&mut out);
    let second: RiRangeResponse = crate::test_support::wire::read_reply(&mut out);
    assert!(matches!(first, RiRangeResponse::Range(_)), "{first:?}");
    let mut local = DuplexHalf::new(Vec::new());
    handle_ri_range_request(
        &mut local,
        &ri_request(68, tiny_scene()),
        None,
        &crate::serve::ConnectionTimeouts::default(),
    )
    .unwrap();
    let local: RiRangeResponse = crate::test_support::wire::read_reply(&mut Cursor::new(local.out));
    assert_eq!(
        second, local,
        "the first request left its zones for the next"
    );
}

/// A payload addressed to a request id that does not claim it is dropped when that request ends:
/// the zones sent for a refused final image do not reach a later request that reuses the id.
#[test]
fn an_unclaimed_payload_is_dropped_when_its_request_ends() {
    let scene = zoned_scene();
    let zones = ZoningPayload::for_scene(67, &scene).unwrap();
    let final_image = FinalImageRequest {
        request_id: 67,
        scene: scene.clone(),
        first_sample: 0,
        samples: 4,
        width: scene.width,
        height: scene.height,
        color_space: WireColorSpace::Srgb,
        output: FinalOutput::PngRgba8,
        viewer_samples: 0,
    };
    // A plain worker refuses a final image and takes no zones for it; the same id then asks for
    // an unzoned RI range, which the stale zones (another material) would have refused.
    let mut out = run(|input| {
        write_zoning_payload(input, &zones).unwrap();
        write_message(
            input,
            &ClientMessage::FinalImageRequest(Box::new(final_image)),
        )
        .unwrap();
        write_message(
            input,
            &ClientMessage::RiRangeRequest(Box::new(ri_request(67, tiny_scene()))),
        )
        .unwrap();
    });
    let (event, _) = read_stream_event(&mut out).unwrap();
    assert!(matches!(event, StreamEvent::Error(_)), "{event:?}");
    let response: RiRangeResponse = crate::test_support::wire::read_reply(&mut out);
    assert!(
        matches!(response, RiRangeResponse::Range(_)),
        "the stale zones were attached: {response:?}"
    );
}
