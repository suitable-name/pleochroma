//! Lossless encode/decode of the 8-bit picture payloads.
//!
//! `DISPLAY_FRAME` (live view, `TransferMode::DisplayOnly`) and `FINAL_IMAGE` (the reply
//! to a `FinalImageRequest`).
//!
//! The pixels are RGBA8, row-major, top row first, `width * height * 4` bytes -- already
//! tone-mapped, so nothing here touches radiance. On the wire they travel as
//! [`DisplayEncoding::Rgba8`] (raw) or [`DisplayEncoding::Png`] (the `png` crate already
//! in the workspace via `image`; no QOI crate is in `Cargo.lock`). PNG is lossless, so the
//! decoded pixels equal the encoded ones byte for byte.
//!
//! # Bounded decoding
//!
//! [`decode_rgba8_cow`] is given the dimensions from the event header and refuses anything
//! else: a PNG whose own `IHDR` disagrees with them, that is not 8-bit RGBA, or whose
//! `width * height * 4` exceeds `framing::MAX_FRAME_LEN`. The output buffer is exactly
//! `width * height * 4` bytes, allocated only after those checks, and the decoder's own
//! working memory is capped by `png::Limits`.

use crate::{framing::MAX_FRAME_LEN, messages::DisplayEncoding};

/// Why a display payload could not be encoded or decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DisplayError {
    /// `width * height * 4` exceeds `framing::MAX_FRAME_LEN`.
    TooLarge { width: u32, height: u32 },
    /// The raw RGBA8 bytes are not `width * height * 4` long.
    LengthMismatch {
        expected_bytes: usize,
        got_bytes: usize,
    },
    /// The PNG's own header disagrees with the event header, or is not 8-bit RGBA.
    HeaderMismatch(String),
    /// The PNG codec failed (corrupt data, limits exceeded).
    Codec(String),
    /// This build has no PNG codec (built without the `compression` feature).
    Unsupported(DisplayEncoding),
}

impl std::fmt::Display for DisplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { width, height } => write!(
                f,
                "a {width}x{height} RGBA8 picture would exceed the {MAX_FRAME_LEN} byte frame cap"
            ),
            Self::LengthMismatch {
                expected_bytes,
                got_bytes,
            } => write!(
                f,
                "RGBA8 picture must be {expected_bytes} bytes, got {got_bytes}"
            ),
            Self::HeaderMismatch(m) => write!(f, "PNG header mismatch: {m}"),
            Self::Codec(m) => write!(f, "PNG codec error: {m}"),
            Self::Unsupported(e) => {
                write!(f, "display encoding {e:?} is not supported by this build")
            }
        }
    }
}

impl std::error::Error for DisplayError {}

/// `width * height * 4`, refusing anything over `framing::MAX_FRAME_LEN`.
///
/// The product is checked: dimensions whose byte count wraps are refused like oversized ones.
///
/// # Errors
///
/// [`DisplayError::TooLarge`] past the cap or on overflow.
pub fn rgba8_len(width: u32, height: u32) -> Result<usize, DisplayError> {
    let too_large = || DisplayError::TooLarge { width, height };
    let len = (u64::from(width) * u64::from(height))
        .checked_mul(4)
        .ok_or_else(too_large)?;
    if len > u64::from(MAX_FRAME_LEN) {
        return Err(too_large());
    }
    usize::try_from(len).map_err(|_| too_large())
}

