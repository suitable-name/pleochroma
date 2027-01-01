//! Tests for the request writers.

use super::*;
use std::io::Cursor;

#[cfg(feature = "render")]
/// the shared message-test scene, 2 x 2 pixels.
fn tiny_scene() -> crate::SceneState {
    crate::messages::test_scene::scene(2, 2)
}

#[cfg(feature = "render")]
fn render_request(request_id: u32) -> crate::messages::RenderRequest {
    use crate::messages::{PreviewConfig, RequestIntent, StreamConfig, TransferMode};
    crate::messages::RenderRequest {
        request_id,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 4,
        stream: StreamConfig {
            transfer_mode: TransferMode::LiveProgressive,
            cadence_ms: 50,
            preview: Some(PreviewConfig {
                width: 1,
                height: 1,
            }),
        },
        intent: RequestIntent::Interactive,
    }
}

#[cfg(feature = "render")]
fn pattern_score_request(request_id: u32) -> crate::messages::PatternScoreRequest {
    use pleochroma::color::metrics::{PATTERN_MODEL_VERSION, PatternRequest};
    crate::messages::PatternScoreRequest {
        request_id,
        scene: tiny_scene(),
        model_version: PATTERN_MODEL_VERSION,
        figure_model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        tilt_rating_range_deg: 30,
        rock: PatternRequest::rock(),
        second: PatternRequest::second_grid(),
        dark_pocket_min_poses: 10,
    }
}

/// A reply with a one-point tilt window (a range of 0 degrees) and default figures.
#[cfg(feature = "render")]
fn pattern_score_result(request_id: u32) -> crate::messages::PatternScoreResult {
    use crate::messages::{
        AxisWindowEntries, PatternScoreResult, TableUpMetrics, TiltWindowEntries,
    };
    use pleochroma::color::metrics::{PATTERN_MODEL_VERSION, PatternFigures};
    let axis = AxisWindowEntries {
        measured: true,
        brilliance: vec![61.0],
        extinction: vec![20.0],
        windowing: vec![19.0],
    };
    PatternScoreResult {
        request_id,
        model_version: PATTERN_MODEL_VERSION,
        figures: PatternFigures::default(),
        second_figures: PatternFigures::default(),
        dark_pocket_pct: 1.5,
        region_lightness: Some([60.0, 55.0, 40.0]),
        table_up: TableUpMetrics {
            brilliance_pct: 61.0,
            fire_index: 3.0,
            scintillation_pct: 40.0,
            windowing_pct: 19.0,
            extinction_pct: 20.0,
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
            max_tilt_deg: 0,
            axes: vec![axis; 4],
        },
    }
}

/// The bytes `write_message` produces for `message`.
fn bytes_of(message: &ClientMessage) -> Vec<u8> {
    let mut buf = Vec::new();
    messages::write_message(&mut buf, message).unwrap();
    buf
}

/// The borrowing writers produce exactly the bytes of the boxed `ClientMessage` envelope, so
/// the variant indices written here are the enum's own.
#[test]
fn the_borrowed_writers_write_the_boxed_envelope_byte_for_byte() {
    let library = crate::library::LibraryRequest::FetchDesign { entry_id: 7 };
    let mut written = Vec::new();
    send_library_request(&mut written, &library).unwrap();
    assert_eq!(
        written,
        bytes_of(&ClientMessage::Library(Box::new(library)))
    );
}

/// `send_cancel` (and `send_ping`) write through the control writer, so a
/// frame is held to the same bound the control readers apply; the bytes are the plain
/// writer's, and the control reader reads the message back.
#[test]
fn cancel_and_ping_are_written_as_bounded_control_frames() {
    let frames = messages::control_seam::count();
    let mut written = Vec::new();
    send_cancel(&mut written, 5).unwrap();
    assert_eq!(
        messages::control_seam::count(),
        frames + 1,
        "send_cancel did not go through the bounded control writer"
    );
    let plain = bytes_of(&ClientMessage::Cancel(Cancel { request_id: 1 }));
    assert_eq!(
        messages::control_seam::count(),
        frames + 1,
        "the plain writer is not a control write ({} bytes)",
        plain.len()
    );
    let message = ClientMessage::Cancel(Cancel { request_id: 5 });
    assert_eq!(written, bytes_of(&message));
    let mut control = Vec::new();
    messages::write_control_message(&mut control, &message).unwrap();
    assert_eq!(written, control);
    assert!(written.len() <= crate::framing::MAX_CONTROL_FRAME_LEN as usize);
    let read: ClientMessage = messages::read_control_message(&mut Cursor::new(written)).unwrap();
    assert!(matches!(
        read,
        ClientMessage::Cancel(Cancel { request_id: 5 })
    ));

    #[cfg(feature = "render")]
    {
        let frames = messages::control_seam::count();
        let mut ping = Vec::new();
        send_ping(&mut ping, 77).unwrap();
        assert_eq!(
            messages::control_seam::count(),
            frames + 1,
            "send_ping did not go through the bounded control writer"
        );
        assert_eq!(ping, bytes_of(&ClientMessage::Ping { nonce: 77 }));
        let read: ClientMessage = messages::read_control_message(&mut Cursor::new(ping)).unwrap();
        assert!(matches!(read, ClientMessage::Ping { nonce: 77 }));
    }
}

