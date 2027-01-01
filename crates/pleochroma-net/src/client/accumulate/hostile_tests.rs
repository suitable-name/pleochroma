//! Tests for [`super::Accumulator`] against frames and previews a hostile or buggy peer
//! sends: the wrong size, a preview larger than the frame, a frame twice or after `DONE`,
//! a sum that overflows, and the owned picture path.

use super::{
    tests::{frame_event, frame_header, ranged_frame_event},
    *,
};
use crate::{
    messages::{FrameHeader, PreviewHeader, Stats},
    radiance,
};

/// an owned picture payload is kept as it is (the same allocation, no copy), and the
/// epoch gate and the length check apply exactly as for the borrowing path.
#[test]
fn apply_owned_keeps_a_picture_without_copying_and_gates_like_apply() {
    use crate::messages::{DisplayEncoding, DisplayFrameHeader};
    let display = |request_id: u32| {
        StreamEvent::DisplayFrame(DisplayFrameHeader {
            request_id,
            samples_done: 3,
            width: 2,
            height: 2,
            encoding: DisplayEncoding::Rgba8,
            payload_len: 16,
            lost: crate::messages::LostLight::NONE,
        })
    };
    let mut acc = Accumulator::new(2, 2);
    acc.begin_request(4);
    assert_eq!(
        acc.apply_owned(&display(3), Some(vec![1; 16])).unwrap(),
        ApplyOutcome::StaleDropped
    );
    assert!(acc.last_display_frame().is_none());
    let bytes = vec![7_u8; 16];
    let pointer = bytes.as_ptr();
    assert_eq!(
        acc.apply_owned(&display(4), Some(bytes)).unwrap(),
        ApplyOutcome::DisplayFrameReplaced
    );
    assert_eq!(acc.last_display_frame().unwrap().bytes.as_ptr(), pointer);
    assert!(matches!(
        acc.apply_owned(&display(4), Some(vec![0; 3])),
        Err(RadianceError::PictureLengthMismatch { .. })
    ));
}

/// a display picture over the frame cap (or whose byte product overflows) is reported as
/// `PictureTooLarge`, in the words of a picture, not as a radiance payload of that size.
#[test]
fn an_oversized_display_picture_is_a_picture_error_not_a_radiance_payload_error() {
    use crate::messages::{DisplayEncoding, DisplayFrameHeader};
    let header = |width: u32, height: u32| DisplayFrameHeader {
        request_id: 1,
        samples_done: 1,
        width,
        height,
        encoding: DisplayEncoding::Rgba8,
        payload_len: 0,
        lost: crate::messages::LostLight::NONE,
    };
    for (width, height) in [(1_u32 << 31, 1_u32 << 31), (16_384, 16_384)] {
        let mut acc = Accumulator::new(2, 2);
        acc.begin_request(1);
        let event = StreamEvent::DisplayFrame(header(width, height));
        let err = acc.apply(&event, Some(&[])).unwrap_err();
        assert_eq!(err, RadianceError::PictureTooLarge { width, height });
        let text = err.to_string();
        assert!(text.contains("picture"), "{text}");
        assert!(!text.contains("radiance payload"), "{text}");
        assert!(acc.last_display_frame().is_none());
        assert_eq!(
            acc.apply_owned(&event, Some(Vec::new())).unwrap_err(),
            RadianceError::PictureTooLarge { width, height }
        );
    }
}

/// a frame of another size than the accumulator's is refused before anything is summed, even
/// when its pixel count (and so its `raw_len`) agrees.
#[test]
fn a_frame_of_another_size_with_the_same_pixel_count_is_refused() {
    let mut acc = Accumulator::new(2, 3);
    acc.begin_request(1);
    let bytes = radiance::encode(&[Vec3::ONE; 6]);
    let header = frame_header(1, 0, 1, &bytes, (3, 2));
    assert_eq!(
        acc.apply(&StreamEvent::Frame(header), Some(&bytes))
            .unwrap_err(),
        RadianceError::FrameSizeMismatch {
            width: 3,
            height: 2,
            expected_width: 2,
            expected_height: 3,
        }
    );
    assert!(acc.buffer().iter().all(|v| *v == Vec3::ZERO));
    assert_eq!(acc.samples_done(), 0);
}

