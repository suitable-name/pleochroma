//! Decoding photo files into [`LinearImage`]s: JPEG, PNG and TIFF here, camera RAW in
//! [`super::raw`]. Built with the `photo-decode` feature only (it needs the `image` crate).
//!
//! Rules:
//!
//! - 8-bit sources go through the inverse sRGB EOTF and carry `non_linear_source = true`.
//! - 16-bit sources are taken as linear when their ICC profile says so (a gamma of 1.0), else
//!   decoded with the sRGB curve and flagged like the 8-bit ones.
//! - 32-bit float sources are linear light by definition and are taken as they are.
//! - A profile of an 8-bit or 16-bit source that does not name itself sRGB is recorded in
//!   [`LinearImage::non_srgb_profile`]: the values are still decoded with the sRGB curve.
//! - Nothing is clamped, white-balanced or color-converted.

use std::path::Path;

use image::{ColorType, DynamicImage, ImageDecoder, ImageReader};

#[cfg(not(target_arch = "wasm32"))]
use super::raw::decode_raw_file;
use super::{
    codes::{from_rgb16, from_srgb8, icc_is_linear, icc_names_srgb},
    exif::parse_image_exif,
    linear::{
        CaptureMeta, LinearImage, MAX_PHOTO_PIXELS, PhotometryError, SourceKind, check_photo_size,
    },
};

/// Decodes a photo file, choosing the decoder from its extension.
///
/// `jpg`, `jpeg`, `png`, `tif` and `tiff` go to the `image` crate, anything else is tried as a
/// camera RAW first and, if rawler refuses it, as an ordinary image. The wasm32 build has no RAW
/// decoder and tries every file as an ordinary image.
///
/// # Errors
///
/// [`PhotometryError`] when the file cannot be read or decoded.
pub fn decode_file(path: &Path) -> Result<LinearImage, PhotometryError> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_default(str::to_ascii_lowercase);
    match extension.as_str() {
        "jpg" | "jpeg" | "png" | "tif" | "tiff" => decode_standard_file(path),
        #[cfg(not(target_arch = "wasm32"))]
        _ => decode_raw_file(path)
            .or_else(|raw_error| after_raw(raw_error, || decode_standard_file(path))),
        #[cfg(target_arch = "wasm32")]
        _ => decode_standard_file(path),
    }
}

/// What a file gives after the RAW decoder refused it with `raw_error`: the picture of
/// `standard`, or else the RAW error. A photo that is too large stays refused, because such a
/// file may also hold a small preview picture that would be read in its place.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn after_raw(
    raw_error: PhotometryError,
    standard: impl FnOnce() -> Result<LinearImage, PhotometryError>,
) -> Result<LinearImage, PhotometryError> {
    if matches!(raw_error, PhotometryError::TooLarge { .. }) {
        return Err(raw_error);
    }
    standard().map_err(|_| raw_error)
}

/// Decodes a JPEG, PNG or TIFF file.
///
/// # Errors
///
/// [`PhotometryError::Io`], [`PhotometryError::Decode`] or [`PhotometryError::TooLarge`].
pub fn decode_standard_file(path: &Path) -> Result<LinearImage, PhotometryError> {
    let bytes = std::fs::read(path).map_err(|e| PhotometryError::Io(e.to_string()))?;
    decode_standard_bytes(&bytes)
}

/// The limits of the `image` decoders: enough for a photo of [`MAX_PHOTO_PIXELS`] pixels in four
/// 32-bit channels, with room for the decoder's own buffers.
pub(super) fn photo_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PHOTO_PIXELS as u64 * 16 + 256 * 1024 * 1024);
    limits
}

/// Decodes the bytes of a JPEG, PNG or TIFF file.
///
/// # Errors
///
/// [`PhotometryError::Decode`], or [`PhotometryError::TooLarge`] for a photo of more than
/// [`MAX_PHOTO_PIXELS`] pixels.
pub fn decode_standard_bytes(bytes: &[u8]) -> Result<LinearImage, PhotometryError> {
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| PhotometryError::Io(e.to_string()))?;
    reader.limits(photo_limits());
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| PhotometryError::Decode(e.to_string()))?;
    let (width, height) = decoder.dimensions();
    check_photo_size(width as usize, height as usize)?;
    let icc = decoder.icc_profile().ok().flatten();
    let picture =
        DynamicImage::from_decoder(decoder).map_err(|e| PhotometryError::Decode(e.to_string()))?;
    let meta = parse_image_exif(bytes);
    linear_from_dynamic(&picture, icc.as_deref(), meta)
}

/// The linear image of a 32-bit float picture: the samples are linear light already.
fn linear_from_float(picture: &DynamicImage) -> Result<LinearImage, PhotometryError> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let rgb = picture.to_rgb32f();
    // NaN has no light; an infinite sample is a blown highlight and stays at the largest value.
    let finite = |v: f32| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(f32::MIN, f32::MAX)
        }
    };
    let pixels = rgb
        .as_raw()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| [finite(c[0]), finite(c[1]), finite(c[2])])
        .collect();
    let mut image = LinearImage::from_pixels(width, height, pixels, SourceKind::Tiff16)?;
    image.non_linear_source = false;
    Ok(image)
}

/// The linear image of an already decoded picture, with the ICC profile it came with.
///
/// # Errors
///
/// [`PhotometryError::Invalid`] for an empty picture.
pub fn linear_from_dynamic(
    picture: &DynamicImage,
    icc: Option<&[u8]>,
    meta: CaptureMeta,
) -> Result<LinearImage, PhotometryError> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let float = matches!(picture.color(), ColorType::Rgb32F | ColorType::Rgba32F);
    let sixteen = matches!(
        picture.color(),
        ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16
    );
    let mut linear = if float {
        linear_from_float(picture)?
    } else if sixteen {
        let rgb = picture.to_rgb16();
        let linear_icc = icc.is_some_and(icc_is_linear);
        from_rgb16(width, height, rgb.as_raw(), linear_icc)?
    } else {
        let rgb = picture.to_rgb8();
        from_srgb8(width, height, rgb.as_raw())?
    };
    // A linear 16-bit profile is understood and decoded as such; any other profile that does not
    // name itself sRGB describes primaries or a curve this decoding does not apply.
    linear.non_srgb_profile = !float
        && icc
            .is_some_and(|profile| !(icc_names_srgb(profile) || sixteen && icc_is_linear(profile)));
    linear.meta = meta;
    Ok(linear)
}