/// The writers' hand-written variant indices equal the `ClientMessage` indices: `RiRangeRequest`
/// 12, `PatternScore` 13.
#[cfg(feature = "render")]
#[test]
fn the_render_writers_write_the_boxed_envelope_byte_for_byte() {
    let request = render_request(9);
    let mut written = Vec::new();
    send_render_request_for_peer(&mut written, &request, true).unwrap();
    assert_eq!(
        written,
        bytes_of(&ClientMessage::RenderRequest(Box::new(request)))
    );

    let tilt = crate::messages::TiltCurvesRequest {
        request_id: 3,
        scene: tiny_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    };
    let mut written = Vec::new();
    send_tilt_curves_request_for_peer(&mut written, &tilt, true).unwrap();
    assert_eq!(
        written,
        bytes_of(&ClientMessage::TiltCurvesRequest(Box::new(tilt)))
    );

    let ri = crate::messages::RiRangeRequest {
        request_id: 4,
        scene: tiny_scene(),
        threshold_version: 1,
    };
    let mut written = Vec::new();
    send_ri_range_request_for_peer(&mut written, &ri, true).unwrap();
    assert_eq!(
        written,
        bytes_of(&ClientMessage::RiRangeRequest(Box::new(ri)))
    );

    let pattern = pattern_score_request(5);
    let mut written = Vec::new();
    send_pattern_score_request_for_peer(&mut written, &pattern, true).unwrap();
    assert_eq!(
        written,
        bytes_of(&ClientMessage::PatternScore(Box::new(pattern)))
    );
}

#[cfg(feature = "render")]
#[test]
fn send_render_request_wraps_it_in_the_tagged_client_message_envelope() {
    let mut buf = Vec::new();
    send_render_request_for_peer(&mut buf, &render_request(9), true).unwrap();
    let mut cursor = Cursor::new(buf);
    let decoded: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert!(matches!(
        decoded,
        ClientMessage::RenderRequest(r) if r.request_id == 9
    ));
}

/// A zoned scene's zones go first, then the unchanged request; an unzoned scene sends the
/// request alone, exactly as a default build does.
#[cfg(feature = "render")]
#[test]
fn a_zoned_request_is_preceded_by_its_zoning_payload() {
    use pleochroma::optics::{
        absorption::AbsorptionTensor,
        zoning::{ZoneAbsorption, ZonedAbsorption},
    };
    let mut request = render_request(11);
    request.scene.material =
        request
            .scene
            .material
            .with_zoning(ZonedAbsorption::new(ZoneAbsorption::per_mm(
                AbsorptionTensor::isotropic(vec![]),
            )));
    let mut buf = Vec::new();
    send_render_request_for_peer(&mut buf, &request, true).unwrap();
    let mut cursor = Cursor::new(buf);
    let first: ClientMessage = messages::read_message(&mut cursor).unwrap();
    let second: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert!(matches!(
        first,
        ClientMessage::ZoningPayload(p) if p.request_id == 11
    ));
    assert!(matches!(
        second,
        ClientMessage::RenderRequest(r) if r.request_id == 11
    ));

    let mut plain = Vec::new();
    send_render_request_for_peer(&mut plain, &render_request(12), false).unwrap();
    let mut cursor = Cursor::new(plain);
    let only: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert!(matches!(only, ClientMessage::RenderRequest(_)));
    assert_eq!(
        usize::try_from(cursor.position()).unwrap(),
        cursor.get_ref().len()
    );
}

