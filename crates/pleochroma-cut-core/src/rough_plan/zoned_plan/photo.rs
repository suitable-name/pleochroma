//! The cached working-resolution photos of a rough color.
//!
//! Packs the per-view [`ResampledImage`] the fit works on into a few byte blobs the vault
//! stores, and unpacks them, so a saved plan reopens its color fit without the original RAW or
//! JPEG files.
//!
//! # Layout
//!
//! One view is five blobs (all row-major, little-endian, at the working size):
//!
//! | kind | channels | encoding | content |
//! |---|---|---|---|
//! | `transmittance` | 3 | `f32le` | camera RGB relative to the empty rig |
//! | `variance` | 3 | `f32le` | its variance (infinite where nothing valid lay under a pixel) |
//! | `coverage` | 1 | `f16le` | the valid share of each footprint |
//! | `mask` | 1 | `u8` | the pixel flags (`photometry::flag`) |
//! | `grid` | - | `json` | the working grid (size, origin, scale) |
//!
//! The blobs are stored uncompressed (the vault has no compressor): a 384 x 384 view is about
//! 1.8 MB for the transmittance, 1.8 MB for the variance, 0.3 MB for the coverage and 0.1 MB
//! for the mask. The transmittance is kept in single precision because half precision (up to
//! 0.05 % relative error) is a quarter of the photo noise of a well exposed pixel and the stored
//! variance does not include it; a view stored with half-float transmittance is still read.
//! Every blob carries the size of the grid, and a blob whose size differs is refused.

use crate::rough_plan::photometry::{PixelMask, ResampledImage, WorkingGrid};
use std::fmt;

/// The blob kinds of one view.
pub mod kind {
    /// Camera RGB relative to the empty rig.
    pub const TRANSMITTANCE: &str = "transmittance";
    /// The variance of the transmittance.
    pub const VARIANCE: &str = "variance";
    /// The valid share of each footprint.
    pub const COVERAGE: &str = "coverage";
    /// The pixel flags.
    pub const MASK: &str = "mask";
    /// The working grid.
    pub const GRID: &str = "grid";
}

/// How a blob's bytes are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoEncoding {
    /// IEEE half floats, little-endian.
    F16,
    /// IEEE single floats, little-endian.
    F32,
    /// One byte per sample.
    U8,
    /// UTF-8 JSON text.
    Json,
}

impl PhotoEncoding {
    /// The name the vault stores.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::F16 => "f16le",
            Self::F32 => "f32le",
            Self::U8 => "u8",
            Self::Json => "json",
        }
    }

    /// The encoding a stored name denotes.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "f16le" => Some(Self::F16),
            "f32le" => Some(Self::F32),
            "u8" => Some(Self::U8),
            "json" => Some(Self::Json),
            _ => None,
        }
    }

    /// Bytes per sample, `None` for text.
    const fn sample_bytes(self) -> Option<usize> {
        match self {
            Self::F16 => Some(2),
            Self::F32 => Some(4),
            Self::U8 => Some(1),
            Self::Json => None,
        }
    }
}

/// One stored blob of a view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoBlob {
    /// What it is, one of [`kind`].
    pub kind: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// How `data` is laid out.
    pub encoding: PhotoEncoding,
    /// The bytes.
    pub data: Vec<u8>,
}

impl PhotoBlob {
    /// The blob with its texts and bytes borrowed.
    #[must_use]
    pub fn borrowed(&self) -> PhotoBlobRef<'_> {
        PhotoBlobRef {
            kind: &self.kind,
            width: self.width,
            height: self.height,
            encoding: self.encoding,
            data: &self.data,
        }
    }
}

/// A stored blob of a view whose bytes stay where they are; what [`resampled_from_blobs`] reads.
#[derive(Clone, Copy, Debug)]
pub struct PhotoBlobRef<'a> {
    /// What it is, one of [`kind`].
    pub kind: &'a str,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// How `data` is laid out.
    pub encoding: PhotoEncoding,
    /// The bytes.
    pub data: &'a [u8],
}

