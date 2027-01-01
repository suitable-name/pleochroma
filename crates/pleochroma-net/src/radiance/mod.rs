//! Codec for the per-frame radiance buffer.
//!
//! `Vec<Vec3>`, one running XYZ sum per pixel -- the other half of the wire protocol
//! besides [`crate::scene::SceneState`].
//!
//! Raw POD bytes via `bytemuck::cast_slice`, not `postcard`: unlike `SceneState` (a few
//! kilobytes, sent once per camera change, where serialisation cost doesn't matter), the
//! radiance buffer is potentially megapixels of `Vec3` sent every sample batch on the
//! hot path, and is already a flat float array -- a serialization framework would only
//! add per-element framing and copies.
//!
//! Requires glam's `bytemuck` cargo feature (`pleochroma-net`'s `Cargo.toml` enables
//! it), since `glam::Vec3` isn't `bytemuck::Pod` otherwise. `Vec3` on this target is
//! exactly `3 * size_of::<f32>()` bytes, `f32`-aligned, no padding (unlike the
//! SIMD-aligned `Vec3A`), so the cast is a straight reinterpretation.
//!
//! # Payload encodings
//!
//! On the wire a payload may also be byte-shuffled and compressed losslessly
//! ([`payload`], [`shuffle`]); the functions in this file handle the raw form only.
//! A receiver decodes a `FRAME`/`PREVIEW` through [`payload::PayloadDecoder`] (as
//! `crate::client::Accumulator` does), which dispatches on the header's `encoding` and
//! enforces the bounded-decode rules documented there.
//!
//! The raw form is the target's byte order cast in place, and the shuffled form is read
//! as little-endian, so the two agree only on a little-endian target; a big-endian build
//! is refused at compile time.

#[cfg(target_endian = "big")]
compile_error!("radiance payloads are little-endian; a big-endian target is not supported");

pub mod payload;
#[cfg(test)]
mod payload_tests;
pub mod shuffle;
#[cfg(test)]
pub(crate) mod test_support;

pub use payload::{EncodedPayload, PayloadDecoder, PayloadEncoder};

use crate::{framing::MAX_FRAME_LEN, messages::PayloadEncoding};
use glam::Vec3;

/// Byte size of one radiance sample on the wire (one pixel's running XYZ sum).
pub const BYTES_PER_PIXEL: usize = size_of::<Vec3>();

/// The byte length of a `width * height` radiance buffer: `width * height *`
/// [`BYTES_PER_PIXEL`], computed with checked arithmetic.
///
/// `None` when the product overflows or exceeds `framing::MAX_FRAME_LEN`, the cap every
/// payload is held to. Every size a peer's header names goes through this function, so no
/// product of two header values can wrap.
#[must_use]
pub fn checked_frame_len(width: u32, height: u32) -> Option<usize> {
    let pixels = u64::from(width) * u64::from(height);
    let bytes = pixels.checked_mul(BYTES_PER_PIXEL as u64)?;
    if bytes > u64::from(MAX_FRAME_LEN) {
        return None;
    }
    usize::try_from(bytes).ok()
}

/// Reinterprets a radiance buffer as raw little-endian POD bytes -- no allocation, no copy.
///
/// Ready to hand straight to a writer as a `FRAME`/`PREVIEW` message's payload: a
/// reinterpreted view over `buffer`'s own storage. The zero-copy counterpart of
/// [`encode`], which copies. A hot path that writes a delta every tick should use this.
#[must_use]
pub fn as_bytes(buffer: &[Vec3]) -> &[u8] {
    bytemuck::cast_slice(buffer)
}

/// Encodes a radiance buffer as raw little-endian POD bytes, ready to send as a
/// `FRAME` message's `xyz_bytes` payload. The inverse of [`decode`].
///
/// A thin `.to_vec()` wrapper over [`as_bytes`] -- see that function's doc comment for
/// the zero-copy alternative a hot path should prefer.
#[must_use]
pub fn encode(buffer: &[Vec3]) -> Vec<u8> {
    as_bytes(buffer).to_vec()
}