/// a zoned scene for a peer that did not advertise zoning is refused before a byte is
/// written, instead of sending a message that peer cannot decode.
#[cfg(feature = "render")]
#[test]
fn a_zoned_request_for_a_peer_without_zoning_is_refused_unsent() {
    use pleochroma::optics::{
        absorption::AbsorptionTensor,
        zoning::{ZoneAbsorption, ZonedAbsorption},
    };
    let mut request = render_request(13);
    request.scene.material =
        request
            .scene
            .material
            .with_zoning(ZonedAbsorption::new(ZoneAbsorption::per_mm(
                AbsorptionTensor::isotropic(vec![]),
            )));
    let mut buf = Vec::new();
    let err = send_render_request_for_peer(&mut buf, &request, false).unwrap_err();
    assert!(matches!(err, ClientError::PeerLacksZoning), "{err:?}");
    assert!(buf.is_empty(), "a refused render request writes nothing");

    let final_image = crate::messages::FinalImageRequest {
        request_id: 14,
        scene: request.scene.clone(),
        first_sample: 0,
        samples: 4,
        width: 2,
        height: 2,
        color_space: crate::messages::WireColorSpace::Srgb,
        output: crate::messages::FinalOutput::PngRgba8,
        viewer_samples: 0,
    };
    let err = send_final_image_request_for_peer(&mut buf, &final_image, false).unwrap_err();
    assert!(matches!(err, ClientError::PeerLacksZoning), "{err:?}");
    assert!(
        buf.is_empty(),
        "a refused final image request writes nothing"
    );
}

/// a Ray-Traced request of a zoned material is sent like any zoned request:
/// refused unsent for a peer without zoning, and preceded by its zones for one that has it.
#[cfg(feature = "render")]
#[test]
fn a_ray_traced_zoned_request_is_sent_with_its_zones_or_refused_unsent() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let mut request = render_request(15);
    request.scene = zoned_scene();
    request.scene.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: false,
        },
    };
    let mut refused = Vec::new();
    let err = send_render_request_for_peer(&mut refused, &request, false).unwrap_err();
    assert!(matches!(err, ClientError::PeerLacksZoning), "{err:?}");
    assert!(refused.is_empty(), "a refused request writes nothing");

    let mut sent = Vec::new();
    send_render_request_for_peer(&mut sent, &request, true).unwrap();
    let mut cursor = Cursor::new(sent);
    let first: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert!(matches!(
        first,
        ClientMessage::ZoningPayload(p) if p.request_id == 15
    ));
    let second: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert!(matches!(
        second,
        ClientMessage::RenderRequest(r) if r.request_id == 15
    ));
}

/// The tiny scene with a zoned material (an analysis request must carry its zones).
#[cfg(feature = "render")]
fn zoned_scene() -> crate::SceneState {
    use pleochroma::optics::{
        absorption::AbsorptionTensor,
        zoning::{ZoneAbsorption, ZonedAbsorption},
    };
    let mut scene = tiny_scene();
    scene.material = scene
        .material
        .with_zoning(ZonedAbsorption::new(ZoneAbsorption::per_mm(
            AbsorptionTensor::isotropic(vec![]),
        )));
    scene
}

/// A tilt, RI range or pattern score request of a zoned material is preceded by its
/// `ZoningPayload` under the request's id (the worker measured the base material).
#[cfg(feature = "render")]
#[test]
fn an_analysis_request_of_a_zoned_material_is_preceded_by_its_zoning_payload() {
    let tilt = crate::messages::TiltCurvesRequest {
        request_id: 21,
        scene: zoned_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    };
    let ri = crate::messages::RiRangeRequest {
        request_id: 22,
        scene: zoned_scene(),
        threshold_version: 1,
    };
    let mut pattern = pattern_score_request(23);
    pattern.scene = zoned_scene();

    let mut written = [Vec::new(), Vec::new(), Vec::new()];
    send_tilt_curves_request_for_peer(&mut written[0], &tilt, true).unwrap();
    send_ri_range_request_for_peer(&mut written[1], &ri, true).unwrap();
    send_pattern_score_request_for_peer(&mut written[2], &pattern, true).unwrap();
    for (buf, id) in written.into_iter().zip([21, 22, 23]) {
        let mut cursor = Cursor::new(buf);
        let first: ClientMessage = messages::read_message(&mut cursor).unwrap();
        assert!(
            matches!(&first, ClientMessage::ZoningPayload(p) if p.request_id == id),
            "the zones of request {id} go first: {first:?}"
        );
        let second: ClientMessage = messages::read_message(&mut cursor).unwrap();
        assert!(
            matches!(
                second,
                ClientMessage::TiltCurvesRequest(_)
                    | ClientMessage::RiRangeRequest(_)
                    | ClientMessage::PatternScore(_)
            ),
            "the request follows its zones"
        );
        assert_eq!(
            usize::try_from(cursor.position()).unwrap(),
            cursor.get_ref().len(),
            "nothing else is written"
        );
    }
}