/// a preview with more pixels than the frame is refused before its payload is decoded, so a
/// preview header that names a frame-cap-sized buffer (6688 x 6689 is about 512 MiB decoded)
/// cannot make an 8 x 8 accumulator allocate. The test sends a zstd preview one pixel row and
/// column over the frame.
#[cfg(feature = "compression")]
#[test]
fn a_preview_larger_than_the_frame_is_refused_before_decoding() {
    use crate::messages::PayloadEncoding;
    let (w, h) = (9_u32, 9_u32);
    let zeros = vec![0_u8; 9 * 9 * 12];
    let mut encoder = radiance::PayloadEncoder::new(PayloadEncoding::DEFAULT_ZSTD);
    let packed = encoder.encode(&zeros);
    assert_ne!(packed.encoding, PayloadEncoding::Raw, "zeros compress");
    let header = PreviewHeader::for_encoded(1, w, h, 1, &packed);
    let mut acc = Accumulator::new(8, 8);
    acc.begin_request(1);
    assert_eq!(
        acc.apply(&StreamEvent::Preview(header), Some(packed.bytes))
            .unwrap_err(),
        RadianceError::PreviewLargerThanFrame {
            width: w,
            height: h,
            frame_width: 8,
            frame_height: 8,
        }
    );
    assert!(acc.last_preview().is_none());
}

/// a preview whose dimensions overflow every product is refused, not read as empty.
#[test]
fn a_preview_with_overflowing_dimensions_is_refused() {
    let header = PreviewHeader {
        request_id: 1,
        width: 1 << 31,
        height: 1 << 31,
        samples_done: 1,
        payload_len: 0,
        encoding: crate::messages::PayloadEncoding::Raw,
        raw_len: 0,
        lost: crate::messages::LostLight::NONE,
    };
    let mut acc = Accumulator::new(8, 8);
    acc.begin_request(1);
    assert!(matches!(
        acc.apply(&StreamEvent::Preview(header), Some(&[])),
        Err(RadianceError::PreviewLargerThanFrame { .. })
    ));
    assert_eq!(
        Accumulator::try_new(1 << 31, 1 << 31).err(),
        Some(RadianceError::TooLarge {
            width: 1 << 31,
            height: 1 << 31
        })
    );
}

/// a contiguous request refuses a frame delivered twice, before it is summed.
#[test]
fn a_duplicated_frame_of_a_contiguous_request_is_refused() {
    let mut acc = Accumulator::new(2, 2);
    acc.begin_request_contiguous(7, 64, 8);
    let (first, first_bytes) = ranged_frame_event(7, 64, 3, 4);
    assert_eq!(
        acc.apply(&first, Some(&first_bytes)).unwrap(),
        ApplyOutcome::FrameSummed { samples_done: 3 }
    );
    assert_eq!(
        acc.apply(&first, Some(&first_bytes)).unwrap_err(),
        RadianceError::FrameNotContiguous {
            first_sample: 64,
            expected: 67,
        }
    );
    assert_eq!(acc.samples_done(), 3);
    assert!(acc.buffer().iter().all(|v| *v == Vec3::ONE));
    let (next, next_bytes) = ranged_frame_event(7, 67, 5, 4);
    assert_eq!(
        acc.apply(&next, Some(&next_bytes)).unwrap(),
        ApplyOutcome::FrameSummed { samples_done: 8 }
    );
}