/// Encodes `rgba` (`width * height * 4` bytes) as `encoding`.
///
/// # Errors
///
/// [`DisplayError::LengthMismatch`]/[`DisplayError::TooLarge`] for a wrongly sized
/// input, [`DisplayError::Codec`] if the PNG encoder fails, or
/// [`DisplayError::Unsupported`] for PNG on a build without `compression`.
pub fn encode_rgba8(
    encoding: DisplayEncoding,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, DisplayError> {
    let expected = rgba8_len(width, height)?;
    if rgba.len() != expected {
        return Err(DisplayError::LengthMismatch {
            expected_bytes: expected,
            got_bytes: rgba.len(),
        });
    }
    match encoding {
        DisplayEncoding::Rgba8 => Ok(rgba.to_vec()),
        DisplayEncoding::Png => encode_png(width, height, rgba),
    }
}

/// Encodes `rgba` as `preferred`, or as raw RGBA8 when that is not larger.
///
/// PNG of noisy pixels is no smaller than the pixels (plus headers), and a build without the
/// PNG codec cannot encode it at all. Returns the encoding the event header must carry
/// together with the bytes.
///
/// # Errors
///
/// [`DisplayError::LengthMismatch`]/[`DisplayError::TooLarge`] for a wrongly sized input,
/// [`DisplayError::Codec`] if the PNG encoder fails.
pub fn encode_rgba8_smallest(
    preferred: DisplayEncoding,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(DisplayEncoding, Vec<u8>), DisplayError> {
    match encode_rgba8(preferred, width, height, rgba) {
        Ok(bytes) if preferred == DisplayEncoding::Rgba8 || bytes.len() < rgba.len() => {
            Ok((preferred, bytes))
        }
        Ok(_) | Err(DisplayError::Unsupported(_)) => Ok((DisplayEncoding::Rgba8, rgba.to_vec())),
        Err(e) => Err(e),
    }
}

/// Decodes a display payload to exactly `width * height * 4` RGBA8 bytes -- see the
/// module doc comment's "Bounded decoding".
///
/// A [`DisplayEncoding::Rgba8`] payload of the right length is returned as a borrow of
/// `bytes`, a PNG as the decoded buffer.
///
/// # Errors
///
/// Any [`DisplayError`] from those checks, or [`DisplayError::Unsupported`] for PNG on a
/// build without `compression`.
pub fn decode_rgba8_cow(
    encoding: DisplayEncoding,
    width: u32,
    height: u32,
    bytes: &[u8],
) -> Result<std::borrow::Cow<'_, [u8]>, DisplayError> {
    let expected = rgba8_len(width, height)?;
    match encoding {
        DisplayEncoding::Rgba8 => {
            if bytes.len() == expected {
                Ok(std::borrow::Cow::Borrowed(bytes))
            } else {
                Err(DisplayError::LengthMismatch {
                    expected_bytes: expected,
                    got_bytes: bytes.len(),
                })
            }
        }
        DisplayEncoding::Png => {
            decode_png(width, height, expected, bytes).map(std::borrow::Cow::Owned)
        }
    }
}

#[cfg(feature = "compression")]
fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, DisplayError> {
    let codec = |e: png::EncodingError| DisplayError::Codec(e.to_string());
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(codec)?;
        writer.write_image_data(rgba).map_err(codec)?;
        writer.finish().map_err(codec)?;
    }
    Ok(out)
}

#[cfg(not(feature = "compression"))]
const fn encode_png(_width: u32, _height: u32, _rgba: &[u8]) -> Result<Vec<u8>, DisplayError> {
    Err(DisplayError::Unsupported(DisplayEncoding::Png))
}

#[cfg(feature = "compression")]
fn decode_png(
    width: u32,
    height: u32,
    expected: usize,
    bytes: &[u8],
) -> Result<Vec<u8>, DisplayError> {
    let codec = |e: png::DecodingError| DisplayError::Codec(e.to_string());
    // Working memory beyond the output buffer: a few rows plus chunk buffers.
    let limits = png::Limits {
        bytes: (expected / 4).clamp(1 << 20, 64 << 20),
    };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
    let info = decoder.read_header_info().map_err(codec)?;
    if info.width != width
        || info.height != height
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
        || info.interlaced
    {
        return Err(DisplayError::HeaderMismatch(format!(
            "expected {width}x{height} 8-bit RGBA non-interlaced, got {}x{} {:?} {:?} interlaced={}",
            info.width, info.height, info.color_type, info.bit_depth, info.interlaced
        )));
    }
    let mut reader = decoder.read_info().map_err(codec)?;
    let mut out = vec![0_u8; expected];
    let frame = reader.next_frame(&mut out).map_err(codec)?;
    if frame.buffer_size() != expected {
        return Err(DisplayError::LengthMismatch {
            expected_bytes: expected,
            got_bytes: frame.buffer_size(),
        });
    }
    Ok(out)
}