/// A zoned analysis request for a peer without the zoning capability is refused unsent.
#[cfg(feature = "render")]
#[test]
fn an_analysis_request_of_a_zoned_material_for_a_peer_without_zoning_is_refused_unsent() {
    let tilt = crate::messages::TiltCurvesRequest {
        request_id: 24,
        scene: zoned_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    };
    let ri = crate::messages::RiRangeRequest {
        request_id: 25,
        scene: zoned_scene(),
        threshold_version: 1,
    };
    let mut pattern = pattern_score_request(26);
    pattern.scene = zoned_scene();
    let mut buf = Vec::new();
    for result in [
        send_tilt_curves_request_for_peer(&mut buf, &tilt, false),
        send_ri_range_request_for_peer(&mut buf, &ri, false),
        send_pattern_score_request_for_peer(&mut buf, &pattern, false),
    ] {
        assert!(
            matches!(result, Err(ClientError::PeerLacksZoning)),
            "{result:?}"
        );
    }
    assert!(buf.is_empty(), "a refused request writes nothing");
}

#[cfg(feature = "render")]
#[test]
fn send_tilt_curves_request_wraps_it_in_the_tagged_client_message_envelope() {
    let request = crate::messages::TiltCurvesRequest {
        request_id: 9,
        scene: tiny_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    };
    let mut buf = Vec::new();
    send_tilt_curves_request_for_peer(&mut buf, &request, true).unwrap();
    let mut cursor = Cursor::new(buf);
    let decoded: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert!(matches!(
        decoded,
        ClientMessage::TiltCurvesRequest(r) if r.request_id == 9
    ));
}

#[cfg(feature = "render")]
#[test]
fn recv_tilt_curves_response_reads_back_each_variant() {
    use crate::messages::{AxisTiltCurves, ErrorMsg, TiltCurvesResponse, TiltCurvesResult};

    let axis = AxisTiltCurves {
        brilliance_pct: vec![1.0; 181],
        extinction_pct: vec![2.0; 181],
        windowing_pct: vec![3.0; 181],
    };
    for response in [
        TiltCurvesResponse::Curves(Box::new(TiltCurvesResult {
            request_id: 9,
            axes: [axis.clone(), axis.clone(), axis.clone(), axis],
        })),
        TiltCurvesResponse::Cancelled { request_id: 9 },
        TiltCurvesResponse::Error(ErrorMsg {
            code: 2,
            message: "scene.planes must not be empty".to_string(),
            request_id: None,
        }),
    ] {
        let mut buf = Vec::new();
        messages::write_single_reply(&mut buf, &response).unwrap();
        let mut cursor = Cursor::new(buf);
        let decoded = recv_tilt_curves_response(&mut cursor).unwrap();
        assert_eq!(decoded, response);
    }
}

#[cfg(feature = "render")]
#[test]
fn send_ri_range_request_wraps_it_in_the_tagged_client_message_envelope() {
    let request = crate::messages::RiRangeRequest {
        request_id: 9,
        scene: tiny_scene(),
        threshold_version: 1,
    };
    let mut buf = Vec::new();
    send_ri_range_request_for_peer(&mut buf, &request, true).unwrap();
    let mut cursor = Cursor::new(buf);
    let decoded: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert!(matches!(
        decoded,
        ClientMessage::RiRangeRequest(r) if r.request_id == 9 && r.threshold_version == 1
    ));
}

#[cfg(feature = "render")]
#[test]
fn recv_ri_range_response_reads_back_each_variant() {
    use crate::messages::{ErrorMsg, RiRangeResponse, RiRangeResult};

    for response in [
        RiRangeResponse::Range(RiRangeResult {
            request_id: 9,
            n_low: Some(1.63),
            n_high: None,
            threshold_version: 1,
        }),
        RiRangeResponse::Cancelled { request_id: 9 },
        RiRangeResponse::Error(ErrorMsg {
            code: 5,
            message: "other thresholds".to_string(),
            request_id: Some(9),
        }),
    ] {
        let mut buf = Vec::new();
        messages::write_single_reply(&mut buf, &response).unwrap();
        let mut cursor = Cursor::new(buf);
        let decoded = recv_ri_range_response(&mut cursor).unwrap();
        assert_eq!(decoded, response);
    }
}

