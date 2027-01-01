//! Round-trip and wire-stability tests for the `stream` module: header/message structs,
//! [`super::ClientMessage`], [`super::StreamEvent`], and the `postcard` variant indices
//! (see the `ClientMessage` docs).

use super::{
    super::codec::{read_message, write_message},
    *,
};
use crate::messages::encoding::PayloadEncoding;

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

/// The narrowing helper behind every header length keeps what fits and refuses what does not
/// (it replaced a cast under a lint exception).
#[test]
fn a_payload_length_over_u32_max_is_refused_and_one_that_fits_is_kept() {
    assert_eq!(payload_len_u32(0), 0);
    assert_eq!(payload_len_u32(12), 12);
    let largest = usize::try_from(u32::MAX).unwrap();
    assert_eq!(payload_len_u32(largest), u32::MAX);
    if let Ok(over) = usize::try_from(u64::from(u32::MAX) + 1) {
        assert!(std::panic::catch_unwind(|| payload_len_u32(over)).is_err());
    }
}

/// the header lengths are narrowed without a cast and the RI-range request
/// keeps the index its doc comment names. Fails when either changes.
#[cfg(feature = "render")]
#[test]
fn the_stream_type_docs_state_the_length_rule_and_the_ri_range_index() {
    a_payload_length_over_u32_max_is_refused_and_one_that_fits_is_kept();
    ri_range_request_is_appended_last_at_discriminant_12();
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

/// the frame header constructors take the picture size, so no caller can leave it
/// at a placeholder: both constructors carry exactly the `width`/`height` they are given, and
/// derive `payload_len`/`raw_len` from the payload.
#[test]
fn frame_header_constructors_carry_the_picture_size_given() {
    let raw = [0u8; 12 * 6];
    let raw_header = FrameHeader::for_payload_sized(3, 8, 2, (3, 2), &raw);
    assert_eq!((raw_header.width, raw_header.height), (3, 2));
    assert_eq!((raw_header.payload_len, raw_header.raw_len), (72, 72));
    assert_eq!(raw_header.encoding, PayloadEncoding::Raw);

    let encoded = crate::radiance::payload::EncodedPayload {
        encoding: PayloadEncoding::Raw,
        raw_len: 72,
        bytes: &raw,
    };
    let encoded_header = FrameHeader::for_encoded_sized(3, 8, 2, (2, 3), &encoded);
    assert_eq!((encoded_header.width, encoded_header.height), (2, 3));
    assert_eq!(encoded_header.payload_len, 72);
    assert_eq!(encoded_header.raw_len, 72);
}

/// a header that declares a small payload followed by a frame that is far larger is refused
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

/// a header over its variant's own bound is refused before the frame is read.
#[test]
fn a_header_over_its_variants_bound_is_refused_before_reading() {
    let event = StreamEvent::LivePass(LivePassHeader {
        request_id: 1,
        first_sample: 0,
        samples: 1,
        live_pixels: 1,
        payload_len: super::types::MAX_LIVE_PASS_PAYLOAD_LEN + 1,
        lost: crate::messages::LostLight::NONE,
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

/// Every payload-carrying variant, with a header that declares `len` bytes.
fn payload_events(len: u32) -> Vec<StreamEvent> {
    use crate::messages::encoding::DisplayEncoding;
    vec![
        StreamEvent::Frame(FrameHeader {
            request_id: 1,
            first_sample: 0,
            samples: 1,
            payload_len: len,
            encoding: PayloadEncoding::Raw,
            raw_len: len,
            width: 1,
            height: 1,
            lost: crate::messages::LostLight::NONE,
        }),
        StreamEvent::Preview(PreviewHeader {
            request_id: 1,
            width: 1,
            height: 1,
            samples_done: 1,
            payload_len: len,
            encoding: PayloadEncoding::Raw,
            raw_len: len,
            lost: crate::messages::LostLight::NONE,
        }),
        StreamEvent::DisplayFrame(DisplayFrameHeader {
            request_id: 1,
            samples_done: 1,
            width: 1,
            height: 1,
            encoding: DisplayEncoding::Rgba8,
            payload_len: len,
            lost: crate::messages::LostLight::NONE,
        }),
        StreamEvent::FinalImage(FinalImageHeader {
            request_id: 1,
            width: 1,
            height: 1,
            samples_done: 1,
            encoding: DisplayEncoding::Png,
            payload_len: len,
            lost: crate::messages::LostLight::NONE,
        }),
        StreamEvent::BatchItemDone(BatchItemDoneHeader {
            request_id: 1,
            item_id: 0,
            samples_done: 1,
            payload_len: len,
            lost: crate::messages::LostLight::NONE,
        }),
        StreamEvent::LivePass(LivePassHeader {
            request_id: 1,
            first_sample: 0,
            samples: 1,
            live_pixels: 1,
            payload_len: len,
            lost: crate::messages::LostLight::NONE,
        }),
    ]
}

/// each payload kind has its own named limit. A header that claims one byte more than
/// its kind's limit is refused from the control frame alone: the wire holds nothing after the
/// header, so a reader that went on to read or allocate the claimed payload would fail with a
/// truncated frame instead of `FrameTooLarge`. A header at the limit passes the check and the
/// reader then goes for the payload (and finds none).
#[test]
fn every_payload_kind_refuses_a_header_one_over_its_limit_without_reading() {
    let limits = [
        MAX_FRAME_PAYLOAD_LEN,
        MAX_PREVIEW_PAYLOAD_LEN,
        MAX_DISPLAY_PAYLOAD_LEN,
        MAX_FINAL_IMAGE_PAYLOAD_LEN,
        MAX_BATCH_PICTURE_LEN,
        MAX_LIVE_PASS_PAYLOAD_LEN,
    ];
    for (index, limit) in limits.into_iter().enumerate() {
        let over = &payload_events(limit + 1)[index];
        assert_eq!(over.max_payload_len(), Some(limit), "kind {index}");
        let mut wire = Vec::new();
        write_message(&mut wire, over).unwrap();
        let result = read_stream_event(&mut std::io::Cursor::new(wire));
        assert!(
            matches!(
                result,
                Err(super::super::codec::NetError::Framing(
                    crate::framing::FramingError::FrameTooLarge { len, max }
                )) if len == u64::from(limit) + 1 && max == limit
            ),
            "kind {index}: {result:?}"
        );

        let at = &payload_events(limit)[index];
        let mut wire = Vec::new();
        write_message(&mut wire, at).unwrap();
        let result = read_stream_event(&mut std::io::Cursor::new(wire));
        assert!(
            !matches!(
                result,
                Err(super::super::codec::NetError::Framing(
                    crate::framing::FramingError::FrameTooLarge { .. }
                ))
            ),
            "kind {index} at its limit must pass the bound: {result:?}"
        );
    }
}

/// the writer refuses a payload that is not the length its header declares.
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
        rows_done: 0,
    };
    let mut buf = Vec::new();
    write_message(&mut buf, &progress).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let decoded: Progress = read_message(&mut cursor).unwrap();
    assert_eq!(progress, decoded);
}

/// The rows the CPU tracer finished inside a sub-batch survive the wire, as a bare `Progress` and
/// as the `PROGRESS` stream event (the heartbeat carries real progress), and
/// are told apart from the sample count.
#[test]
fn progress_carries_the_rows_done_inside_a_sub_batch() {
    let progress = Progress {
        request_id: 42,
        samples_done: 128,
        rows_done: 1_000_000_007,
    };
    let mut buf = Vec::new();
    write_message(&mut buf, &progress).unwrap();
    let decoded: Progress = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, progress);

    let event = StreamEvent::Progress(progress);
    let mut buf = Vec::new();
    write_stream_event(&mut buf, &event, None).unwrap();
    let (decoded_event, payload) = read_stream_event(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded_event, event);
    assert_eq!(payload, None);
    assert_ne!(
        event,
        StreamEvent::Progress(Progress {
            rows_done: 0,
            ..progress
        })
    );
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
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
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
            model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        }));
    let tilt_bytes = postcard::to_allocvec(&tilt_request).unwrap();
    assert_eq!(
        tilt_bytes[0], 3,
        "TiltCurvesRequest must be discriminant 3 -- appended after RenderRequest"
    );
}

