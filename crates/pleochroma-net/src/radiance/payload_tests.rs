//! Tests for the payload codecs (`super::payload`).
//!
//! They cover bit-exact round trips for every
//! encoding, the per-payload `Raw` fallback, and the bounded-decode rejections (bombs,
//! short output, lying headers, oversize dimensions).

use super::{
    RadianceError,
    payload::{PayloadDecoder, PayloadEncoder, decode_payload},
    test_support::{mixed_bits, smooth_payload, to_bytes},
};
use crate::messages::PayloadEncoding;
use glam::Vec3;

const RAW: PayloadEncoding = PayloadEncoding::Raw;

/// Every encoding this build supports.
fn supported_encodings() -> Vec<PayloadEncoding> {
    [
        RAW,
        PayloadEncoding::ShuffleZstd { level: 1 },
        PayloadEncoding::ShuffleZstd { level: 3 },
        PayloadEncoding::ShuffleLz4,
    ]
    .into_iter()
    .filter(|e| e.is_supported())
    .collect()
}

fn bits_of(values: &[Vec3]) -> Vec<u32> {
    values
        .iter()
        .flat_map(Vec3::to_array)
        .map(f32::to_bits)
        .collect()
}

/// Encode then `decode_to_vec` returns the exact input bits -- NaN payloads, signed
/// zeros, subnormals and infinities included -- for every encoding and both a
/// compressible and an incompressible payload.
#[test]
fn every_encoding_round_trips_bit_exactly() {
    let (width, height) = (37, 11);
    let pixels = (width * height) as usize;
    let payloads = [smooth_payload(pixels), to_bytes(&mixed_bits(pixels * 3, 7))];
    for encoding in supported_encodings() {
        let mut encoder = PayloadEncoder::new(encoding);
        let mut decoder = PayloadDecoder::new();
        for raw in &payloads {
            let frame = encoder.encode(raw);
            assert_eq!(frame.raw_len as usize, raw.len());
            let output = decoder
                .decode_to_vec(frame.encoding, frame.raw_len, frame.bytes, width, height)
                .unwrap();
            let decoded_bytes: Vec<u8> = bytemuck::cast_slice(&output).to_vec();
            assert_eq!(&decoded_bytes, raw, "{encoding:?} is not bit-exact");
        }
    }
}

/// The accumulator path: summing a compressed delta gives exactly the bits summing the
/// raw delta gives, starting from the same (special-value-laden) buffer.
#[test]
fn decode_and_add_is_bit_identical_to_the_raw_path() {
    let (width, height) = (29, 13);
    let pixels = (width * height) as usize;
    let raw = to_bytes(&mixed_bits(pixels * 3, 21));
    let raw_len = u32::try_from(raw.len()).expect("a 29x13 payload is tiny");
    let start: Vec<Vec3> = bytemuck::cast_slice(&to_bytes(&mixed_bits(pixels * 3, 22))).to_vec();

    let mut reference = start.clone();
    PayloadDecoder::new()
        .decode_and_add(RAW, raw_len, &raw, width, height, &mut reference)
        .unwrap();

    for encoding in supported_encodings() {
        let mut encoder = PayloadEncoder::new(encoding);
        let frame = encoder.encode(&raw);
        let mut summed = start.clone();
        PayloadDecoder::new()
            .decode_and_add(
                frame.encoding,
                frame.raw_len,
                frame.bytes,
                width,
                height,
                &mut summed,
            )
            .unwrap();
        assert_eq!(bits_of(&summed), bits_of(&reference), "{encoding:?}");
    }
}

/// A compressible payload really is compressed by the compressed encodings, and an
/// incompressible one falls back to `Raw` in its header rather than growing.
#[cfg(feature = "compression")]
#[test]
fn compressible_payloads_shrink_and_incompressible_ones_go_raw() {
    let smooth = smooth_payload(4096);
    let noise: Vec<u8> = {
        let mut state = 0x1234_5678_u32;
        (0..smooth.len())
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.to_le_bytes()[0]
            })
            .collect()
    };
    for encoding in [
        PayloadEncoding::ShuffleZstd { level: 1 },
        PayloadEncoding::ShuffleLz4,
    ] {
        let mut encoder = PayloadEncoder::new(encoding);
        let frame = encoder.encode(&smooth);
        assert_eq!(frame.encoding, encoding);
        assert!(
            frame.bytes.len() < smooth.len(),
            "{encoding:?} did not shrink"
        );

        let frame = encoder.encode(&noise);
        assert_eq!(frame.encoding, RAW, "{encoding:?} should fall back to Raw");
        assert_eq!(frame.bytes, noise.as_slice());
    }
}