#[cfg(feature = "render")]
#[test]
fn send_pattern_score_request_wraps_it_in_the_tagged_client_message_envelope() {
    let request = pattern_score_request(9);
    let mut buf = Vec::new();
    send_pattern_score_request_for_peer(&mut buf, &request, true).unwrap();
    let mut cursor = Cursor::new(buf);
    let decoded: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert_eq!(decoded, ClientMessage::PatternScore(Box::new(request)));
}

#[cfg(feature = "render")]
#[test]
fn recv_pattern_score_response_reads_back_each_variant() {
    use crate::messages::{ErrorMsg, PatternScoreResponse};

    for response in [
        PatternScoreResponse::Scored(Box::new(pattern_score_result(9))),
        PatternScoreResponse::Cancelled { request_id: 9 },
        PatternScoreResponse::Error(ErrorMsg {
            code: 5,
            message: "other pattern model".to_string(),
            request_id: Some(9),
        }),
    ] {
        let mut buf = Vec::new();
        messages::write_single_reply(&mut buf, &response).unwrap();
        let mut cursor = Cursor::new(buf);
        let decoded = recv_pattern_score_response(&mut cursor).unwrap();
        assert_eq!(decoded, response);
    }
}

/// A connection-level event (`CAPABILITY_CHANGED`, `PONG`) that a coordinator wrote to an idle
/// connection ahead of a single reply is skipped by the single-reply readers, which then return
/// the reply behind it (a connection may carry a stream request and a single-reply one).
/// A scripted stream [`CapabilityChanged`, `Pong`, reply] yields the reply.
#[cfg(feature = "render")]
#[test]
fn a_reply_reader_skips_connection_level_events_ahead_of_the_reply() {
    use crate::messages::{StreamEvent, TiltCurvesResponse};
    let mut buf = Vec::new();
    messages::write_message(&mut buf, &StreamEvent::CapabilityChanged { render: None }).unwrap();
    messages::write_message(&mut buf, &StreamEvent::Pong { nonce: 1 }).unwrap();
    messages::write_single_reply(&mut buf, &TiltCurvesResponse::Cancelled { request_id: 9 })
        .unwrap();
    let decoded = recv_tilt_curves_response(&mut Cursor::new(buf)).unwrap();
    assert_eq!(decoded, TiltCurvesResponse::Cancelled { request_id: 9 });
}

/// A stale `Progress` of an earlier stream request ahead of the reply is a stray stream event,
/// never a failed analysis. Read as the reply type, its bytes `[2, 0, 0, 0]` would be
/// `TiltCurvesResponse::Error` with code 0 and an `Ok`.
#[cfg(feature = "render")]
#[test]
fn a_stale_progress_frame_is_a_stray_stream_event_not_a_failed_analysis() {
    use crate::messages::{NetError, Progress, StreamEvent, TiltCurvesResponse};
    let mut buf = Vec::new();
    messages::write_message(
        &mut buf,
        &StreamEvent::Progress(Progress {
            request_id: 0,
            samples_done: 0,
            rows_done: 0,
        }),
    )
    .unwrap();
    messages::write_single_reply(&mut buf, &TiltCurvesResponse::Cancelled { request_id: 9 })
        .unwrap();
    assert!(matches!(
        recv_tilt_curves_response(&mut Cursor::new(buf)),
        Err(ClientError::Net(NetError::StrayStreamEvent {
            variant: "Progress"
        }))
    ));
}

/// A reply of another family is `WrongReplyFamily` for each reader.
#[cfg(feature = "render")]
#[test]
fn a_reply_of_another_family_is_refused_by_the_session_readers() {
    use crate::messages::{NetError, ReplyTag, RiRangeResponse, TiltCurvesResponse};
    let mut buf = Vec::new();
    messages::write_single_reply(&mut buf, &RiRangeResponse::Cancelled { request_id: 9 }).unwrap();
    assert!(matches!(
        recv_tilt_curves_response(&mut Cursor::new(buf)),
        Err(ClientError::Net(NetError::WrongReplyFamily {
            expected: ReplyTag::TiltCurves,
            got: ReplyTag::RiRange
        }))
    ));
    let mut buf = Vec::new();
    messages::write_single_reply(&mut buf, &TiltCurvesResponse::Cancelled { request_id: 9 })
        .unwrap();
    assert!(matches!(
        recv_pattern_score_response(&mut Cursor::new(buf)),
        Err(ClientError::Net(NetError::WrongReplyFamily {
            expected: ReplyTag::PatternScore,
            got: ReplyTag::TiltCurves
        }))
    ));
}

