//! Extended stream-event and batch wire-layout tests.
use super::*;

/// The connection and picture events round-trip through `write_stream_event`/
/// `read_stream_event`, the payload-carrying ones together with their raw payload frame.
#[test]
fn v14_stream_events_round_trip_with_and_without_payloads() {
    use crate::messages::{DisplayEncoding, PayloadEncoding, RenderCapability};

    let payload = vec![7u8; 40];
    let with_payload = [
        StreamEvent::Frame(FrameHeader {
            request_id: 2,
            first_sample: 0,
            samples: 8,
            payload_len: 40,
            encoding: PayloadEncoding::ShuffleZstd { level: 1 },
            raw_len: 48,
            width: 2,
            height: 2,
            lost: crate::messages::LostLight {
                solves: 300,
                pixels: 4,
            },
        }),
        StreamEvent::Preview(PreviewHeader {
            request_id: 2,
            width: 2,
            height: 2,
            samples_done: 8,
            payload_len: 40,
            encoding: PayloadEncoding::ShuffleLz4,
            raw_len: 48,
            lost: crate::messages::LostLight {
                solves: 1,
                pixels: 1,
            },
        }),
        StreamEvent::DisplayFrame(DisplayFrameHeader {
            request_id: 2,
            samples_done: 8,
            width: 5,
            height: 2,
            encoding: DisplayEncoding::Rgba8,
            payload_len: 40,
            lost: crate::messages::LostLight {
                solves: u64::MAX,
                pixels: 10,
            },
        }),
        StreamEvent::FinalImage(FinalImageHeader {
            request_id: 2,
            width: 5,
            height: 2,
            samples_done: 8,
            encoding: DisplayEncoding::Png,
            payload_len: 40,
            lost: crate::messages::LostLight {
                solves: 70_000,
                pixels: 7,
            },
        }),
    ];
    for event in with_payload {
        assert_eq!(event.payload_len(), Some(40));
        assert_eq!(event.request_id(), Some(2));
        let mut buf = Vec::new();
        write_stream_event(&mut buf, &event, Some(&payload)).unwrap();
        let (decoded, decoded_payload) = read_stream_event(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(decoded, event);
        assert_eq!(decoded_payload.as_deref(), Some(payload.as_slice()));
    }

    let without_payload = [
        StreamEvent::Pong {
            nonce: 0xDEAD_BEEF_0000_0001,
        },
        StreamEvent::CapabilityChanged { render: None },
        StreamEvent::CapabilityChanged {
            render: Some(RenderCapability {
                backend: crate::messages::Backend::Coordinator {
                    workers: 2,
                    threads: 32,
                    gpus: 1,
                },
                max_pixels: 33_177_600,
                min_cadence_ms: 100,
                hdr: false,
            }),
        },
        StreamEvent::NeedAsset {
            content_hash: [0xAB; 32],
        },
    ];
    for event in without_payload {
        assert_eq!(event.payload_len(), None);
        assert_eq!(event.request_id(), None);
        let mut buf = Vec::new();
        write_stream_event(&mut buf, &event, None).unwrap();
        let (decoded, decoded_payload) = read_stream_event(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(decoded, event);
        assert_eq!(decoded_payload, None);
    }
}

/// pins the `StreamEvent` discriminants of the first six variants: each keeps its index, and
/// new ones are appended.
#[test]
fn stream_event_discriminants_are_append_only() {
    let first_byte = |e: &StreamEvent| postcard::to_allocvec(e).unwrap()[0];
    assert_eq!(
        first_byte(&StreamEvent::Frame(FrameHeader::for_payload_sized(
            1,
            0,
            1,
            (0, 0),
            &[]
        ))),
        0
    );
    assert_eq!(
        first_byte(&StreamEvent::Preview(PreviewHeader::for_payload(
            1,
            0,
            0,
            0,
            &[]
        ))),
        1
    );
    assert_eq!(
        first_byte(&StreamEvent::Progress(Progress {
            request_id: 1,
            samples_done: 0,
            rows_done: 0,
        })),
        2
    );
    assert_eq!(
        first_byte(&StreamEvent::Done(Done {
            request_id: 1,
            cancelled: false,
            stats: Stats {
                samples_done: 0,
                requested_cadence_ms: 0,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        })),
        3
    );
    assert_eq!(
        first_byte(&StreamEvent::Error(ErrorMsg {
            code: 1,
            message: String::new(),
            request_id: None,
        })),
        4
    );
    assert_eq!(first_byte(&StreamEvent::Pong { nonce: 1 }), 5);
}

/// pins the `StreamEvent` discriminants of the image, live pass and later variants, and
/// the `DisplayEncoding` indices. Protocol 51 removed one stream event below it, so `Preparing` is 15.
/// A variant that no longer exists is refused like any unknown index, see
/// `an_index_past_the_last_variant_is_refused_while_decoding`.
#[test]
fn stream_event_image_discriminants_are_append_only() {
    let first_byte = |e: &StreamEvent| postcard::to_allocvec(e).unwrap()[0];
    // `DisplayFrame` and `FinalImage` have the same header shape bar the field order, so
    // only their index tells them apart on the wire.
    assert_eq!(
        first_byte(&StreamEvent::DisplayFrame(DisplayFrameHeader {
            request_id: 1,
            samples_done: 0,
            width: 1,
            height: 1,
            encoding: crate::messages::DisplayEncoding::Rgba8,
            payload_len: 0,
            lost: crate::messages::LostLight::NONE,
        })),
        6
    );
    assert_eq!(
        first_byte(&StreamEvent::FinalImage(FinalImageHeader {
            request_id: 1,
            width: 1,
            height: 1,
            samples_done: 0,
            encoding: crate::messages::DisplayEncoding::Rgba8,
            payload_len: 0,
            lost: crate::messages::LostLight::NONE,
        })),
        7
    );
    assert_eq!(
        first_byte(&StreamEvent::LivePass(LivePassHeader {
            request_id: 1,
            first_sample: 0,
            samples: 1,
            live_pixels: 0,
            payload_len: 0,
            lost: crate::messages::LostLight::NONE,
        })),
        14
    );
    let display_encoding = |e: crate::messages::DisplayEncoding| postcard::to_allocvec(&e).unwrap();
    assert_eq!(
        display_encoding(crate::messages::DisplayEncoding::Rgba8),
        [0]
    );
    assert_eq!(display_encoding(crate::messages::DisplayEncoding::Png), [1]);
    assert_eq!(
        first_byte(&StreamEvent::CapabilityChanged { render: None }),
        8
    );
    assert_eq!(
        first_byte(&StreamEvent::NeedAsset {
            content_hash: [0; 32]
        }),
        9
    );
    assert_eq!(
        first_byte(&StreamEvent::Preparing(Preparing {
            request_id: 1,
            done: 0,
            total: 0
        })),
        15
    );
}

/// The first index past the last variant of each enum (`ClientMessage` 14, `StreamEvent` 16) is
/// refused with the typed postcard error, like any other unknown tag.
#[test]
fn an_index_past_the_last_variant_is_refused_while_decoding() {
    use crate::messages::{NetError, decode_control_frame};

    let event = decode_control_frame::<StreamEvent>(&[16, 1, 0, 0, 0, 0]);
    assert!(matches!(event, Err(NetError::Postcard(_))), "{event:?}");
    assert!(matches!(
        decode_control_frame::<StreamEvent>(&[99]),
        Err(NetError::Postcard(_))
    ));
    #[cfg(feature = "render")]
    {
        let message = decode_control_frame::<ClientMessage>(&[14, 1, 0, 0, 0, 0]);
        assert!(matches!(message, Err(NetError::Postcard(_))), "{message:?}");
    }
    #[cfg(not(feature = "render"))]
    {
        let message = decode_control_frame::<ClientMessage>(&[2, 1, 0, 0, 0, 0]);
        assert!(matches!(message, Err(NetError::Postcard(_))), "{message:?}");
    }
}

/// `Preparing` carries no payload, names its request, and round-trips through the stream
/// writer and reader, including the unknown-total form (`total == 0`).
#[test]
fn preparing_round_trips_without_payload() {
    for (done, total) in [(0, 0), (12, 40), (40, 40)] {
        let event = StreamEvent::Preparing(Preparing {
            request_id: 9,
            done,
            total,
        });
        assert_eq!(event.payload_len(), None);
        assert_eq!(event.request_id(), Some(9));
        let mut buf = Vec::new();
        write_stream_event(&mut buf, &event, None).unwrap();
        let (decoded, decoded_payload) = read_stream_event(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(decoded, event);
        assert_eq!(decoded_payload, None);
    }
}

/// `Asset` (HDR maps) is appended after `FinalImageRequest` (index 5), at index 6, and the
/// scene environment keeps `Studio` at 0 with `Hdr` at 1.
#[cfg(feature = "render")]
#[test]
fn asset_and_scene_environment_discriminants_are_pinned() {
    use crate::{
        messages::AssetHeader,
        scene::{HdrEnvironment, SceneEnvironment},
    };
    let asset = ClientMessage::Asset(AssetHeader {
        content_hash: [3; 32],
        len: 1024,
    });
    assert_eq!(postcard::to_allocvec(&asset).unwrap()[0], 6);
    let mut buf = Vec::new();
    write_message(&mut buf, &asset).unwrap();
    let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, asset);

    assert_eq!(
        postcard::to_allocvec(&SceneEnvironment::Studio).unwrap(),
        [0]
    );
    let hdr = SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: [5; 32],
        width: 2048,
        height: 1024,
    });
    assert_eq!(postcard::to_allocvec(&hdr).unwrap()[0], 1);
}

/// `Ping` and `FinalImageRequest` are appended after `TiltCurvesRequest` (indices 4/5)
/// and round-trip.
#[cfg(feature = "render")]
#[test]
fn ping_and_final_image_request_round_trip_at_discriminants_4_and_5() {
    use crate::messages::{FinalImageRequest, FinalOutput, WireColorSpace};

    let ping = ClientMessage::Ping { nonce: 77 };
    let ping_bytes = postcard::to_allocvec(&ping).unwrap();
    assert_eq!(ping_bytes[0], 4, "Ping must be discriminant 4");
    let mut buf = Vec::new();
    write_message(&mut buf, &ping).unwrap();
    let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, ping);

    let scene = crate::messages::test_scene::scene(2, 2);
    let request = ClientMessage::FinalImageRequest(Box::new(FinalImageRequest {
        request_id: 9,
        scene,
        first_sample: 0,
        samples: 16,
        width: 2,
        height: 2,
        color_space: WireColorSpace::DisplayP3,
        output: FinalOutput::PngRgba8,
        viewer_samples: 0,
    }));
    let request_bytes = postcard::to_allocvec(&request).unwrap();
    assert_eq!(
        request_bytes[0], 5,
        "FinalImageRequest must be discriminant 5"
    );
    let mut buf = Vec::new();
    write_message(&mut buf, &request).unwrap();
    let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, request);
}

