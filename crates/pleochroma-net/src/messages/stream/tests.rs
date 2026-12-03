//! Round-trip and wire-stability tests for the `stream` module: header/message structs,
//! [`super::ClientMessage`], [`super::StreamEvent`], and the `postcard` variant indices
//! (see the `ClientMessage` docs).

use super::{
    super::codec::{read_message, write_message},
    *,
};

#[test]
fn error_round_trips() {
    let err = ErrorMsg {
        code: 42,
        message: "scene exceeds max_pixels".to_string(),
        request_id: Some(7),
    };
    let mut buf = Vec::new();
    write_message(&mut buf, &err).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let decoded: ErrorMsg = read_message(&mut cursor).unwrap();
    assert_eq!(err, decoded);
}

#[test]
fn frame_message_round_trips_and_validates_payload_len() {
    let xyz_bytes = vec![1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let header = FrameHeader::for_payload_sized(7, 64, 32, (1, 1), &xyz_bytes);
    assert_eq!((header.width, header.height), (1, 1));
    assert_eq!(header.payload_len, u32::try_from(xyz_bytes.len()).unwrap());
    assert_eq!(header.request_id, 7);

    let mut buf = Vec::new();
    write_stream_event(&mut buf, &StreamEvent::Frame(header), Some(&xyz_bytes)).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let (decoded_event, decoded_bytes) = read_stream_event(&mut cursor).unwrap();
    assert_eq!(decoded_event, StreamEvent::Frame(header));
    assert_eq!(decoded_bytes, Some(xyz_bytes));
}

/// A header that declares a small payload followed by a frame that is far larger is refused
/// from the frame's length prefix: the reader never buffers the large frame.
#[test]
fn a_frame_longer_than_its_header_is_refused_before_it_is_read() {
    let header = FrameHeader::for_payload_sized(1, 0, 1, (1, 1), &[0u8; 12]);
    let event = StreamEvent::Frame(header);
    let mut wire = Vec::new();
    write_message(&mut wire, &event).unwrap();
    // The prefix claims 64 MiB; no such bytes follow, so a reader that tried to read them
    // would report a truncated frame instead.
    wire.extend_from_slice(&(64u32 * 1024 * 1024).to_le_bytes());
    let result = read_stream_event(&mut std::io::Cursor::new(wire));
    assert!(
        matches!(
            result,
            Err(super::super::codec::NetError::FramePayloadLenMismatch {
                declared: 12,
                actual: 67_108_864
            })
        ),
        "{result:?}"
    );
}

/// A header over its variant's own bound is refused before the frame is read.
#[test]
fn a_header_over_its_variants_bound_is_refused_before_reading() {
    let event = StreamEvent::LivePass(LivePassHeader {
        request_id: 1,
        first_sample: 0,
        samples: 1,
        live_pixels: 1,
        payload_len: super::types::MAX_LIVE_PASS_PAYLOAD_LEN + 1,
    });
    let mut wire = Vec::new();
    write_message(&mut wire, &event).unwrap();
    let result = read_stream_event(&mut std::io::Cursor::new(wire));
    assert!(
        matches!(
            result,
            Err(super::super::codec::NetError::Framing(
                crate::framing::FramingError::FrameTooLarge { .. }
            ))
        ),
        "{result:?}"
    );
}

/// The writer refuses a payload that is not the length its header declares.
#[test]
fn write_stream_event_refuses_a_payload_of_the_wrong_length() {
    let header = FrameHeader::for_payload_sized(1, 0, 1, (1, 1), &[0u8; 12]);
    let mut wire = Vec::new();
    let result = write_stream_event(&mut wire, &StreamEvent::Frame(header), Some(&[0u8; 8]));
    assert!(matches!(
        result,
        Err(super::super::codec::NetError::FramePayloadLenMismatch {
            declared: 12,
            actual: 8
        })
    ));
    assert!(wire.is_empty(), "nothing is left to read");
}

#[test]
fn preview_message_round_trips_and_validates_payload_len() {
    let xyz_bytes = vec![9u8; 24];
    let header = PreviewHeader::for_payload(7, 4, 2, 128, &xyz_bytes);
    assert_eq!(header.payload_len, u32::try_from(xyz_bytes.len()).unwrap());

    let mut buf = Vec::new();
    write_stream_event(&mut buf, &StreamEvent::Preview(header), Some(&xyz_bytes)).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let (decoded_event, decoded_bytes) = read_stream_event(&mut cursor).unwrap();
    assert_eq!(decoded_event, StreamEvent::Preview(header));
    assert_eq!(decoded_bytes, Some(xyz_bytes));
}

#[test]
fn progress_round_trips() {
    let progress = Progress {
        request_id: 42,
        samples_done: 128,
    };
    let mut buf = Vec::new();
    write_message(&mut buf, &progress).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let decoded: Progress = read_message(&mut cursor).unwrap();
    assert_eq!(progress, decoded);
}

#[test]
fn cancel_round_trips() {
    let cancel = Cancel { request_id: 42 };
    let mut buf = Vec::new();
    write_message(&mut buf, &cancel).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let decoded: Cancel = read_message(&mut cursor).unwrap();
    assert_eq!(cancel, decoded);
}

#[test]
fn done_round_trips_both_cancelled_states() {
    for cancelled in [false, true] {
        let done = Done {
            request_id: 42,
            cancelled,
            stats: Stats {
                samples_done: 256,
                requested_cadence_ms: 250,
                effective_cadence_ms: 1400,
                reclaimed_samples: 0,
            },
        };
        let mut buf = Vec::new();
        write_message(&mut buf, &done).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: Done = read_message(&mut cursor).unwrap();
        assert_eq!(done, decoded);
    }
}

#[test]
fn client_message_cancel_round_trips() {
    let msg = ClientMessage::Cancel(Cancel { request_id: 7 });
    let mut buf = Vec::new();
    write_message(&mut buf, &msg).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let decoded: ClientMessage = read_message(&mut cursor).unwrap();
    assert_eq!(decoded, msg);
}

#[cfg(feature = "render")]
#[test]
fn client_message_render_request_round_trips() {
    let scene = crate::messages::test_scene::scene(4, 4);
    let msg = ClientMessage::RenderRequest(Box::new(super::super::render::RenderRequest {
        request_id: 8,
        scene,
        first_sample: 0,
        samples: 4,
        stream: super::super::render::StreamConfig {
            transfer_mode: super::super::render::TransferMode::FinalOnly,
            cadence_ms: 100,
            preview: None,
        },
        intent: super::super::render::RequestIntent::Batch,
    }));
    let mut buf = Vec::new();
    write_message(&mut buf, &msg).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let decoded: ClientMessage = read_message(&mut cursor).unwrap();
    assert_eq!(decoded, msg);
}

#[cfg(feature = "render")]
#[test]
fn client_message_tilt_curves_request_round_trips() {
    let scene = crate::messages::test_scene::scene(4, 4);
    let msg = ClientMessage::TiltCurvesRequest(Box::new(super::super::tilt::TiltCurvesRequest {
        request_id: 11,
        scene,
    }));
    let mut buf = Vec::new();
    write_message(&mut buf, &msg).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let decoded: ClientMessage = read_message(&mut cursor).unwrap();
    assert_eq!(decoded, msg);
}

/// Pins [`ClientMessage::Cancel`]/[`ClientMessage::Library`] at `postcard` variant
/// indices 0/1 -- the two always-compiled-in variants a library-only build and a
/// full (`render`-feature) build must agree on regardless of which one either peer
/// was built with (see the `ClientMessage` docs). `postcard`
/// encodes a variant as a one-byte leading varint for any index below 128, so the
/// first encoded byte is the declaration index this test pins.
#[test]
fn cancel_and_library_keep_postcard_discriminants_0_and_1() {
    let cancel = ClientMessage::Cancel(Cancel { request_id: 1 });
    let cancel_bytes = postcard::to_allocvec(&cancel).unwrap();
    assert_eq!(cancel_bytes[0], 0, "Cancel must stay discriminant 0");

    let library = ClientMessage::Library(Box::new(crate::library::LibraryRequest::FilterOptions));
    let library_bytes = postcard::to_allocvec(&library).unwrap();
    assert_eq!(library_bytes[0], 1, "Library must stay discriminant 1");
}

/// Pins [`ClientMessage::RenderRequest`]/[`ClientMessage::TiltCurvesRequest`] at
/// `postcard` variant indices 2/3, both after `Cancel`/`Library` and
/// `TiltCurvesRequest` after `RenderRequest` -- the order the `ClientMessage` docs
/// require. Only meaningful in a `render`-enabled build.
#[cfg(feature = "render")]
#[test]
fn render_gated_variants_are_appended_in_order_after_cancel_and_library() {
    let scene = crate::messages::test_scene::scene(1, 1);

    let render_request =
        ClientMessage::RenderRequest(Box::new(super::super::render::RenderRequest {
            request_id: 1,
            scene: scene.clone(),
            first_sample: 0,
            samples: 1,
            stream: super::super::render::StreamConfig {
                transfer_mode: super::super::render::TransferMode::FinalOnly,
                cadence_ms: 100,
                preview: None,
            },
            intent: super::super::render::RequestIntent::Interactive,
        }));
    let render_bytes = postcard::to_allocvec(&render_request).unwrap();
    assert_eq!(render_bytes[0], 2, "RenderRequest must stay discriminant 2");

    let tilt_request =
        ClientMessage::TiltCurvesRequest(Box::new(super::super::tilt::TiltCurvesRequest {
            request_id: 1,
            scene,
        }));
    let tilt_bytes = postcard::to_allocvec(&tilt_request).unwrap();
    assert_eq!(
        tilt_bytes[0], 3,
        "TiltCurvesRequest must be discriminant 3 -- appended after RenderRequest"
    );
}

/// Pins [`ClientMessage::RiRangeRequest`] at `postcard` variant index 13, appended after
/// `BeamTileRequest` (index 12) -- the order the `ClientMessage` docs require -- and checks that
/// it round-trips inside the tagged envelope.
#[cfg(feature = "render")]
#[test]
fn ri_range_request_is_appended_last_at_discriminant_13() {
    let scene = crate::messages::test_scene::scene(1, 1);
    let msg = ClientMessage::RiRangeRequest(Box::new(super::super::ri_range::RiRangeRequest {
        request_id: 3,
        scene,
        threshold_version: 1,
    }));
    let bytes = postcard::to_allocvec(&msg).unwrap();
    assert_eq!(
        bytes[0], 13,
        "RiRangeRequest must be discriminant 13 -- appended after BeamTileRequest"
    );
    let mut buf = Vec::new();
    write_message(&mut buf, &msg).unwrap();
    let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, msg);
}