/// a `FRAME` after the `DONE` of its request, or after an `ERROR` that names it, is refused;
/// an `ERROR` without a request id ends nothing, and `begin_request` opens the epoch again.
#[test]
fn a_frame_after_done_or_error_is_refused() {
    let done = |request_id: u32| {
        StreamEvent::Done(Done {
            request_id,
            cancelled: false,
            stats: Stats {
                samples_done: 1,
                requested_cadence_ms: 0,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        })
    };
    let mut acc = Accumulator::new(2, 2);
    acc.begin_request(1);
    acc.apply(&done(1), None).unwrap();
    let (frame, bytes) = frame_event(1, 1.0, 4);
    assert_eq!(
        acc.apply(&frame, Some(&bytes)).unwrap_err(),
        RadianceError::FrameAfterEnd
    );
    assert!(acc.buffer().iter().all(|v| *v == Vec3::ZERO));

    acc.begin_request(2);
    let connection_error = StreamEvent::Error(ErrorMsg {
        code: 3,
        message: "refused".to_string(),
        request_id: None,
    });
    acc.apply(&connection_error, None).unwrap();
    let (frame, bytes) = frame_event(2, 1.0, 4);
    assert!(acc.apply(&frame, Some(&bytes)).is_ok());

    let request_error = StreamEvent::Error(ErrorMsg {
        code: 3,
        message: "failed".to_string(),
        request_id: Some(2),
    });
    acc.apply(&request_error, None).unwrap();
    assert_eq!(
        acc.apply(&frame, Some(&bytes)).unwrap_err(),
        RadianceError::FrameAfterEnd
    );

    acc.begin_request(3);
    let (frame, bytes) = frame_event(3, 1.0, 4);
    assert!(acc.apply(&frame, Some(&bytes)).is_ok());
}

/// two finite deltas whose sum overflows leave the buffer finite; the pixel is counted.
#[test]
fn a_sum_that_would_overflow_leaves_the_buffer_finite() {
    let mut acc = Accumulator::new(1, 1);
    acc.begin_request(1);
    let bytes = radiance::encode(&[Vec3::splat(2.0e38)]);
    for samples_done in [1, 2] {
        let header = frame_header(1, 0, 1, &bytes, (1, 1));
        assert_eq!(
            acc.apply(&StreamEvent::Frame(header), Some(&bytes))
                .unwrap(),
            ApplyOutcome::FrameSummed { samples_done }
        );
    }
    assert_eq!(acc.buffer(), &[Vec3::splat(2.0e38)]);
    assert_eq!(acc.dropped_pixels(), 1);
}

/// the accumulator is meant to sit behind a mutex shared with the sending thread (the
/// read loop of the apps), and `begin_request` runs from the sending thread at send time. A
/// reply of the superseded epoch that the reading thread applies afterwards is dropped, and a
/// reply of the new epoch sums.
#[test]
fn begin_request_from_the_sending_thread_gates_the_reading_threads_frames() {
    use std::sync::{Arc, Mutex};
    let shared = Arc::new(Mutex::new(Accumulator::new(2, 2)));
    shared.lock().unwrap().begin_request(1);
    let (old_frame, old_bytes) = frame_event(1, 1.0, 4);
    let sender = Arc::clone(&shared);
    std::thread::spawn(move || sender.lock().unwrap().begin_request(2))
        .join()
        .unwrap();
    let mut reader = shared.lock().unwrap();
    assert_eq!(
        reader.apply(&old_frame, Some(&old_bytes)).unwrap(),
        ApplyOutcome::StaleDropped
    );
    assert!(reader.buffer().iter().all(|v| *v == Vec3::ZERO));
    let (frame, bytes) = frame_event(2, 1.0, 4);
    assert_eq!(
        reader.apply(&frame, Some(&bytes)).unwrap(),
        ApplyOutcome::FrameSummed { samples_done: 1 }
    );
}

/// a lent decoder comes back, with the scratch it grew, and a raw frame in a buffer that
/// is not 4-byte aligned still sums.
#[test]
fn a_misaligned_raw_frame_sums_and_the_decoder_is_lent_back() {
    let mut acc = Accumulator::with_lent(1, 2, LentBuffers::default()).unwrap();
    acc.begin_request(1);
    let mut backing = vec![0_u8; 1];
    backing.extend_from_slice(radiance::as_bytes(&[Vec3::new(1.0, 2.0, 3.0), Vec3::ONE]));
    let misaligned = &backing[1..];
    let header: FrameHeader = frame_header(1, 0, 1, misaligned, (1, 2));
    // The sum is the same whichever way the backing buffer happens to be aligned.
    assert!(
        acc.apply(&StreamEvent::Frame(header), Some(misaligned))
            .is_ok()
    );
    assert_eq!(acc.buffer(), &[Vec3::new(1.0, 2.0, 3.0), Vec3::ONE]);
    assert!(acc.lend().sum.is_empty(), "a used buffer is not lent");
}

/// a decoder lent from one accumulator to the next keeps the scratch it grew for a
/// compressed frame (the reuse the per-chunk accumulators of the live lane rely on), and
/// `lend` moves it out of an accumulator that stays shared.
#[cfg(feature = "compression")]
#[test]
fn a_lent_decoder_keeps_its_scratch_from_one_accumulator_to_the_next() {
    use crate::messages::PayloadEncoding;
    let (width, height) = (8_u32, 8_u32);
    let raw = radiance::as_bytes(&[Vec3::splat(0.5); 64]).to_vec();
    let mut encoder = radiance::PayloadEncoder::new(PayloadEncoding::ShuffleLz4);
    let packed = encoder.encode(&raw);
    assert_ne!(
        packed.encoding,
        PayloadEncoding::Raw,
        "a flat frame compresses"
    );
    let header = FrameHeader {
        request_id: 1,
        first_sample: 0,
        samples: 1,
        payload_len: u32::try_from(packed.bytes.len()).unwrap(),
        encoding: packed.encoding,
        raw_len: packed.raw_len,
        width,
        height,
        lost: crate::messages::LostLight::NONE,
    };
    let mut first = Accumulator::new(width, height);
    first.begin_request(1);
    first
        .apply(&StreamEvent::Frame(header), Some(packed.bytes))
        .unwrap();
    let scratch = format!("scratch_bytes: {}", raw.len());
    let lent = first.lend();
    assert!(format!("{lent:?}").contains(&scratch), "{lent:?}");
    assert!(
        !format!("{:?}", first.lend()).contains(&scratch),
        "the taken decoder leaves an empty one behind"
    );

    let mut second = Accumulator::with_lent(width, height, lent).unwrap();
    assert!(format!("{:?}", second.lend()).contains(&scratch));
}

/// A lent sum buffer holds zeros only, and `begin_request` never hands on a sample.
#[test]
fn a_used_buffer_is_lent_only_when_it_is_clean() {
    let mut acc = Accumulator::new(2, 2);
    acc.begin_request(1);
    let (frame, bytes) = frame_event(1, 1.0, 4);
    acc.apply(&frame, Some(&bytes)).unwrap();
    assert!(acc.lend().sum.is_empty(), "a buffer with samples stays");

    acc.begin_request(2);
    let (frame, bytes) = frame_event(2, 3.0, 4);
    acc.apply(&frame, Some(&bytes)).unwrap();
    let mut total = vec![Vec3::ONE; 4];
    acc.move_sum_into(&mut total);
    assert_eq!(total, vec![Vec3::splat(4.0); 4]);
    assert_eq!(
        acc.apply(&frame, Some(&bytes)).unwrap_err(),
        RadianceError::FrameAfterEnd
    );
    let lent = acc.lend();
    assert_eq!(lent.sum, vec![Vec3::ZERO; 4]);

    let mut next = Accumulator::with_lent(2, 2, lent).unwrap();
    let pointer = next.buffer().as_ptr();
    next.begin_request(3);
    assert_eq!(next.buffer().as_ptr(), pointer, "the lent buffer is kept");
    assert_eq!(next.buffer(), [Vec3::ZERO; 4]);

    let mut given = Accumulator::new(2, 2);
    given.begin_request(1);
    let mut sum = Vec::new();
    given.move_sum_into(&mut sum);
    assert_eq!(given.lend().sum, Vec::<Vec3>::new());
    given.begin_request(4);
    assert_eq!(given.buffer(), [Vec3::ZERO; 4]);

    let four = Accumulator::new(2, 2).lend();
    assert_eq!(four.sum.len(), 4);
    let mut other = Accumulator::with_lent(3, 3, four).unwrap();
    assert!(other.buffer().is_empty(), "the wrong length is dropped");
    other.begin_request(5);
    assert_eq!(other.buffer(), [Vec3::ZERO; 9]);

    assert_eq!(
        Accumulator::with_lent(1 << 31, 1 << 31, LentBuffers::default()).err(),
        Some(RadianceError::TooLarge {
            width: 1 << 31,
            height: 1 << 31
        })
    );
}

/// A `FRAME` of the current request that arrives after the buffer was lent is dropped.
#[test]
fn a_frame_after_the_buffer_was_lent_is_dropped() {
    let mut acc = Accumulator::new(2, 2);
    acc.begin_request(1);
    assert_eq!(acc.lend().sum.len(), 4);
    let (frame, bytes) = frame_event(1, 1.0, 4);
    assert_eq!(
        acc.apply(&frame, Some(&bytes)).unwrap(),
        ApplyOutcome::StaleDropped
    );
    assert_eq!(acc.buffer(), [] as [Vec3; 0]);
    assert_eq!(acc.samples_done(), 0);
}

/// `frames_tile` accepts exact tilings in any order and refuses gaps, overlaps and short sums.
#[test]
fn frames_tile_checks_exact_coverage() {
    assert!(frames_tile(&mut [(10, 2), (0, 10)], 0, 12));
    assert!(!frames_tile(&mut [(0, 5), (6, 6)], 0, 12), "a gap");
    assert!(!frames_tile(&mut [(0, 7), (6, 6)], 0, 12), "an overlap");
    assert!(!frames_tile(&mut [(0, 5)], 0, 12), "short");
}

/// The name of an outcome. The match has no wildcard, so a new `ApplyOutcome` variant fails to
/// compile here until [`one_event_per_outcome`] produces it.
const fn outcome_name(outcome: &ApplyOutcome) -> &'static str {
    match outcome {
        ApplyOutcome::FrameSummed { .. } => "frame",
        ApplyOutcome::PreviewReplaced => "preview",
        ApplyOutcome::Progress { .. } => "progress",
        ApplyOutcome::Preparing { .. } => "preparing",
        ApplyOutcome::Done { .. } => "done",
        ApplyOutcome::WorkerError => "error",
        ApplyOutcome::StaleDropped => "stale",
        ApplyOutcome::DisplayFrameReplaced => "display",
        ApplyOutcome::FinalImageReceived => "final",
        ApplyOutcome::Pong { .. } => "pong",
        ApplyOutcome::CapabilityChanged => "capability",
        ApplyOutcome::NeedAsset { .. } => "asset",
    }
}