/// A stream event that arrives where a single-reply family is read, and is not a
/// connection-level one, is refused, not taken for one of the reply's variants.
/// Every single reply starts with its family tag byte (0xA1 to 0xA4) and every stream event
/// with a postcard index below 0x80, so the reader tells them apart by the first byte and
/// refuses the event instead of decoding it as a reply variant.
#[cfg(feature = "render")]
#[test]
fn a_reply_reader_refuses_a_stream_event_frame() {
    use crate::messages::{ErrorMsg, StreamEvent};
    let events = [StreamEvent::Error(ErrorMsg {
        code: 1,
        message: "x".to_string(),
        request_id: None,
    })];
    for event in &events {
        let mut buf = Vec::new();
        messages::write_message(&mut buf, event).unwrap();
        assert!(
            matches!(
                recv_tilt_curves_response(&mut Cursor::new(buf.clone())),
                Err(ClientError::Net(_))
            ),
            "tilt reader, {event:?}"
        );
        assert!(
            matches!(
                recv_ri_range_response(&mut Cursor::new(buf.clone())),
                Err(ClientError::Net(_))
            ),
            "ri reader, {event:?}"
        );
        assert!(
            matches!(
                recv_pattern_score_response(&mut Cursor::new(buf)),
                Err(ClientError::Net(_))
            ),
            "pattern reader, {event:?}"
        );
    }
}

/// a stream event that is not connection-level is refused, never skipped: the valid
/// reply written right behind it is not returned. A reader that skipped every stream event it
/// could not decode as its own reply would return the `Cancelled` here and pass the test above.
#[cfg(feature = "render")]
#[test]
fn a_reply_reader_does_not_skip_a_stream_error_to_reach_the_reply_behind_it() {
    use crate::messages::{
        ErrorMsg, PatternScoreResponse, RiRangeResponse, StreamEvent, TiltCurvesResponse,
    };
    let refused = || {
        let mut buf = Vec::new();
        messages::write_message(
            &mut buf,
            &StreamEvent::Error(ErrorMsg {
                code: 1,
                message: "x".to_string(),
                request_id: None,
            }),
        )
        .unwrap();
        buf
    };
    let mut tilt = refused();
    messages::write_single_reply(&mut tilt, &TiltCurvesResponse::Cancelled { request_id: 9 })
        .unwrap();
    assert!(recv_tilt_curves_response(&mut Cursor::new(tilt)).is_err());
    let mut ri = refused();
    messages::write_single_reply(&mut ri, &RiRangeResponse::Cancelled { request_id: 9 }).unwrap();
    assert!(recv_ri_range_response(&mut Cursor::new(ri)).is_err());
    let mut pattern = refused();
    messages::write_single_reply(
        &mut pattern,
        &PatternScoreResponse::Cancelled { request_id: 9 },
    )
    .unwrap();
    assert!(recv_pattern_score_response(&mut Cursor::new(pattern)).is_err());
}

/// The two asset writers put the same bytes on the wire: the hash a caller holds is the one the
/// writer would have computed.
#[cfg(feature = "render")]
#[test]
fn send_asset_with_hash_writes_what_send_asset_writes() {
    let asset = b"environment map bytes".to_vec();
    let mut hashed_by_writer = Vec::new();
    send_asset(&mut hashed_by_writer, &asset).unwrap();
    let mut hash_supplied = Vec::new();
    send_asset_with_hash(&mut hash_supplied, &asset, &messages::content_hash(&asset)).unwrap();
    assert_eq!(hash_supplied, hashed_by_writer);
}

#[test]
fn send_cancel_wraps_the_request_id_in_the_tagged_envelope() {
    let mut buf = Vec::new();
    send_cancel(&mut buf, 9).unwrap();
    let mut cursor = Cursor::new(buf);
    let decoded: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert_eq!(decoded, ClientMessage::Cancel(Cancel { request_id: 9 }));
}

#[test]
fn send_library_request_wraps_it_in_the_tagged_client_message_envelope() {
    let mut buf = Vec::new();
    send_library_request(&mut buf, &crate::library::LibraryRequest::FilterOptions).unwrap();
    let mut cursor = Cursor::new(buf);
    let decoded: ClientMessage = messages::read_message(&mut cursor).unwrap();
    assert_eq!(
        decoded,
        ClientMessage::Library(Box::new(crate::library::LibraryRequest::FilterOptions))
    );
}