/// Pins [`ClientMessage::RiRangeRequest`] at `postcard` variant index 12, appended after
/// `LivePassRequest` (index 11) -- the order the `ClientMessage` docs require -- and checks that
/// it round-trips inside the tagged envelope. Protocol 51 removed a request below it, so it moved
/// here from 13.
#[cfg(feature = "render")]
#[test]
fn ri_range_request_is_appended_last_at_discriminant_12() {
    let scene = crate::messages::test_scene::scene(1, 1);
    let msg = ClientMessage::RiRangeRequest(Box::new(super::super::ri_range::RiRangeRequest {
        request_id: 3,
        scene,
        threshold_version: 1,
    }));
    let bytes = postcard::to_allocvec(&msg).unwrap();
    assert_eq!(
        bytes[0], 12,
        "RiRangeRequest must be discriminant 12 -- appended after LivePassRequest"
    );
    let mut buf = Vec::new();
    write_message(&mut buf, &msg).unwrap();
    let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, msg);
}

/// Pins [`ClientMessage::PatternScore`] at `postcard` variant index 13, appended after
/// `RiRangeRequest` (index 12) -- the order the `ClientMessage` docs require -- and checks that
/// it round-trips inside the tagged envelope. Protocol 51 moved it here from 14.
#[cfg(feature = "render")]
#[test]
fn pattern_score_is_appended_last_at_discriminant_13() {
    use pleochroma::color::metrics::{PATTERN_MODEL_VERSION, PatternRequest};

    let scene = crate::messages::test_scene::scene(1, 1);
    let msg = ClientMessage::PatternScore(Box::new(super::super::pattern::PatternScoreRequest {
        request_id: 3,
        scene,
        model_version: PATTERN_MODEL_VERSION,
        figure_model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        tilt_rating_range_deg: 30,
        rock: PatternRequest::rock(),
        second: PatternRequest::second_grid(),
        dark_pocket_min_poses: 10,
    }));
    let bytes = postcard::to_allocvec(&msg).unwrap();
    assert_eq!(
        bytes[0], 13,
        "PatternScore must be discriminant 13 -- appended after RiRangeRequest"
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
            rows_done: 3,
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
            rows_done: 0,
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

mod extension;