/// Why a view's blobs could not be packed or read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhotoCodecError {
    /// A blob of this kind is missing.
    Missing(&'static str),
    /// A blob has the wrong size for its pixels.
    Size {
        /// The blob.
        kind: &'static str,
        /// Bytes expected.
        expected: usize,
        /// Bytes found.
        found: usize,
    },
    /// A blob has an unexpected encoding.
    Encoding(&'static str),
    /// The grid text is not usable.
    Grid(String),
    /// A blob's stored size differs from the working grid's.
    Dimensions {
        /// The blob.
        kind: &'static str,
        /// The grid's size, width and height.
        expected: (usize, usize),
        /// The blob's size, width and height.
        found: (u32, u32),
    },
    /// The image is larger than a cache can hold.
    TooLarge,
}

impl fmt::Display for PhotoCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(kind) => write!(f, "the cached {kind} image is missing"),
            Self::Size {
                kind,
                expected,
                found,
            } => write!(
                f,
                "the cached {kind} image has {found} bytes, expected {expected}"
            ),
            Self::Encoding(kind) => write!(f, "the cached {kind} image has an unexpected encoding"),
            Self::Grid(message) => write!(f, "the cached working grid is not usable: {message}"),
            Self::Dimensions {
                kind,
                expected,
                found,
            } => write!(
                f,
                "the cached {kind} image is {} x {} pixels, the working grid is {} x {}",
                found.0, found.1, expected.0, expected.1
            ),
            Self::TooLarge => write!(f, "the working image is too large to cache"),
        }
    }
}

impl std::error::Error for PhotoCodecError {}

/// The most pixels a cached view may have (a working grid is about 384 x 384).
pub(crate) const MAX_CACHED_PIXELS: usize = 4096 * 4096;

/// The IEEE binary16 bits of `value`, rounded to nearest even. Overflow gives infinity, and
/// infinities and `NaN`s survive.
#[must_use]
pub(crate) fn f32_to_f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = u16::try_from((bits >> 16) & 0x8000).unwrap_or(0x8000);
    let exponent = ((bits >> 23) & 0xff).cast_signed();
    let mantissa = bits & 0x007f_ffff;
    if exponent == 0xff {
        return sign | 0x7c00 | if mantissa == 0 { 0 } else { 0x0200 };
    }
    let unbiased = exponent - 127;
    if unbiased > 15 {
        return sign | 0x7c00;
    }
    if unbiased >= -14 {
        let mut half = ((unbiased + 15).cast_unsigned() << 10) | (mantissa >> 13);
        let round = mantissa & 0x1fff;
        if round > 0x1000 || (round == 0x1000 && half & 1 == 1) {
            half += 1;
        }
        // A normal half is at most 0x7c00 (rounding up from the largest finite value).
        let half_bits = u16::try_from(half).unwrap_or(0x7c00);
        return sign | half_bits;
    }
    if unbiased >= -25 {
        let full = mantissa | 0x0080_0000;
        let shift = (-unbiased - 1).cast_unsigned();
        let mut half = full >> shift;
        let remainder = full & ((1_u32 << shift) - 1);
        let halfway = 1_u32 << (shift - 1);
        if remainder > halfway || (remainder == halfway && half & 1 == 1) {
            half += 1;
        }
        // A subnormal half is at most 0x400.
        let half_bits = u16::try_from(half).unwrap_or(0x0400);
        return sign | half_bits;
    }
    sign
}

/// The value of IEEE binary16 bits.
#[must_use]
pub(crate) fn f16_bits_to_f32(half: u16) -> f32 {
    let sign = u32::from(half & 0x8000) << 16;
    let exponent = u32::from((half >> 10) & 0x1f);
    let mantissa = u32::from(half & 0x03ff);
    match exponent {
        0 => {
            // 2^-24, the value of the smallest subnormal.
            let unit = f32::from_bits(0x3380_0000);
            let magnitude = mantissa as f32 * unit;
            if sign == 0 { magnitude } else { -magnitude }
        }
        31 => f32::from_bits(sign | 0x7f80_0000 | (mantissa << 13)),
        _ => f32::from_bits(sign | ((exponent + 112) << 23) | (mantissa << 13)),
    }
}

/// `value` rounded and clamped to `0..=255` (`NaN` gives 0).
fn clamped_byte(value: f32) -> u8 {
    pleochroma::cast::f32_to_u8(value.round().clamp(0.0, 255.0))
}

/// `samples` as bytes in `encoding`. `U8` rounds and clamps to `0..=255`.
///
/// # Errors
///
/// [`PhotoCodecError::Encoding`] for `Json`, which is not a sample encoding.
pub(crate) fn encode_samples(
    samples: &[f32],
    encoding: PhotoEncoding,
    kind: &'static str,
) -> Result<Vec<u8>, PhotoCodecError> {
    Ok(match encoding {
        PhotoEncoding::F16 => samples
            .iter()
            .flat_map(|&v| f32_to_f16_bits(v).to_le_bytes())
            .collect(),
        PhotoEncoding::F32 => samples.iter().flat_map(|v| v.to_le_bytes()).collect(),
        PhotoEncoding::U8 => samples.iter().map(|&v| clamped_byte(v)).collect(),
        PhotoEncoding::Json => return Err(PhotoCodecError::Encoding(kind)),
    })
}

