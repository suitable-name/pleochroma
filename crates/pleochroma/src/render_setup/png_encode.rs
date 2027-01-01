//! In-memory PNG encoding with an embedded ICC profile for wide-gamut color spaces.
//!
//! Behind the `hdr` feature, which already pulls in the `image` crate (for
//! `renderer::env_map`'s Radiance `.hdr` decoding); PNG needs only its `png` codec.
//!
//! [`encode_png_with_icc`] is pure and in-memory, so the desktop viewer (which writes the
//! bytes to a file) and the browser app (which hands them to a download) produce
//! byte-identical PNGs for the same pixel buffer and color space.

use super::icc_profile;
use crate::color::ColorSpace;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

/// Encodes `rgba` (`width * height * 4` bytes) as PNG bytes.
///
/// `ColorSpace::Srgb` is written untagged -- every viewer already assumes sRGB for an
/// unlabeled PNG. Any other space embeds an ICC profile ([`icc_profile::build`])
/// first: an untagged Display P3/Rec.2020 PNG would be silently misread as sRGB.
///
/// # Errors
///
/// Returns `Err` when `rgba`'s length doesn't match `width * height * 4`, or when the
/// underlying PNG encoder itself fails (in practice, only for a write failure into the
/// in-memory buffer, which does not happen).
pub fn encode_png_with_icc(
    rgba: &[u8],
    width: u32,
    height: u32,
    color_space: ColorSpace,
) -> Result<Vec<u8>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if expected != Some(rgba.len()) {
        return Err("Internal error: pixel buffer size did not match dimensions.".to_string());
    }

    let mut bytes = Vec::new();
    let mut encoder = PngEncoder::new(&mut bytes);
    if color_space != ColorSpace::Srgb {
        encoder
            .set_icc_profile(icc_profile::build(color_space))
            // PNG can carry a profile, so this never fails; propagated rather than unwrapped.
            .map_err(|e| e.to_string())?;
    }
    encoder
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// The catalogue-preview PNG for a float radiance sum: `accum` divided by `samples`,
/// tone-mapped to sRGB ([`crate::renderer::tonemap::tonemap_to_rgba`]) and encoded untagged.
///
/// Shared by the local preview path and a remote worker's `BATCH_ITEM_DONE`, so both give
/// byte-identical output for the same sum. `None` when `accum` is not `width * height` long
/// or the encoder fails. `samples` of zero counts as one.
#[must_use]
pub fn encode_preview_png(
    width: u32,
    height: u32,
    accum: &[glam::Vec3],
    samples: u32,
) -> Option<Vec<u8>> {
    if (width as usize).checked_mul(height as usize) != Some(accum.len()) {
        return None;
    }
    let rgba = crate::renderer::tonemap::tonemap_to_rgba(accum, 1.0 / samples.max(1) as f32);
    encode_png_with_icc(&rgba, width, height, ColorSpace::Srgb).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_png_is_the_srgb_tone_map_of_the_averaged_sum() {
        let accum: Vec<glam::Vec3> = (0..12)
            .map(|i| glam::Vec3::new(0.2, 0.3, 0.1) * (i as f32 + 1.0) * 8.0)
            .collect();
        let png = encode_preview_png(4, 3, &accum, 8).expect("a well-formed sum encodes");
        let rgba = crate::renderer::tonemap::tonemap_to_rgba(&accum, 1.0 / 8.0);
        let expected = encode_png_with_icc(&rgba, 4, 3, ColorSpace::Srgb).unwrap();
        assert_eq!(png, expected);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn preview_png_refuses_a_wrongly_sized_sum() {
        assert!(encode_preview_png(4, 3, &[glam::Vec3::ZERO; 11], 1).is_none());
    }

    fn fixed_rgba(width: u32, height: u32) -> Vec<u8> {
        (0..width * height * 4)
            .map(|i| (i * 37 + 11).to_le_bytes()[0])
            .collect()
    }

    #[test]
    fn rejects_a_mismatched_buffer_size() {
        let err = encode_png_with_icc(&[0, 0, 0, 0], 2, 2, ColorSpace::Srgb).unwrap_err();
        assert!(err.contains("did not match dimensions"));
    }

    /// Dimensions whose pixel count overflows `usize` are refused with the size error, not
    /// wrapped into a length that passes the check.
    #[test]
    fn rejects_dimensions_whose_byte_count_overflows() {
        let err = encode_png_with_icc(&[], u32::MAX, u32::MAX, ColorSpace::Srgb).unwrap_err();
        assert!(err.contains("did not match dimensions"));
    }

    #[test]
    fn srgb_and_display_p3_encode_to_different_bytes_for_the_same_pixels() {
        let rgba = fixed_rgba(4, 3);
        let srgb = encode_png_with_icc(&rgba, 4, 3, ColorSpace::Srgb).unwrap();
        let p3 = encode_png_with_icc(&rgba, 4, 3, ColorSpace::DisplayP3).unwrap();
        assert_ne!(srgb, p3, "an embedded ICC profile must change the bytes");
    }

    #[test]
    fn the_embedded_profile_is_the_one_built_for_the_space() {
        use image::{ImageDecoder, codecs::png::PngDecoder};
        use std::io::Cursor;

        let rgba = fixed_rgba(4, 3);
        for space in [
            ColorSpace::DisplayP3,
            ColorSpace::Rec2020,
            ColorSpace::AcesCg,
        ] {
            let bytes = encode_png_with_icc(&rgba, 4, 3, space).unwrap();
            let mut decoder = PngDecoder::new(Cursor::new(&bytes)).expect("a valid PNG");
            let profile = decoder.icc_profile().expect("a readable profile slot");
            assert_eq!(profile, Some(icc_profile::build(space)), "{space:?}");
        }
        let bytes = encode_png_with_icc(&rgba, 4, 3, ColorSpace::Srgb).unwrap();
        let mut decoder = PngDecoder::new(Cursor::new(&bytes)).expect("a valid PNG");
        assert_eq!(decoder.icc_profile().expect("a readable slot"), None);
    }

    #[test]
    fn encoding_is_deterministic_for_identical_input() {
        let rgba = fixed_rgba(5, 5);
        let a = encode_png_with_icc(&rgba, 5, 5, ColorSpace::Rec2020).unwrap();
        let b = encode_png_with_icc(&rgba, 5, 5, ColorSpace::Rec2020).unwrap();
        assert_eq!(a, b);
    }
}