/// A `Raw` encoder is zero-copy: it hands back the very slice it was given.
#[test]
fn a_raw_encoder_is_zero_copy() {
    let raw = smooth_payload(8);
    let mut encoder = PayloadEncoder::new(RAW);
    let frame = encoder.encode(&raw);
    assert_eq!(frame.encoding, RAW);
    assert!(std::ptr::eq(frame.bytes, raw.as_slice()));
}

/// The header's `raw_len` must equal `width * height * 12`, checked before any decode.
#[test]
fn a_lying_raw_len_is_rejected_before_decoding() {
    let raw = smooth_payload(16);
    for encoding in supported_encodings() {
        let mut encoder = PayloadEncoder::new(encoding);
        let frame = encoder.encode(&raw);
        let err =
            decode_payload(frame.encoding, frame.raw_len * 64, frame.bytes, 4, 4).unwrap_err();
        assert!(
            matches!(err, RadianceError::RawLenMismatch { .. }),
            "{encoding:?}: {err:?}"
        );
    }
}

/// Dimensions whose raw size exceeds `MAX_FRAME_LEN` are refused outright, before any
/// allocation, even with a matching `raw_len`.
#[test]
fn oversize_dimensions_are_refused_before_allocating() {
    let err = decode_payload(RAW, u32::MAX, &[], 65_536, 65_536).unwrap_err();
    assert_eq!(
        err,
        RadianceError::TooLarge {
            width: 65_536,
            height: 65_536
        }
    );
}

/// dimensions whose byte product wraps `u64` are `TooLarge` under every encoding, including
/// the ones where the wrapped product is zero (2^31 x 2^31 x 12 is 3 x 2^64) or a small
/// number a `Raw` payload could match (2147529989 x 2147437308 x 12 is 3 x 2^64 + 500 496).
#[test]
fn dimensions_whose_byte_product_wraps_are_too_large() {
    for encoding in supported_encodings() {
        for (width, height) in [(1_u32 << 31, 1_u32 << 31), (2_147_529_989, 2_147_437_308)] {
            let err = decode_payload(encoding, 0, &[], width, height).unwrap_err();
            assert_eq!(
                err,
                RadianceError::TooLarge { width, height },
                "{encoding:?}"
            );
        }
    }
    let mut acc = vec![Vec3::ONE; 1];
    assert_eq!(
        PayloadDecoder::new()
            .decode_and_add(RAW, 0, &[], 1 << 31, 1 << 31, &mut acc)
            .unwrap_err(),
        RadianceError::TooLarge {
            width: 1 << 31,
            height: 1 << 31
        }
    );
}

/// a raw payload in a byte buffer that is not 4-byte aligned is summed and decoded value by
/// value instead of being refused.
#[test]
fn a_misaligned_raw_payload_is_read_value_by_value() {
    let pixels = [Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.5, 0.25, 4.0)];
    let mut backing = vec![0_u8];
    backing.extend_from_slice(super::as_bytes(&pixels));
    let shifted = &backing[1..];
    let raw_len = u32::try_from(shifted.len()).unwrap();

    let mut decoder = PayloadDecoder::new();
    let read_back = decoder.decode_to_vec(RAW, raw_len, shifted, 2, 1).unwrap();
    assert_eq!(read_back, pixels);
    let mut acc = vec![Vec3::ONE; 2];
    let dropped = decoder
        .decode_and_add(RAW, raw_len, shifted, 2, 1, &mut acc)
        .unwrap();
    assert_eq!(dropped, 0);
    assert_eq!(acc, [Vec3::new(2.0, 3.0, 4.0), Vec3::new(1.5, 1.25, 5.0)]);
}

/// One encoder and one decoder serve a large payload and then a small one: the scratch keeps
/// its high-water length, and the small payload still round-trips bit for bit.
#[test]
fn a_small_payload_after_a_large_one_round_trips_on_the_same_codecs() {
    let large = smooth_payload(4096);
    let small = to_bytes(&mixed_bits(3 * 5, 3));
    for encoding in supported_encodings() {
        let mut encoder = PayloadEncoder::new(encoding);
        let mut decoder = PayloadDecoder::new();
        for (raw, width, height) in [(&large, 64, 64), (&small, 5, 1), (&large, 64, 64)] {
            let frame = encoder.encode(raw);
            let output = decoder
                .decode_to_vec(frame.encoding, frame.raw_len, frame.bytes, width, height)
                .unwrap();
            let decoded_bytes: Vec<u8> = bytemuck::cast_slice(&output).to_vec();
            assert_eq!(&decoded_bytes, raw, "{encoding:?} {width}x{height}");
        }
    }
}