/// Why a radiance payload, or a frame that carries one, was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RadianceError {
    /// `bytes.len()` didn't equal `width * height` times [`BYTES_PER_PIXEL`]. Covers
    /// short, long, AND empty payloads uniformly (empty against nonzero dimensions is
    /// just `expected != 0, got == 0`).
    LengthMismatch {
        width: u32,
        height: u32,
        expected_bytes: usize,
        got_bytes: usize,
    },
    /// `bytes` was the right length but not aligned for a `&[Vec3]` reinterpretation.
    /// [`decode`] and [`decode_borrowed`] reject it rather than reinterpret misaligned bytes
    /// as `Vec3`, which would be UB; [`PayloadDecoder`] reads such a payload value by value
    /// instead and never reports this.
    Misaligned,
    /// `width * height * 12` overflows or exceeds `framing::MAX_FRAME_LEN`, the cap every raw
    /// payload is already held to -- rejected before allocating anything
    /// ([`checked_frame_len`]).
    TooLarge { width: u32, height: u32 },
    /// The header's `raw_len` disagrees with `width * height * 12` (a lying or
    /// mismatched header) -- rejected before any decompression starts.
    RawLenMismatch {
        width: u32,
        height: u32,
        expected_bytes: usize,
        raw_len: u32,
    },
    /// The header names an encoding this build cannot decode (built without the
    /// `compression` feature).
    UnsupportedEncoding(PayloadEncoding),
    /// The codec rejected the payload -- corrupt data, or output that would exceed
    /// `raw_len` (a decompression bomb). The codec's own message is logged at `warn!`.
    DecompressFailed(PayloadEncoding),
    /// The payload decompressed to fewer than `raw_len` bytes.
    ShortOutput {
        expected_bytes: usize,
        got_bytes: usize,
    },
    /// A `FRAME` whose `[first_sample, first_sample + samples)` lies outside the sample
    /// range `[start, end)` the request asked for -- a peer tracing indices it was never
    /// assigned.
    FrameOutsideRange {
        first_sample: u32,
        samples: u32,
        start: u32,
        end: u32,
    },
    /// A `FRAME` that would bring the epoch's cumulative sample count over the requested
    /// range's width -- an overlapping or over-reported contribution.
    SampleCountOverrun { cumulative: u32, range_len: u32 },
    /// A `FRAME` that claims `samples == 0` yet carries a payload.
    ZeroSampleFrame,
    /// A `FRAME` whose own `width` x `height` differs from the accumulator's -- refused before
    /// anything is summed.
    FrameSizeMismatch {
        width: u32,
        height: u32,
        expected_width: u32,
        expected_height: u32,
    },
    /// A `PREVIEW` with more pixels than the accumulator's own frame. A preview is a reduced
    /// picture of the frame, never a larger one.
    PreviewLargerThanFrame {
        width: u32,
        height: u32,
        frame_width: u32,
        frame_height: u32,
    },
    /// A `FRAME` that arrived after the `DONE` or the `ERROR` of its own request.
    FrameAfterEnd,
    /// A display picture (`DISPLAY_FRAME`, `FINAL_IMAGE`) of `width * height * 4` bytes over
    /// `framing::MAX_FRAME_LEN`, or whose product overflows.
    PictureTooLarge { width: u32, height: u32 },
    /// A raw RGBA8 display picture whose payload is not `width * height * 4` bytes.
    PictureLengthMismatch {
        width: u32,
        height: u32,
        expected_bytes: usize,
        got_bytes: usize,
    },
    /// A `FRAME` of a contiguous request that does not start where the previous ones ended.
    FrameNotContiguous { first_sample: u32, expected: u32 },
    /// A header whose lost light (failed solves, pixels) a picture of `frame_pixels` pixels
    /// cannot have lost.
    LostLightMismatch {
        solves: u64,
        pixels: u32,
        frame_pixels: u64,
    },
}