/// `Contribution` is appended after `Asset` (index 6), at discriminant 7, and
/// round-trips through the tagged `ClientMessage` envelope.
#[cfg(feature = "render")]
#[test]
fn contribution_is_appended_at_discriminant_7_and_round_trips() {
    use crate::messages::ContributionHeader;

    let header = ContributionHeader {
        request_id: 4,
        first_sample: 10,
        samples: 2,
        width: 2,
        height: 2,
        encoding: crate::messages::PayloadEncoding::Raw,
        payload_len: 48,
        raw_len: 48,
    };
    let contribution = ClientMessage::Contribution(header);
    let bytes = postcard::to_allocvec(&contribution).unwrap();
    assert_eq!(bytes[0], 7, "Contribution must be discriminant 7");

    let mut buf = Vec::new();
    write_message(&mut buf, &contribution).unwrap();
    let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, contribution);
}

/// The batch events are appended after `NeedAsset` (indices 10 to 13), carry their
/// batch's `request_id`, and only `BatchItemDone` has a payload frame (the PNG).
#[test]
fn v24_batch_events_are_appended_and_round_trip() {
    use crate::messages::{BatchDone, BatchItemDoneHeader, BatchItemFailed, BatchItemProgress};

    let first_byte = |e: &StreamEvent| postcard::to_allocvec(e).unwrap()[0];
    let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
    let done = StreamEvent::BatchItemDone(BatchItemDoneHeader {
        request_id: 6,
        item_id: 3,
        samples_done: 64,
        payload_len: u32::try_from(png.len()).unwrap(),
        lost: crate::messages::LostLight {
            solves: 12,
            pixels: 3,
        },
    });
    let progress = StreamEvent::BatchItemProgress(BatchItemProgress {
        request_id: 6,
        item_id: 3,
        samples_done: 64,
    });
    let failed = StreamEvent::BatchItemFailed(BatchItemFailed {
        request_id: 6,
        item_id: 4,
        reason: "the scene names an HDR environment".to_owned(),
    });
    let batch_done = StreamEvent::BatchDone(BatchDone {
        request_id: 6,
        cancelled: true,
    });
    assert_eq!(first_byte(&progress), 10);
    assert_eq!(first_byte(&done), 11);
    assert_eq!(first_byte(&failed), 12);
    assert_eq!(first_byte(&batch_done), 13);

    for (event, payload) in [
        (&progress, None),
        (&done, Some(png.as_slice())),
        (&failed, None),
        (&batch_done, None),
    ] {
        assert_eq!(event.request_id(), Some(6));
        assert_eq!(
            event.payload_len(),
            payload.map(|p| u32::try_from(p.len()).unwrap())
        );
        let mut buf = Vec::new();
        write_stream_event(&mut buf, event, payload).unwrap();
        let (decoded, decoded_payload) = read_stream_event(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(&decoded, event);
        assert_eq!(decoded_payload.as_deref(), payload);
    }

    // A payload handed to a payload-less batch event is refused before anything is written.
    let mut buf = Vec::new();
    assert!(write_stream_event(&mut buf, &batch_done, Some(png.as_slice())).is_err());
    assert_eq!(buf, [] as [u8; 0]);
}

/// The lost light is the LAST field of a picture header, two varints. Fails when it moves,
/// is dropped or changes width. The bytes are worked out by hand: tag 11, then the four `u32`
/// fields, then 300 as the varint `AC 02` and the pixel count.
#[test]
fn lost_light_is_appended_to_a_picture_header_as_two_varints() {
    use crate::messages::{BatchItemDoneHeader, LostLight, decode_control_frame};

    let event = StreamEvent::BatchItemDone(BatchItemDoneHeader {
        request_id: 1,
        item_id: 2,
        samples_done: 3,
        payload_len: 4,
        lost: LostLight {
            solves: 300,
            pixels: 5,
        },
    });
    let bytes = [11, 1, 2, 3, 4, 0xAC, 0x02, 5];
    assert_eq!(postcard::to_allocvec(&event).unwrap(), bytes);
    assert_eq!(decode_control_frame::<StreamEvent>(&bytes).unwrap(), event);
    assert!(
        decode_control_frame::<StreamEvent>(&bytes[..5]).is_err(),
        "a header without the count (protocol 50) is refused"
    );
}

/// `BatchRenderRequest` is appended after `Contribution` (index 7), at discriminant
/// 8, and round-trips through the tagged `ClientMessage` envelope.
#[cfg(feature = "render")]
#[test]
fn batch_render_request_is_appended_at_discriminant_8_and_round_trips() {
    use crate::messages::{BatchItem, BatchRenderRequest, BatchReply};

    let scene = crate::messages::test_scene::scene(2, 2);
    let request = ClientMessage::BatchRenderRequest(Box::new(BatchRenderRequest {
        request_id: 12,
        reply: BatchReply::FinalPng,
        items: vec![BatchItem {
            item_id: 0,
            scene,
            first_sample: 0,
            samples: 16,
            width: 2,
            height: 2,
        }],
    }));
    assert_eq!(
        postcard::to_allocvec(&request).unwrap()[0],
        8,
        "BatchRenderRequest must be discriminant 8"
    );
    let mut buf = Vec::new();
    write_message(&mut buf, &request).unwrap();
    let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, request);
}

/// `Stats.reclaimed_samples` round-trips through `DONE` for a nonzero value (a
/// zero one is already covered by `done_round_trips_both_cancelled_states`).
#[test]
fn done_stats_round_trip_with_reclaimed_samples() {
    let done = Done {
        request_id: 3,
        cancelled: false,
        stats: Stats {
            samples_done: 40,
            requested_cadence_ms: 250,
            effective_cadence_ms: 260,
            reclaimed_samples: 6,
        },
    };
    let mut buf = Vec::new();
    write_message(&mut buf, &done).unwrap();
    let decoded: Done = read_message(&mut std::io::Cursor::new(buf)).unwrap();
    assert_eq!(decoded, done);
    assert_eq!(decoded.stats.reclaimed_samples, 6);
}