/// The samples of `bytes`, `count` of them.
///
/// # Errors
///
/// [`PhotoCodecError::Size`] when the byte count does not match, [`PhotoCodecError::Encoding`]
/// for `Json`.
pub(crate) fn decode_samples(
    bytes: &[u8],
    encoding: PhotoEncoding,
    count: usize,
    kind: &'static str,
) -> Result<Vec<f32>, PhotoCodecError> {
    let width = encoding
        .sample_bytes()
        .ok_or(PhotoCodecError::Encoding(kind))?;
    let expected = count.checked_mul(width).ok_or(PhotoCodecError::TooLarge)?;
    if bytes.len() != expected {
        return Err(PhotoCodecError::Size {
            kind,
            expected,
            found: bytes.len(),
        });
    }
    Ok(match encoding {
        PhotoEncoding::F16 => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| f16_bits_to_f32(u16::from_le_bytes([c[0], c[1]])))
            .collect(),
        PhotoEncoding::F32 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        PhotoEncoding::U8 => bytes.iter().map(|&b| f32::from(b)).collect(),
        PhotoEncoding::Json => Vec::new(),
    })
}

/// The grid as JSON text.
fn grid_to_text(grid: &WorkingGrid) -> String {
    serde_json::json!({
        "width": grid.width,
        "height": grid.height,
        "origin": grid.origin,
        "scale": grid.scale,
    })
    .to_string()
}

/// The grid of its JSON text.
fn grid_from_text(text: &[u8]) -> Result<WorkingGrid, PhotoCodecError> {
    let bad = |what: &str| PhotoCodecError::Grid(what.to_string());
    let value: serde_json::Value =
        serde_json::from_slice(text).map_err(|e| PhotoCodecError::Grid(e.to_string()))?;
    let size = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .filter(|&v| v > 0)
            .ok_or_else(|| bad(key))
    };
    let number = |v: &serde_json::Value| v.as_f64().filter(|n| n.is_finite());
    let origin = value
        .get("origin")
        .and_then(serde_json::Value::as_array)
        .filter(|a| a.len() == 2)
        .and_then(|a| Some([number(&a[0])?, number(&a[1])?]))
        .ok_or_else(|| bad("origin"))?;
    let scale = value
        .get("scale")
        .and_then(number)
        .filter(|s| *s > 0.0)
        .ok_or_else(|| bad("scale"))?;
    Ok(WorkingGrid {
        width: size("width")?,
        height: size("height")?,
        origin,
        scale,
    })
}

fn dimension(value: usize) -> Result<u32, PhotoCodecError> {
    u32::try_from(value).map_err(|_| PhotoCodecError::TooLarge)
}

/// Packs one view's working-resolution image into its blobs (see the module table).
///
/// # Errors
///
/// [`PhotoCodecError::TooLarge`] for an image of more than 4096 x 4096 pixels,
/// [`PhotoCodecError::Grid`] for a grid without pixels and [`PhotoCodecError::Size`] when the
/// image's arrays do not match its grid.
pub fn blobs_from_resampled(image: &ResampledImage) -> Result<Vec<PhotoBlob>, PhotoCodecError> {
    if image.grid.width == 0 || image.grid.height == 0 {
        return Err(PhotoCodecError::Grid(
            "the working grid has no pixels".to_owned(),
        ));
    }
    let pixels = image
        .grid
        .width
        .checked_mul(image.grid.height)
        .filter(|&p| p <= MAX_CACHED_PIXELS)
        .ok_or(PhotoCodecError::TooLarge)?;
    let check = |kind: &'static str, found: usize| {
        if found == pixels {
            Ok(())
        } else {
            Err(PhotoCodecError::Size {
                kind,
                expected: pixels,
                found,
            })
        }
    };
    check(kind::TRANSMITTANCE, image.values.len())?;
    check(kind::VARIANCE, image.variance.len())?;
    check(kind::COVERAGE, image.coverage.len())?;
    check(kind::MASK, image.mask.bits().len())?;
    let width = dimension(image.grid.width)?;
    let height = dimension(image.grid.height)?;
    let flat = |rows: &[[f32; 3]]| -> Vec<f32> { rows.iter().flatten().copied().collect() };
    let blob = |kind: &str, encoding: PhotoEncoding, data: Vec<u8>| PhotoBlob {
        kind: kind.to_string(),
        width,
        height,
        encoding,
        data,
    };
    Ok(vec![
        blob(
            kind::TRANSMITTANCE,
            PhotoEncoding::F32,
            encode_samples(
                &flat(&image.values),
                PhotoEncoding::F32,
                kind::TRANSMITTANCE,
            )?,
        ),
        blob(
            kind::VARIANCE,
            PhotoEncoding::F32,
            encode_samples(&flat(&image.variance), PhotoEncoding::F32, kind::VARIANCE)?,
        ),
        blob(
            kind::COVERAGE,
            PhotoEncoding::F16,
            encode_samples(&image.coverage, PhotoEncoding::F16, kind::COVERAGE)?,
        ),
        blob(kind::MASK, PhotoEncoding::U8, image.mask.bits().to_vec()),
        blob(
            kind::GRID,
            PhotoEncoding::Json,
            grid_to_text(&image.grid).into_bytes(),
        ),
    ])
}