impl std::fmt::Display for RadianceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LengthMismatch {
                width,
                height,
                expected_bytes,
                got_bytes,
            } => write!(
                f,
                "radiance payload for {width}x{height} must be {expected_bytes} bytes, got {got_bytes}"
            ),
            Self::Misaligned => write!(f, "radiance payload is not f32-aligned"),
            Self::TooLarge { width, height } => write!(
                f,
                "a {width}x{height} radiance payload would exceed the {} byte frame cap",
                crate::framing::MAX_FRAME_LEN
            ),
            Self::RawLenMismatch {
                width,
                height,
                expected_bytes,
                raw_len,
            } => write!(
                f,
                "header raw_len {raw_len} disagrees with {width}x{height} = {expected_bytes} bytes"
            ),
            Self::UnsupportedEncoding(e) => {
                write!(f, "payload encoding {e:?} is not supported by this build")
            }
            Self::DecompressFailed(e) => write!(
                f,
                "{e:?} payload failed to decompress within its declared raw_len"
            ),
            Self::ShortOutput {
                expected_bytes,
                got_bytes,
            } => write!(
                f,
                "payload decompressed to {got_bytes} bytes, raw_len is {expected_bytes}"
            ),
            Self::FrameOutsideRange {
                first_sample,
                samples,
                start,
                end,
            } => write!(
                f,
                "FRAME [{first_sample}, +{samples}) lies outside the requested sample range [{start}, {end})"
            ),
            Self::SampleCountOverrun {
                cumulative,
                range_len,
            } => write!(
                f,
                "FRAME would bring the cumulative sample count to {cumulative}, over the requested range's width {range_len}"
            ),
            Self::ZeroSampleFrame => write!(f, "FRAME claims zero samples but carries a payload"),
            Self::FrameSizeMismatch {
                width,
                height,
                expected_width,
                expected_height,
            } => write!(
                f,
                "FRAME is {width}x{height}, this request renders {expected_width}x{expected_height}"
            ),
            Self::PreviewLargerThanFrame {
                width,
                height,
                frame_width,
                frame_height,
            } => write_preview_too_large(f, (*width, *height), (*frame_width, *frame_height)),
            Self::PictureTooLarge { width, height } => write_picture_too_large(f, *width, *height),
            Self::PictureLengthMismatch {
                width,
                height,
                expected_bytes,
                got_bytes,
            } => write_picture_length(f, (*width, *height), *expected_bytes, *got_bytes),
            Self::FrameAfterEnd => {
                write!(f, "FRAME arrived after the DONE or ERROR of its request")
            }
            Self::LostLightMismatch {
                solves,
                pixels,
                frame_pixels,
            } => write!(
                f,
                "a header names {solves} failed solves in {pixels} pixels of a \
                 {frame_pixels}-pixel picture"
            ),
            Self::FrameNotContiguous {
                first_sample,
                expected,
            } => write!(
                f,
                "FRAME starts at sample {first_sample}, the next contiguous sample is {expected}"
            ),
        }
    }
}

impl std::error::Error for RadianceError {}

/// The sentence of [`RadianceError::PreviewLargerThanFrame`].
fn write_preview_too_large(
    f: &mut std::fmt::Formatter<'_>,
    (width, height): (u32, u32),
    (frame_width, frame_height): (u32, u32),
) -> std::fmt::Result {
    write!(
        f,
        "PREVIEW of {width}x{height} is larger than the {frame_width}x{frame_height} frame"
    )
}

/// The sentence of [`RadianceError::PictureTooLarge`].
fn write_picture_too_large(
    f: &mut std::fmt::Formatter<'_>,
    width: u32,
    height: u32,
) -> std::fmt::Result {
    write!(
        f,
        "a {width}x{height} picture would exceed the {MAX_FRAME_LEN} byte frame cap"
    )
}

/// The sentence of [`RadianceError::PictureLengthMismatch`].
fn write_picture_length(
    f: &mut std::fmt::Formatter<'_>,
    (width, height): (u32, u32),
    expected_bytes: usize,
    got_bytes: usize,
) -> std::fmt::Result {
    write!(
        f,
        "RGBA8 picture of {width}x{height} must be {expected_bytes} bytes, got {got_bytes}"
    )
}

/// Decodes a `FRAME` message's raw `xyz_bytes` payload back into a radiance buffer.
/// Validates its length against the frame's declared `width * height` before
/// accumulating a single sample.
///
/// # Errors
///
/// Returns [`RadianceError::TooLarge`] if `width * height` pixels overflow or exceed the
/// frame cap ([`checked_frame_len`]), [`RadianceError::LengthMismatch`] if `bytes.len()`
/// isn't exactly `width * height` times [`BYTES_PER_PIXEL`], or
/// [`RadianceError::Misaligned`] if `bytes` is the right length but not aligned for
/// reinterpretation as `&[Vec3]`.
pub fn decode(bytes: &[u8], width: u32, height: u32) -> Result<Vec<Vec3>, RadianceError> {
    decode_borrowed(bytes, width, height).map(<[Vec3]>::to_vec)
}