/// One real event (with its payload) for every `ApplyOutcome`, for request 1 on a 1x1 picture.
fn one_event_per_outcome() -> Vec<(StreamEvent, Option<Vec<u8>>)> {
    use crate::messages::{DisplayEncoding, FinalImageHeader};
    let pixel = radiance::encode(&[Vec3::ONE]);
    let preview = PreviewHeader::for_payload(1, 1, 1, 1, &pixel);
    let stats = Stats {
        samples_done: 1,
        requested_cadence_ms: 0,
        effective_cadence_ms: 0,
        reclaimed_samples: 0,
    };
    let display = crate::messages::DisplayFrameHeader {
        request_id: 1,
        samples_done: 1,
        width: 1,
        height: 1,
        encoding: DisplayEncoding::Rgba8,
        payload_len: 4,
        lost: crate::messages::LostLight::NONE,
    };
    let final_image = FinalImageHeader {
        request_id: 1,
        width: 1,
        height: 1,
        samples_done: 1,
        encoding: DisplayEncoding::Png,
        payload_len: 1,
        lost: crate::messages::LostLight::NONE,
    };
    vec![
        (
            StreamEvent::Frame(frame_header(1, 0, 1, &pixel, (1, 1))),
            Some(pixel.clone()),
        ),
        (StreamEvent::Preview(preview), Some(pixel)),
        (
            StreamEvent::Progress(Progress {
                request_id: 1,
                samples_done: 1,
                rows_done: 0,
            }),
            None,
        ),
        (
            StreamEvent::Preparing(Preparing {
                request_id: 1,
                done: 1,
                total: 2,
            }),
            None,
        ),
        (
            StreamEvent::Progress(Progress {
                request_id: 9,
                samples_done: 1,
                rows_done: 0,
            }),
            None,
        ),
        (StreamEvent::DisplayFrame(display), Some(vec![0; 4])),
        (StreamEvent::FinalImage(final_image), Some(vec![0])),
        (StreamEvent::Pong { nonce: 1 }, None),
        (StreamEvent::CapabilityChanged { render: None }, None),
        (
            StreamEvent::NeedAsset {
                content_hash: [0; 32],
            },
            None,
        ),
        (
            StreamEvent::Done(Done {
                request_id: 1,
                cancelled: false,
                stats,
            }),
            None,
        ),
        (
            StreamEvent::Error(ErrorMsg {
                code: 3,
                message: "x".to_owned(),
                request_id: Some(1),
            }),
            None,
        ),
    ]
}

/// every `ApplyOutcome` variant is produced by a real event ([`outcome_name`] matches the
/// enum without a wildcard, so a new variant fails to compile until its event is added).
#[test]
fn every_apply_outcome_variant_is_reached_by_an_event() {
    let mut acc = Accumulator::new(1, 1);
    acc.begin_request(1);
    let mut seen = Vec::new();
    for (event, payload) in &one_event_per_outcome() {
        let outcome = acc.apply(event, payload.as_deref()).unwrap();
        seen.push(outcome_name(&outcome));
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 12, "{seen:?}");
}
