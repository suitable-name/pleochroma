//! Tests for the request writers.

use super::*;
use std::io::Cursor;

#[cfg(feature = "render")]
fn tiny_scene() -> crate::SceneState {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{materials::GemMaterial, raytracer::LightingPreset},
    };
    crate::SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 2,
        height: 2,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: crate::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: crate::scene::effects::SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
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
    };
    let mut written = Vec::new();
    send_tilt_curves_request(&mut written, &tilt).unwrap();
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
    send_ri_range_request(&mut written, &ri).unwrap();
    assert_eq!(
        written,
        bytes_of(&ClientMessage::RiRangeRequest(Box::new(ri)))
    );

    let pattern = pattern_score_request(5);
    let mut written = Vec::new();
    send_pattern_score_request(&mut written, &pattern).unwrap();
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

/// A zoned scene for a peer that did not advertise zoning is refused before a byte is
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

#[cfg(feature = "render")]
#[test]
fn send_tilt_curves_request_wraps_it_in_the_tagged_client_message_envelope() {
    let request = crate::messages::TiltCurvesRequest {
        request_id: 9,
        scene: tiny_scene(),
    };
    let mut buf = Vec::new();
    send_tilt_curves_request(&mut buf, &request).unwrap();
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
        messages::write_message(&mut buf, &response).unwrap();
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
    send_ri_range_request(&mut buf, &request).unwrap();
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
        messages::write_message(&mut buf, &response).unwrap();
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
    send_pattern_score_request(&mut buf, &request).unwrap();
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
        messages::write_message(&mut buf, &response).unwrap();
        let mut cursor = Cursor::new(buf);
        let decoded = recv_pattern_score_response(&mut cursor).unwrap();
        assert_eq!(decoded, response);
    }
}

/// A stream event that arrives where a single-reply family is read is refused, not taken for
/// one of the reply's variants. `TiltCurvesResponse`, `RiRangeResponse` and
/// `PatternScoreResponse` have the postcard indices 0 to 2, and `Pong` (5), `Error` (4) and
/// `CapabilityChanged` (8 and up) are above
/// them, so each decodes as an unknown variant.
#[cfg(feature = "render")]
#[test]
fn a_reply_reader_refuses_a_stream_event_frame() {
    use crate::messages::{ErrorMsg, StreamEvent};
    let events = [
        StreamEvent::Pong { nonce: 1 },
        StreamEvent::Error(ErrorMsg {
            code: 1,
            message: "x".to_string(),
            request_id: None,
        }),
        StreamEvent::CapabilityChanged { render: None },
    ];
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
