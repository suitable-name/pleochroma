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

/// An owned picture payload is kept as it is, and the epoch gate and the length check apply
/// exactly as for the borrowing path.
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

/// A frame of another size than the accumulator's is refused before anything is summed, even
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

/// A preview with more pixels than the frame is refused before its payload is decoded, so a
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

/// A preview whose dimensions overflow every product is refused, not read as empty.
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

/// A contiguous request refuses a frame delivered twice, before it is summed.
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

/// A `FRAME` after the `DONE` of its request, or after an `ERROR` that names it, is refused;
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

/// Two finite deltas whose sum overflows leave the buffer finite; the pixel is counted.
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

/// A lent decoder comes back, and a raw frame in a buffer that is not 4-byte aligned still
/// sums.
#[test]
fn a_misaligned_raw_frame_sums_and_the_decoder_is_lent_back() {
    let mut acc = Accumulator::with_decoder(1, 2, radiance::PayloadDecoder::new()).unwrap();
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
    let _decoder: radiance::PayloadDecoder = acc.into_decoder();
}

/// `frames_tile` accepts exact tilings in any order and refuses gaps, overlaps and short sums.
#[test]
fn frames_tile_checks_exact_coverage() {
    assert!(frames_tile(&mut [(10, 2), (0, 10)], 0, 12));
    assert!(!frames_tile(&mut [(0, 5), (6, 6)], 0, 12), "a gap");
    assert!(!frames_tile(&mut [(0, 7), (6, 6)], 0, 12), "an overlap");
    assert!(!frames_tile(&mut [(0, 5)], 0, 12), "short");
}