#[cfg(not(feature = "compression"))]
const fn decode_png(
    _width: u32,
    _height: u32,
    _expected: usize,
    _bytes: &[u8],
) -> Result<Vec<u8>, DisplayError> {
    Err(DisplayError::Unsupported(DisplayEncoding::Png))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`decode_rgba8_cow`] into an owned buffer.
    fn decode_rgba8(
        encoding: DisplayEncoding,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Result<Vec<u8>, DisplayError> {
        decode_rgba8_cow(encoding, width, height, bytes).map(std::borrow::Cow::into_owned)
    }

    fn gradient(width: u32, height: u32) -> Vec<u8> {
        (0..width * height)
            .flat_map(|i| {
                let v = (i % 251) as u8;
                [v, v.wrapping_mul(3), 255 - v, (i % 7) as u8 * 36]
            })
            .collect()
    }

    #[test]
    fn raw_rgba8_round_trips_and_checks_its_length() {
        let rgba = gradient(5, 3);
        let wire = encode_rgba8(DisplayEncoding::Rgba8, 5, 3, &rgba).unwrap();
        assert_eq!(
            decode_rgba8(DisplayEncoding::Rgba8, 5, 3, &wire).unwrap(),
            rgba
        );
        assert!(matches!(
            decode_rgba8(DisplayEncoding::Rgba8, 5, 4, &wire),
            Err(DisplayError::LengthMismatch { .. })
        ));
    }

    #[cfg(feature = "compression")]
    #[test]
    fn png_round_trips_byte_for_byte() {
        let rgba = gradient(97, 41);
        let png = encode_rgba8(DisplayEncoding::Png, 97, 41, &rgba).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(
            decode_rgba8(DisplayEncoding::Png, 97, 41, &png).unwrap(),
            rgba
        );
    }

    /// A PNG whose own header disagrees with the event header is refused before the
    /// output buffer is sized from untrusted data.
    #[cfg(feature = "compression")]
    #[test]
    fn a_png_with_other_dimensions_is_refused() {
        let png = encode_rgba8(DisplayEncoding::Png, 8, 8, &gradient(8, 8)).unwrap();
        assert!(matches!(
            decode_rgba8(DisplayEncoding::Png, 16, 16, &png),
            Err(DisplayError::HeaderMismatch(_))
        ));
    }

    /// Pixels PNG cannot shrink go out as raw RGBA8, and the returned encoding says so.
    #[cfg(feature = "compression")]
    #[test]
    fn smallest_falls_back_to_rgba8_for_incompressible_pixels() {
        let mut state = 0x1234_5679_u32;
        let noise: Vec<u8> = (0..64 * 64 * 4)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 11).to_le_bytes()[0]
            })
            .collect();
        let (encoding, bytes) =
            encode_rgba8_smallest(DisplayEncoding::Png, 64, 64, &noise).unwrap();
        assert_eq!(encoding, DisplayEncoding::Rgba8);
        assert_eq!(bytes, noise);

        let smooth = vec![7_u8; 64 * 64 * 4];
        let (encoding, bytes) =
            encode_rgba8_smallest(DisplayEncoding::Png, 64, 64, &smooth).unwrap();
        assert_eq!(encoding, DisplayEncoding::Png);
        assert!(bytes.len() < smooth.len());
        assert_eq!(
            decode_rgba8(encoding, 64, 64, &bytes).unwrap(),
            smooth,
            "the chosen encoding must decode back to the pixels"
        );
    }

    #[test]
    fn smallest_with_raw_preference_is_a_plain_copy() {
        let rgba = gradient(5, 3);
        assert_eq!(
            encode_rgba8_smallest(DisplayEncoding::Rgba8, 5, 3, &rgba).unwrap(),
            (DisplayEncoding::Rgba8, rgba)
        );
    }

    #[cfg(feature = "compression")]
    #[test]
    fn corrupt_png_bytes_are_refused() {
        assert!(decode_rgba8(DisplayEncoding::Png, 2, 2, &[0x89, b'P', b'N', b'G']).is_err());
    }

    /// Dimensions whose byte product wraps `u64` are refused, not read as zero bytes.
    #[test]
    fn dimensions_whose_byte_product_wraps_are_refused() {
        assert_eq!(
            rgba8_len(1 << 31, 1 << 31),
            Err(DisplayError::TooLarge {
                width: 1 << 31,
                height: 1 << 31
            })
        );
        assert!(rgba8_len(u32::MAX, u32::MAX).is_err());
        assert_eq!(rgba8_len(3, 2), Ok(24));
        assert!(decode_rgba8(DisplayEncoding::Rgba8, 1 << 31, 1 << 31, &[]).is_err());
    }

    #[test]
    fn a_raw_payload_is_borrowed_not_copied() {
        let rgba = gradient(5, 3);
        let decoded = decode_rgba8_cow(DisplayEncoding::Rgba8, 5, 3, &rgba).unwrap();
        assert!(matches!(decoded, std::borrow::Cow::Borrowed(_)));
        assert_eq!(&*decoded, rgba.as_slice());
    }

    /// A PNG of the right size that is RGB, 16-bit or interlaced is refused by its header,
    /// before any pixel is decoded.
    #[cfg(feature = "compression")]
    #[test]
    fn a_png_that_is_not_8_bit_non_interlaced_rgba_is_refused() {
        fn encode(color: png::ColorType, depth: png::BitDepth, bytes_per_pixel: usize) -> Vec<u8> {
            let mut out = Vec::new();
            {
                let mut encoder = png::Encoder::new(&mut out, 4, 4);
                encoder.set_color(color);
                encoder.set_depth(depth);
                let mut writer = encoder.write_header().unwrap();
                writer
                    .write_image_data(&vec![9_u8; 4 * 4 * bytes_per_pixel])
                    .unwrap();
                writer.finish().unwrap();
            }
            out
        }
        let rgb = encode(png::ColorType::Rgb, png::BitDepth::Eight, 3);
        let sixteen = encode(png::ColorType::Rgba, png::BitDepth::Sixteen, 8);
        for png in [rgb, sixteen] {
            assert!(matches!(
                decode_rgba8(DisplayEncoding::Png, 4, 4, &png),
                Err(DisplayError::HeaderMismatch(_))
            ));
        }

        // An interlaced header: signature and IHDR only, which is all the check reads.
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&4_u32.to_be_bytes());
        ihdr.extend_from_slice(&4_u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 1]);
        let mut interlaced = b"\x89PNG\r\n\x1a\n".to_vec();
        interlaced.extend_from_slice(&png_chunk(*b"IHDR", &ihdr));
        assert!(matches!(
            decode_rgba8(DisplayEncoding::Png, 4, 4, &interlaced),
            Err(DisplayError::HeaderMismatch(_))
        ));
    }

    /// One PNG chunk: length, type, data and the CRC-32 over type and data.
    #[cfg(feature = "compression")]
    fn png_chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
        let length = u32::try_from(data.len()).unwrap();
        let mut chunk = Vec::with_capacity(data.len() + 12);
        chunk.extend_from_slice(&length.to_be_bytes());
        chunk.extend_from_slice(&kind);
        chunk.extend_from_slice(data);
        let mut crc = 0xFFFF_FFFF_u32;
        for byte in kind.iter().chain(data) {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        chunk.extend_from_slice(&(!crc).to_be_bytes());
        chunk
    }

    /// `png` charges an ancillary text chunk to the decoder's byte limit while it reads it
    /// (`png` 0.18.1, `StreamingDecoder::read_chunk_data` and `Limits::reserve_bytes`), and a
    /// chunk it cannot hold within the limit ends the decode with `LimitsExceeded`, which
    /// is not one of the benign ancillary errors it skips. The limit for a 4x4 picture is
    /// the 1 MiB floor of `decode_png`, so a 2 MiB `tEXt` chunk is refused as a codec error
    /// and a small one is skipped.
    #[cfg(feature = "compression")]
    #[test]
    fn a_png_with_a_large_text_chunk_is_refused_and_a_small_one_is_skipped() {
        let rgba = gradient(4, 4);
        let plain = encode_rgba8(DisplayEncoding::Png, 4, 4, &rgba).unwrap();
        // The signature (8 bytes) and the 25-byte IHDR chunk come first; a text chunk may
        // sit anywhere before the pixel data.
        let with_text = |value_len: usize| {
            let mut data = b"k\0".to_vec();
            data.resize(2 + value_len, b'a');
            let mut png = plain[..33].to_vec();
            png.extend_from_slice(&png_chunk(*b"tEXt", &data));
            png.extend_from_slice(&plain[33..]);
            png
        };

        assert_eq!(
            decode_rgba8(DisplayEncoding::Png, 4, 4, &with_text(1024)).unwrap(),
            rgba,
            "a small text chunk is skipped and the pixels are unchanged"
        );
        let Err(DisplayError::Codec(message)) =
            decode_rgba8(DisplayEncoding::Png, 4, 4, &with_text(2 << 20))
        else {
            panic!("a 2 MiB text chunk must be refused as a codec error");
        };
        assert!(message.contains("limits"), "{message}");
    }

    /// A PNG cut off inside its pixel data is a codec error, never a short buffer.
    #[cfg(feature = "compression")]
    #[test]
    fn a_png_with_a_truncated_idat_is_refused() {
        let png = encode_rgba8(DisplayEncoding::Png, 64, 64, &gradient(64, 64)).unwrap();
        let cut = &png[..png.len() - png.len() / 3];
        assert!(matches!(
            decode_rgba8(DisplayEncoding::Png, 64, 64, cut),
            Err(DisplayError::Codec(_))
        ));
    }

    #[test]
    fn oversize_dimensions_are_refused_before_allocating() {
        assert_eq!(
            decode_rgba8(DisplayEncoding::Rgba8, 100_000, 100_000, &[]),
            Err(DisplayError::TooLarge {
                width: 100_000,
                height: 100_000
            })
        );
    }

    #[cfg(not(feature = "compression"))]
    #[test]
    fn png_is_unsupported_without_compression() {
        assert_eq!(
            encode_rgba8(DisplayEncoding::Png, 1, 1, &[0; 4]),
            Err(DisplayError::Unsupported(DisplayEncoding::Png))
        );
    }
}
