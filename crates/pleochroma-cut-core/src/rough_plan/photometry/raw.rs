//! Camera RAW and DNG decoding through `rawler`.
//!
//! The recipe is fixed and deterministic:
//!
//! 1. the sensor values are scaled `(v - black) / (white - black)` with the per-position black
//!    and white levels of the file;
//! 2. a Bayer mosaic is demosaiced by plain **bilinear interpolation**: a missing colour at a
//!    pixel is the mean of the samples of that colour in the 3 by 3 neighbourhood that lie
//!    inside the image;
//! 3. the crop area the file recommends (else the active area) is cut out;
//! 4. nothing else: no white balance, no colour matrix, no tone curve. The pixels are
//!    camera-native linear RGB, and the file's colour data go to [`CameraColour`].
//!
//! Only 2 by 2 Bayer sensors (and files that already hold three colours per pixel) are
//! supported. Other mosaics (X-Trans) and four-colour sensors are refused with
//! [`PhotometryError::Unsupported`].

use std::path::Path;

use rawler::{
    decoders::RawDecodeParams,
    rawimage::{RawImage, RawPhotometricInterpretation},
    rawsource::RawSource,
};

use super::{
    demosaic::demosaic_bilinear,
    linear::{CameraColour, CaptureMeta, ColourMatrix, LinearImage, PhotometryError, SourceKind},
};

fn rawler_error(error: impl std::fmt::Display) -> PhotometryError {
    PhotometryError::Decode(error.to_string())
}

/// Decodes a camera RAW or DNG file.
///
/// rawler's decoders have panicking paths for damaged files; a panic inside them comes back as
/// [`PhotometryError::Decode`].
///
/// # Errors
///
/// [`PhotometryError::Decode`] when rawler refuses the file, [`PhotometryError::Unsupported`]
/// for a sensor layout this module does not demosaic.
pub fn decode_raw_file(path: &Path) -> Result<LinearImage, PhotometryError> {
    std::panic::catch_unwind(|| decode_raw_file_inner(path)).unwrap_or_else(|_| {
        Err(PhotometryError::Decode(
            "the RAW decoder failed on this file".to_owned(),
        ))
    })
}

fn decode_raw_file_inner(path: &Path) -> Result<LinearImage, PhotometryError> {
    let source = RawSource::new(path).map_err(rawler_error)?;
    let decoder = rawler::get_decoder(&source).map_err(rawler_error)?;
    let params = RawDecodeParams::default();
    let raw = decoder
        .raw_image(&source, &params, false)
        .map_err(rawler_error)?;
    let mut meta = capture_meta_of(&raw);
    if let Ok(metadata) = decoder.raw_metadata(&source, &params) {
        let exif = &metadata.exif;
        meta.exposure_time_s = exif
            .exposure_time
            .filter(|r| r.d != 0)
            .map(|r| f64::from(r.n) / f64::from(r.d));
        meta.f_number = exif
            .fnumber
            .filter(|r| r.d != 0)
            .map(|r| f64::from(r.n) / f64::from(r.d));
        meta.iso = exif
            .iso_speed
            .or_else(|| exif.iso_speed_ratings.map(u32::from));
        meta.white_balance_mode = exif.white_balance;
    }
    let mut image = linear_from_raw(&raw)?;
    image.meta = meta;
    Ok(image)
}

fn capture_meta_of(raw: &RawImage) -> CaptureMeta {
    CaptureMeta {
        camera_make: Some(raw.clean_make.clone()).filter(|s| !s.is_empty()),
        camera_model: Some(raw.clean_model.clone()).filter(|s| !s.is_empty()),
        ..CaptureMeta::default()
    }
}

/// The camera's own colour data from a decoded RAW.
fn colour_of(raw: &RawImage) -> CameraColour {
    let mut color_matrices: Vec<ColourMatrix> = raw
        .color_matrix
        .iter()
        .map(|(illuminant, values)| ColourMatrix {
            illuminant: u16::from(*illuminant),
            xyz_to_camera: values.clone(),
        })
        .collect();
    color_matrices.sort_by_key(|m| m.illuminant);
    CameraColour {
        as_shot_wb: raw.wb_coeffs,
        xyz_to_cam: raw.xyz_to_cam,
        camera_to_xyz: raw.cam_to_xyz(),
        color_matrices,
    }
}

/// The value of a level list at sample position `index`; the last entry when the list is
/// shorter, 0 when it is empty.
fn level_at(levels: &[f32], index: usize) -> f32 {
    levels
        .get(index)
        .or_else(|| levels.last())
        .copied()
        .unwrap_or(0.0)
}