/// a small payload after a large one neither shrinks nor re-zeroes the scratch of the
/// encoder or the decoder; both keep the high-water length and slice it. A `resize(len, 0)`
/// used as "set length" would shrink the decoder's scratch to the small payload and make the
/// next large one zero-fill it again.
#[cfg(feature = "compression")]
#[test]
fn the_scratch_buffers_keep_their_high_water_length_across_payloads() {
    let large = smooth_payload(4096);
    let small = smooth_payload(5);
    let mut encoder = PayloadEncoder::new(PayloadEncoding::ShuffleLz4);
    let mut decoder = PayloadDecoder::new();

    let frame = encoder.encode(&large);
    assert_ne!(frame.encoding, RAW, "a smooth payload compresses");
    decoder
        .decode_to_vec(frame.encoding, frame.raw_len, frame.bytes, 64, 64)
        .unwrap();
    let encoder_high_water = encoder.scratch_len();
    let decoder_high_water = format!("{decoder:?}");
    assert!(
        decoder_high_water.contains(&format!("scratch_bytes: {}", large.len())),
        "{decoder_high_water}"
    );

    let frame = encoder.encode(&small);
    decoder
        .decode_to_vec(frame.encoding, frame.raw_len, frame.bytes, 5, 1)
        .unwrap();
    assert_eq!(encoder.scratch_len(), encoder_high_water);
    assert_eq!(format!("{decoder:?}"), decoder_high_water);
}

/// The scratch probe carries the gate of the one test that calls it, so a test build without
/// compression has no unused method (and no dead-code warning).
#[test]
fn the_scratch_probe_is_gated_like_the_test_that_reads_it() {
    let encoder_source = include_str!("payload.rs");
    let probe = encoder_source
        .find("pub(super) const fn scratch_len")
        .expect("the encoder has its scratch probe");
    let gate = encoder_source[..probe]
        .rfind("#[cfg(")
        .expect("the scratch probe is gated");
    assert!(
        encoder_source[gate..probe].starts_with("#[cfg(all(test, feature = \"compression\"))]"),
        "{}",
        &encoder_source[gate..probe]
    );
    let test_source = include_str!("payload_tests.rs");
    let reader = test_source
        .find("fn the_scratch_buffers_keep_their_high_water_length_across_payloads")
        .expect("the scratch test is here");
    assert!(
        test_source[..reader]
            .trim_end()
            .ends_with("#[cfg(feature = \"compression\")]\n#[test]")
    );
}

/// the raw form is a native-endian cast and the shuffled form is read as little-endian,
/// so the module must keep refusing a big-endian build at compile time.
#[test]
fn a_big_endian_build_is_refused_at_compile_time() {
    let module = include_str!("mod.rs");
    assert!(
        module.contains("#[cfg(target_endian = \"big\")]\ncompile_error!(")
            || module.contains("#[cfg(target_endian = \"big\")]\r\ncompile_error!("),
        "radiance/mod.rs lost its big-endian compile_error"
    );
}

/// The exact boundary of check 1 (the module doc comment's ordered list) --
/// `16 * 2_796_202 * 12 == 536_870_784`, 128 bytes under
/// `framing::MAX_FRAME_LEN` (`536_870_912`). At this size the dimensions themselves pass,
/// so a deliberately wrong `raw_len` (`0`) reaches check 2 instead
/// (`RawLenMismatch`), never `TooLarge`.
#[test]
fn dimensions_exactly_at_the_max_frame_len_boundary_reach_the_raw_len_check() {
    let err = decode_payload(RAW, 0, &[], 16, 2_796_202).unwrap_err();
    assert!(
        matches!(err, RadianceError::RawLenMismatch { .. }),
        "{err:?}"
    );
}