/// Pins [`ClientMessage::PatternScore`] at `postcard` variant index 14, appended after
/// `RiRangeRequest` (index 13) -- the order the `ClientMessage` docs require -- and checks that
/// it round-trips inside the tagged envelope.
#[cfg(feature = "render")]
#[test]
fn pattern_score_is_appended_last_at_discriminant_14() {
    use pleochroma::color::metrics::{PATTERN_MODEL_VERSION, PatternRequest};

    let scene = crate::messages::test_scene::scene(1, 1);
    let msg = ClientMessage::PatternScore(Box::new(super::super::pattern::PatternScoreRequest {
        request_id: 3,
        scene,
        model_version: PATTERN_MODEL_VERSION,
        tilt_rating_range_deg: 30,
        rock: PatternRequest::rock(),
        second: PatternRequest::second_grid(),
        dark_pocket_min_poses: 10,
    }));
    let bytes = postcard::to_allocvec(&msg).unwrap();
    assert_eq!(
        bytes[0], 14,
        "PatternScore must be discriminant 14 -- appended after RiRangeRequest"
    );
    let mut buf = Vec::new();
    write_message(&mut buf, &msg).unwrap();
    let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, msg);
}

#[test]
fn stream_event_frame_and_preview_round_trip_with_their_payload() {
    let xyz_bytes = vec![1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let frame_header = FrameHeader::for_payload_sized(7, 0, 4, (1, 1), &xyz_bytes);
    let event = StreamEvent::Frame(frame_header);
    let mut buf = Vec::new();
    write_stream_event(&mut buf, &event, Some(&xyz_bytes)).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let (decoded_event, decoded_payload) = read_stream_event(&mut cursor).unwrap();
    assert_eq!(decoded_event, event);
    assert_eq!(decoded_payload, Some(xyz_bytes.clone()));

    let preview_header = PreviewHeader::for_payload(7, 2, 2, 16, &xyz_bytes);
    let event = StreamEvent::Preview(preview_header);
    let mut buf = Vec::new();
    write_stream_event(&mut buf, &event, Some(&xyz_bytes)).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let (decoded_event, decoded_payload) = read_stream_event(&mut cursor).unwrap();
    assert_eq!(decoded_event, event);
    assert_eq!(decoded_payload, Some(xyz_bytes));
}

#[test]
fn stream_event_progress_done_and_error_round_trip_with_no_payload() {
    for event in [
        StreamEvent::Progress(Progress {
            request_id: 7,
            samples_done: 64,
        }),
        StreamEvent::Done(Done {
            request_id: 7,
            cancelled: false,
            stats: Stats {
                samples_done: 64,
                requested_cadence_ms: 250,
                effective_cadence_ms: 300,
                reclaimed_samples: 0,
            },
        }),
        StreamEvent::Error(ErrorMsg {
            code: 3,
            message: "internal error while tracing this request".to_string(),
            request_id: Some(7),
        }),
    ] {
        let mut buf = Vec::new();
        write_stream_event(&mut buf, &event, None).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let (decoded_event, decoded_payload) = read_stream_event(&mut cursor).unwrap();
        assert_eq!(decoded_event, event);
        assert_eq!(decoded_payload, None);
    }
}

#[test]
fn stream_event_a_sequence_reads_back_in_order() {
    // Two FRAMEs, a PROGRESS, then DONE -- an interleaved reply sequence.
    let bytes_a = vec![0u8; 12];
    let bytes_b = vec![1u8; 12];
    let mut buf = Vec::new();
    write_stream_event(
        &mut buf,
        &StreamEvent::Frame(FrameHeader::for_payload_sized(1, 0, 4, (1, 1), &bytes_a)),
        Some(&bytes_a),
    )
    .unwrap();
    write_stream_event(
        &mut buf,
        &StreamEvent::Frame(FrameHeader::for_payload_sized(1, 4, 4, (1, 1), &bytes_b)),
        Some(&bytes_b),
    )
    .unwrap();
    write_stream_event(
        &mut buf,
        &StreamEvent::Progress(Progress {
            request_id: 1,
            samples_done: 8,
        }),
        None,
    )
    .unwrap();
    write_stream_event(
        &mut buf,
        &StreamEvent::Done(Done {
            request_id: 1,
            cancelled: false,
            stats: Stats {
                samples_done: 8,
                requested_cadence_ms: 0,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        }),
        None,
    )
    .unwrap();

    let mut cursor = std::io::Cursor::new(buf);
    let mut events = Vec::new();
    loop {
        let (event, _payload) = read_stream_event(&mut cursor).unwrap();
        let done = matches!(event, StreamEvent::Done(_));
        events.push(event);
        if done {
            break;
        }
    }
    assert_eq!(events.len(), 4);
    assert!(matches!(events[0], StreamEvent::Frame(_)));
    assert!(matches!(events[1], StreamEvent::Frame(_)));
    assert!(matches!(events[2], StreamEvent::Progress(_)));
    assert!(matches!(events[3], StreamEvent::Done(_)));
}

#[path = "stream_extension_tests.rs"]
mod extension;