/// The four per-position levels of a 2 by 2 mosaic from a level list: the list itself when it
/// has four entries, else its first entry for all four positions (0 for an empty list).
fn bayer_levels(levels: &[f32]) -> [f32; 4] {
    if let [a, b, c, d] = *levels {
        [a, b, c, d]
    } else {
        [level_at(levels, 0); 4]
    }
}

/// Linearises and demosaics a decoded RAW.
///
/// # Errors
///
/// [`PhotometryError::Unsupported`] for sensors other than a 2 by 2 Bayer mosaic or
/// three-colour data; [`PhotometryError::Invalid`] for inconsistent sizes.
pub fn linear_from_raw(raw: &RawImage) -> Result<LinearImage, PhotometryError> {
    let (width, height, cpp) = (raw.width, raw.height, raw.cpp);
    let data = raw.data.as_f32();
    let expected = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(cpp));
    if width == 0 || height == 0 || expected != Some(data.len()) {
        return Err(PhotometryError::Invalid(format!(
            "RAW data of {} samples for {width}x{height} with {cpp} per pixel",
            data.len()
        )));
    }
    let demosaiced = matches!(&raw.photometric, RawPhotometricInterpretation::Cfa(_));
    let pixels = match &raw.photometric {
        RawPhotometricInterpretation::Cfa(config) => {
            if cpp != 1 {
                return Err(PhotometryError::Unsupported(format!(
                    "a CFA image with {cpp} samples per pixel"
                )));
            }
            let cfa = &config.cfa;
            if cfa.width != 2 || cfa.height != 2 {
                return Err(PhotometryError::Unsupported(format!(
                    "a {}x{} color filter array ({}); only 2x2 Bayer is supported",
                    cfa.width, cfa.height, cfa.name
                )));
            }
            let colours: [[usize; 2]; 2] = [
                [cfa.color_at(0, 0), cfa.color_at(0, 1)],
                [cfa.color_at(1, 0), cfa.color_at(1, 1)],
            ];
            if colours.iter().flatten().any(|&c| c > 2) {
                return Err(PhotometryError::Unsupported(
                    "a four-color sensor".to_owned(),
                ));
            }
            let black = bayer_levels(&raw.blacklevel.as_vec());
            let white = bayer_levels(&raw.whitelevel.as_vec());
            let mut plane = Vec::with_capacity(width * height);
            for y in 0..height {
                for x in 0..width {
                    let position = (y & 1) * 2 + (x & 1);
                    let (lo, hi) = (black[position], white[position]);
                    plane.push((data[y * width + x] - lo) / (hi - lo).max(1.0));
                }
            }
            demosaic_bilinear(&plane, width, height, &colours)
        }
        RawPhotometricInterpretation::LinearRaw | RawPhotometricInterpretation::BlackIsZero => {
            if cpp != 1 && cpp != 3 {
                return Err(PhotometryError::Unsupported(format!(
                    "{cpp} samples per pixel"
                )));
            }
            let black = raw.blacklevel.as_vec();
            let white = raw.whitelevel.as_vec();
            let mut pixels = Vec::with_capacity(width * height);
            for i in 0..width * height {
                let mut rgb = [0.0_f32; 3];
                for (c, slot) in rgb.iter_mut().enumerate() {
                    let sample = if cpp == 3 { c } else { 0 };
                    let (lo, hi) = (level_at(&black, sample), level_at(&white, sample));
                    *slot = (data[i * cpp + sample] - lo) / (hi - lo).max(1.0);
                }
                pixels.push(rgb);
            }
            pixels
        }
    };
    let mut image = LinearImage::from_pixels(width, height, pixels, SourceKind::Raw)?;
    image.non_linear_source = false;
    image.demosaiced = demosaiced;
    image.colour = Some(colour_of(raw));
    Ok(crop_to_recommended_area(image, raw))
}

/// Cuts the file's recommended crop (else its active area) out of `image`, when it fits.
fn crop_to_recommended_area(image: LinearImage, raw: &RawImage) -> LinearImage {
    let Some(area) = raw.crop_area.or(raw.active_area) else {
        return image;
    };
    let (x0, y0, w, h) = (area.x(), area.y(), area.width(), area.height());
    let fits = w > 0 && h > 0 && x0 + w <= image.width && y0 + h <= image.height;
    if !fits || (w == image.width && h == image.height) {
        return image;
    }
    let mut pixels = Vec::with_capacity(w * h);
    for y in y0..y0 + h {
        let row = y * image.width;
        pixels.extend_from_slice(&image.pixels[row + x0..row + x0 + w]);
    }
    LinearImage {
        width: w,
        height: h,
        pixels,
        ..image
    }
}