/// The zero-copy counterpart of [`decode`]: same validation, but returns a borrow.
///
/// Validates `bytes` identically to [`decode`] (same length checks, same zero-area
/// short-circuit, same [`RadianceError`] conditions) but returns a borrowed `&[Vec3]`
/// reinterpreting `bytes` in place rather than an owned, freshly allocated `Vec<Vec3>`.
/// Intended for a caller that only needs to read the decoded buffer once and
/// immediately (e.g. summing it into an accumulator) -- `decode`'s `to_vec()` is a full
/// extra copy of the whole frame that such a caller never needed in the first place.
///
/// # Errors
///
/// Identical conditions to [`decode`]: [`RadianceError::TooLarge`],
/// [`RadianceError::LengthMismatch`] or [`RadianceError::Misaligned`].
pub fn decode_borrowed(bytes: &[u8], width: u32, height: u32) -> Result<&[Vec3], RadianceError> {
    let expected_bytes =
        checked_frame_len(width, height).ok_or(RadianceError::TooLarge { width, height })?;
    let expected_pixels = expected_bytes / BYTES_PER_PIXEL;
    if bytes.len() != expected_bytes {
        return Err(RadianceError::LengthMismatch {
            width,
            height,
            expected_bytes,
            got_bytes: bytes.len(),
        });
    }
    if expected_pixels == 0 {
        // `try_cast_slice` on a zero-length slice can report a harmless alignment
        // mismatch on its dangling pointer; short-circuit to avoid masking a real
        // length-mismatch failure.
        return Ok(&[]);
    }
    bytemuck::try_cast_slice::<u8, Vec3>(bytes).map_or(Err(RadianceError::Misaligned), Ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_per_pixel_matches_three_f32s() {
        assert_eq!(BYTES_PER_PIXEL, 12);
    }

    /// dimensions whose byte product wraps `u64` (3 * 2^64 for 2^31 x 2^31) are refused, not
    /// read as an empty buffer; a product that fits is returned and one past the cap is refused.
    #[test]
    fn checked_frame_len_refuses_overflow_and_oversize() {
        assert_eq!(checked_frame_len(1 << 31, 1 << 31), None);
        assert_eq!(checked_frame_len(u32::MAX, u32::MAX), None);
        assert_eq!(checked_frame_len(0, 7), Some(0));
        assert_eq!(checked_frame_len(3, 2), Some(72));
        assert_eq!(checked_frame_len(16, 2_796_202), Some(16 * 2_796_202 * 12));
        assert_eq!(checked_frame_len(16, 2_796_203), None);
    }

    #[test]
    fn decode_borrowed_refuses_dimensions_whose_byte_product_wraps() {
        assert_eq!(
            decode_borrowed(&[], 1 << 31, 1 << 31),
            Err(RadianceError::TooLarge {
                width: 1 << 31,
                height: 1 << 31
            })
        );
    }

    #[test]
    fn as_bytes_matches_encode() {
        let buffer = vec![Vec3::new(1.0, 2.0, 3.0), Vec3::new(-0.5, f32::MAX, 0.0)];
        assert_eq!(as_bytes(&buffer), encode(&buffer).as_slice());
    }

    #[test]
    fn round_trips_bit_exactly() {
        let buffer = vec![
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(-0.5, f32::MAX, 0.0),
            Vec3::ZERO,
        ];
        let bytes = encode(&buffer);
        let decoded = decode(&bytes, 3, 1).unwrap();
        assert_eq!(buffer, decoded);
    }

    #[test]
    fn decode_borrowed_agrees_with_decode() {
        let buffer = vec![
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(-0.5, f32::MAX, 0.0),
            Vec3::ZERO,
        ];
        let bytes = encode(&buffer);
        let owned = decode(&bytes, 3, 1).unwrap();
        let borrowed = decode_borrowed(&bytes, 3, 1).unwrap();
        assert_eq!(owned.as_slice(), borrowed);
    }

    #[test]
    fn decode_borrowed_rejects_short_payload() {
        let buffer = vec![Vec3::ONE; 4];
        let bytes = encode(&buffer);
        let short = &bytes[..bytes.len() - 1];
        assert!(matches!(
            decode_borrowed(short, 2, 2),
            Err(RadianceError::LengthMismatch { .. })
        ));
    }

    #[test]
    fn decode_borrowed_accepts_empty_payload_for_zero_area() {
        assert_eq!(decode_borrowed(&[], 0, 0).unwrap(), &[] as &[Vec3]);
    }

    #[test]
    fn rejects_short_payload() {
        let buffer = vec![Vec3::ONE; 4];
        let bytes = encode(&buffer);
        let short = &bytes[..bytes.len() - 1];
        assert!(matches!(
            decode(short, 2, 2),
            Err(RadianceError::LengthMismatch { .. })
        ));
    }

    #[test]
    fn rejects_long_payload() {
        let buffer = vec![Vec3::ONE; 4];
        let mut bytes = encode(&buffer);
        bytes.push(0);
        assert!(matches!(
            decode(&bytes, 2, 2),
            Err(RadianceError::LengthMismatch { .. })
        ));
    }

    #[test]
    fn rejects_empty_payload_against_nonzero_dimensions() {
        assert!(matches!(
            decode(&[], 2, 2),
            Err(RadianceError::LengthMismatch { .. })
        ));
    }

    #[test]
    fn accepts_empty_payload_for_zero_area() {
        assert_eq!(decode(&[], 0, 0).unwrap(), Vec::<Vec3>::new());
    }
}