/// One pixel row past that boundary -- `16 * 2_796_203 * 12 == 536_870_976`,
/// exceeding `MAX_FRAME_LEN` by 64 bytes -- is `TooLarge`, even with a `raw_len` that
/// (falsely) matches those dimensions exactly, proving check 1 runs before check 2 ever
/// looks at `raw_len` at all.
#[test]
fn one_row_past_the_max_frame_len_boundary_is_too_large() {
    let err = decode_payload(RAW, 16 * 2_796_203 * 12, &[], 16, 2_796_203).unwrap_err();
    assert_eq!(
        err,
        RadianceError::TooLarge {
            width: 16,
            height: 2_796_203
        }
    );
}

/// Expansion bomb: a tiny payload that inflates to 64x the declared `raw_len` fails to
/// decode -- the output buffer is exactly `raw_len`, never grown.
#[cfg(feature = "compression")]
#[test]
fn an_expansion_bomb_is_rejected() {
    let (width, height) = (64, 64);
    let raw_len = width * height * 12;
    let huge = vec![0_u8; raw_len as usize * 64];
    for encoding in [
        PayloadEncoding::ShuffleZstd { level: 1 },
        PayloadEncoding::ShuffleLz4,
    ] {
        let mut encoder = PayloadEncoder::new(encoding);
        let bomb = encoder.encode(&huge);
        assert_eq!(bomb.encoding, encoding, "zeros must compress");
        assert!(
            bomb.bytes.len() < raw_len as usize,
            "the bomb must be small"
        );
        let err = decode_payload(encoding, raw_len, bomb.bytes, width, height).unwrap_err();
        assert_eq!(
            err,
            RadianceError::DecompressFailed(encoding),
            "{encoding:?}"
        );
    }
}

/// A payload that decodes to fewer bytes than `raw_len` is rejected as short.
#[cfg(feature = "compression")]
#[test]
fn a_short_payload_is_rejected() {
    let (width, height) = (16, 16);
    let raw_len = width * height * 12;
    let half = smooth_payload((width * height / 2) as usize);
    for encoding in [
        PayloadEncoding::ShuffleZstd { level: 1 },
        PayloadEncoding::ShuffleLz4,
    ] {
        let mut encoder = PayloadEncoder::new(encoding);
        let short = encoder.encode(&half);
        assert_eq!(short.encoding, encoding);
        let err = decode_payload(encoding, raw_len, short.bytes, width, height).unwrap_err();
        assert!(
            matches!(
                err,
                RadianceError::ShortOutput { .. } | RadianceError::DecompressFailed(_)
            ),
            "{encoding:?}: {err:?}"
        );
    }
}

/// Garbage bytes claiming to be compressed are rejected, not decoded into noise.
#[cfg(feature = "compression")]
#[test]
fn corrupt_compressed_bytes_are_rejected() {
    let garbage = [0xFF_u8; 64];
    for encoding in [
        PayloadEncoding::ShuffleZstd { level: 1 },
        PayloadEncoding::ShuffleLz4,
    ] {
        assert!(decode_payload(encoding, 48, &garbage, 2, 2).is_err());
    }
}

/// Without the `compression` feature a compressed header is refused cleanly.
#[cfg(not(feature = "compression"))]
#[test]
fn a_build_without_compression_refuses_compressed_payloads() {
    let encoding = PayloadEncoding::ShuffleLz4;
    assert_eq!(
        decode_payload(encoding, 48, &[1, 2, 3], 2, 2).unwrap_err(),
        RadianceError::UnsupportedEncoding(encoding)
    );
    assert_eq!(PayloadEncoder::new(encoding).encoding(), RAW);
}

/// A zero-area payload decodes to nothing under every encoding.
#[test]
fn zero_area_payloads_decode_to_nothing() {
    for encoding in supported_encodings() {
        assert_eq!(
            decode_payload(encoding, 0, &[], 0, 0).unwrap(),
            Vec::<Vec3>::new()
        );
    }
}

/// `decode_and_add` refuses an accumulator of the wrong size and leaves it untouched.
#[test]
fn decode_and_add_rejects_a_mismatched_accumulator() {
    let raw = smooth_payload(4);
    let raw_len = u32::try_from(raw.len()).expect("a four-pixel payload is tiny");
    let mut acc = vec![Vec3::ONE; 3];
    let err = PayloadDecoder::new()
        .decode_and_add(RAW, raw_len, &raw, 2, 2, &mut acc)
        .unwrap_err();
    assert!(matches!(err, RadianceError::LengthMismatch { .. }));
    assert!(acc.iter().all(|v| *v == Vec3::ONE));
}