/// The working-resolution image of one view's blobs.
///
/// # Errors
///
/// A missing blob, a wrong encoding or size, a blob whose stored size differs from the grid's,
/// or an unusable grid.
pub fn resampled_from_blobs(
    blobs: &[PhotoBlobRef<'_>],
) -> Result<ResampledImage, PhotoCodecError> {
    let find = |kind: &'static str| {
        blobs
            .iter()
            .find(|b| b.kind == kind)
            .ok_or(PhotoCodecError::Missing(kind))
    };
    let grid_blob = find(kind::GRID)?;
    if grid_blob.encoding != PhotoEncoding::Json {
        return Err(PhotoCodecError::Encoding(kind::GRID));
    }
    let grid = grid_from_text(grid_blob.data)?;
    let pixels = grid
        .width
        .checked_mul(grid.height)
        .filter(|&p| p <= MAX_CACHED_PIXELS)
        .ok_or(PhotoCodecError::TooLarge)?;
    for kind in [
        kind::TRANSMITTANCE,
        kind::VARIANCE,
        kind::COVERAGE,
        kind::MASK,
        kind::GRID,
    ] {
        if let Some(blob) = blobs.iter().find(|b| b.kind == kind)
            && (usize::try_from(blob.width).ok() != Some(grid.width)
                || usize::try_from(blob.height).ok() != Some(grid.height))
        {
            return Err(PhotoCodecError::Dimensions {
                kind,
                expected: (grid.width, grid.height),
                found: (blob.width, blob.height),
            });
        }
    }
    // `allowed` lists the encodings a blob of this kind may have; the blob's own is used.
    let samples = |kind: &'static str, allowed: &[PhotoEncoding], channels: usize| {
        let blob = find(kind)?;
        if !allowed.contains(&blob.encoding) {
            return Err(PhotoCodecError::Encoding(kind));
        }
        decode_samples(blob.data, blob.encoding, pixels * channels, kind)
    };
    let rgb = |flat: Vec<f32>| -> Vec<[f32; 3]> {
        flat.as_chunks::<3>()
            .0
            .iter()
            .map(|c| [c[0], c[1], c[2]])
            .collect()
    };
    // A transmittance stored by an older build is half precision.
    let values = rgb(samples(
        kind::TRANSMITTANCE,
        &[PhotoEncoding::F32, PhotoEncoding::F16],
        3,
    )?);
    let variance = rgb(samples(kind::VARIANCE, &[PhotoEncoding::F32], 3)?);
    let coverage = samples(kind::COVERAGE, &[PhotoEncoding::F16], 1)?;
    let mask_blob = find(kind::MASK)?;
    if mask_blob.encoding != PhotoEncoding::U8 {
        return Err(PhotoCodecError::Encoding(kind::MASK));
    }
    if mask_blob.data.len() != pixels {
        return Err(PhotoCodecError::Size {
            kind: kind::MASK,
            expected: pixels,
            found: mask_blob.data.len(),
        });
    }
    let mut mask =
        PixelMask::new(grid.width, grid.height).map_err(|_| PhotoCodecError::TooLarge)?;
    for (index, &flags) in mask_blob.data.iter().enumerate() {
        if flags > 0 {
            mask.set(index % grid.width, index / grid.width, flags);
        }
    }
    Ok(ResampledImage {
        grid,
        values,
        variance,
        coverage,
        mask,
    })
}
