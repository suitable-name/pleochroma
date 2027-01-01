//! The decoded photo: linear RGB with its provenance.

use std::fmt;

/// What a photo was decoded from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// A camera RAW or DNG file: black and white level applied, demosaiced, no tone curve.
    Raw,
    /// A 16-bit PNG or TIFF, or a 32-bit float TIFF (linear light, no coding step).
    Tiff16,
    /// An 8-bit JPEG, PNG or TIFF.
    Rgb8,
}

/// The shooting data of one photo, as far as it could be read. Every field is `None` when the
/// file does not carry it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaptureMeta {
    /// The exposure time in seconds.
    pub exposure_time_s: Option<f64>,
    /// The ISO speed.
    pub iso: Option<u32>,
    /// The f-number.
    pub f_number: Option<f64>,
    /// The EXIF `WhiteBalance` tag: 0 is automatic, 1 is manual.
    pub white_balance_mode: Option<u16>,
    /// The camera maker.
    pub camera_make: Option<String>,
    /// The camera model.
    pub camera_model: Option<String>,
    /// The EXIF `Orientation` tag (1 to 8). The pixels are used in sensor orientation, which is
    /// right for a fixed rig; a frame shot with the camera turned differs here.
    pub orientation: Option<u16>,
}

/// What the camera says about its own color, for the spectral calibration.
///
/// Only what the calibration reads is kept: the white-balance multipliers are not applied to the
/// camera-native pixels, so they are not stored. An image has no `CameraColour` when its file
/// has no usable color matrix.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraColour {
    /// The inverse of the file's color matrix for the illuminant closest to daylight, without
    /// white adaptation: three rows (X, Y, Z) of four camera channels (R, G, B, E). The fourth
    /// column is always 0. Use the first three with `CameraResponse::from_camera_to_xyz` and
    /// `MatrixXyzWhite::Native`.
    pub camera_to_xyz: [[f32; 4]; 3],
}

/// The largest photo that is read, in pixels.
pub const MAX_PHOTO_PIXELS: usize = 110_000_000;

/// What describes a frame without its pixels: its size and its shooting data.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameFacts {
    /// The width and height in pixels.
    pub size: [usize; 2],
    /// The shooting data.
    pub meta: CaptureMeta,
}

/// Refuses a photo with more than [`MAX_PHOTO_PIXELS`] pixels. The decoders call it before the
/// pixels are made.
///
/// # Errors
///
/// [`PhotometryError::TooLarge`].
#[cfg(any(test, feature = "photo-decode"))]
pub(super) const fn check_photo_size(width: usize, height: usize) -> Result<(), PhotometryError> {
    let pixels = width.saturating_mul(height);
    if pixels <= MAX_PHOTO_PIXELS {
        return Ok(());
    }
    let whole = pixels / 1_000_000;
    // Never the limit itself: a photo just above it is not "110 megapixels, at most 110".
    let above = MAX_PHOTO_PIXELS / 1_000_000 + 1;
    let megapixels = if whole < above { above } else { whole };
    Err(PhotometryError::TooLarge { megapixels })
}

/// What went wrong in the photometry pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhotometryError {
    /// The file could not be read.
    Io(String),
    /// The decoder refused the file.
    Decode(String),
    /// The file is valid but of a kind this module does not handle (for example a CFA other
    /// than a 2 by 2 Bayer pattern).
    Unsupported(String),
    /// Two images that must match in size do not.
    SizeMismatch {
        /// The expected width and height.
        expected: [usize; 2],
        /// The width and height found.
        found: [usize; 2],
    },
    /// A frame list that must not be empty is.
    NoFrames,
    /// The exposure of an HDR input is neither given nor in its EXIF data.
    MissingExposure,
    /// Not enough usable data for an estimate.
    InsufficientData(String),
    /// An argument is out of range.
    Invalid(String),
    /// The photo has more than [`MAX_PHOTO_PIXELS`] pixels.
    TooLarge {
        /// Its size in millions of pixels.
        megapixels: usize,
    },
}

impl fmt::Display for PhotometryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(text) => write!(f, "cannot read the file: {text}"),
            Self::Decode(text) => write!(f, "cannot decode the photo: {text}"),
            Self::Unsupported(text) => write!(f, "unsupported photo: {text}"),
            Self::SizeMismatch { expected, found } => write!(
                f,
                "image size {}x{} does not match {}x{}",
                found[0], found[1], expected[0], expected[1]
            ),
            Self::NoFrames => write!(f, "no frames"),
            Self::MissingExposure => write!(f, "an exposure is neither given nor in the EXIF data"),
            Self::InsufficientData(text) => write!(f, "not enough data: {text}"),
            Self::Invalid(text) => write!(f, "invalid argument: {text}"),
            Self::TooLarge { megapixels } => write!(
                f,
                "the photo has {megapixels} megapixels, at most {} can be read; save a smaller copy",
                MAX_PHOTO_PIXELS / 1_000_000
            ),
        }
    }
}

impl std::error::Error for PhotometryError {}

/// A photo in linear light: f32 RGB, row-major, origin at the top left.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearImage {
    /// The width in pixels.
    pub width: usize,
    /// The height in pixels.
    pub height: usize,
    /// The pixels, `width * height` of them, red, green, blue. Camera-native for RAW, sRGB
    /// primaries for the other sources. Values are not clamped: noise can push a dark pixel
    /// slightly below zero, and an HDR merge can exceed `full_scale`.
    pub pixels: Vec<[f32; 3]>,
    /// The variance of each channel in the pixels' units squared, when known (an HDR merge or a
    /// resample fills it).
    pub variance: Option<Vec<[f32; 3]>>,
    /// The value at which the sensor (or the encoding) saturates: 1.0 for a decoded photo.
    pub full_scale: f32,
    /// What the photo was decoded from.
    pub source: SourceKind,
    /// True when the values went through an assumed transfer curve instead of being measured as
    /// linear: every 8-bit source and any 16-bit one without a linear ICC profile. The fit report
    /// shows reduced confidence for these.
    pub non_linear_source: bool,
    /// The shooting data.
    pub meta: CaptureMeta,
    /// The camera's own color data (RAW only).
    pub colour: Option<CameraColour>,
    /// True when two of the three colors of every pixel were interpolated from neighboring
    /// sensor sites (a demosaiced Bayer RAW): the noise of neighbouring pixels is then
    /// correlated and averaging over an area does not reduce the variance as it does for
    /// independent pixels.
    pub demosaiced: bool,
    /// True when the file carried an ICC profile that does not name itself sRGB (and is not a
    /// linear 16-bit profile): the values are decoded with the sRGB curve nevertheless, so their
    /// primaries or tone curve may be off.
    pub non_srgb_profile: bool,
}

impl LinearImage {
    /// An image from its pixels, with `full_scale` 1, no variance, no metadata and the
    /// non-linear flag set from `source` (everything but RAW).
    ///
    /// # Errors
    ///
    /// [`PhotometryError::Invalid`] when `pixels.len() != width * height` or the image is empty.
    pub fn from_pixels(
        width: usize,
        height: usize,
        pixels: Vec<[f32; 3]>,
        source: SourceKind,
    ) -> Result<Self, PhotometryError> {
        if width == 0 || height == 0 || width.checked_mul(height) != Some(pixels.len()) {
            return Err(PhotometryError::Invalid(format!(
                "{} pixels for a {width}x{height} image",
                pixels.len()
            )));
        }
        Ok(Self {
            width,
            height,
            pixels,
            variance: None,
            full_scale: 1.0,
            source,
            non_linear_source: source != SourceKind::Raw,
            meta: CaptureMeta::default(),
            colour: None,
            demosaiced: false,
            non_srgb_profile: false,
        })
    }

    /// An image of one color.
    ///
    /// # Errors
    ///
    /// As [`from_pixels`](Self::from_pixels).
    pub fn filled(
        width: usize,
        height: usize,
        value: [f32; 3],
        source: SourceKind,
    ) -> Result<Self, PhotometryError> {
        let count = width.checked_mul(height).ok_or_else(|| {
            PhotometryError::Invalid(format!("a {width}x{height} image is too large"))
        })?;
        Self::from_pixels(width, height, vec![value; count], source)
    }

    /// The index of pixel `(x, y)` in [`pixels`](Self::pixels).
    #[must_use]
    pub const fn index(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }

    /// The pixel at `(x, y)`.
    ///
    /// # Panics
    ///
    /// When the coordinates are outside the image.
    #[must_use]
    pub fn get(&self, x: usize, y: usize) -> [f32; 3] {
        self.pixels[self.index(x, y)]
    }

    /// Width and height.
    #[must_use]
    pub const fn dims(&self) -> [usize; 2] {
        [self.width, self.height]
    }

    /// The size and the shooting data, without the pixels.
    #[must_use]
    pub fn facts(&self) -> FrameFacts {
        FrameFacts {
            size: self.dims(),
            meta: self.meta.clone(),
        }
    }

    /// The pixel is at or above the saturation level (`fraction` of `full_scale`) in any
    /// channel.
    #[must_use]
    pub fn is_saturated(&self, x: usize, y: usize, fraction: f32) -> bool {
        let limit = self.full_scale * fraction;
        self.get(x, y).iter().any(|&v| v >= limit)
    }

    /// A clear mask of this image's size. The image exists, so its size fits and nothing can
    /// fail.
    #[must_use]
    pub fn clear_mask(&self) -> super::PixelMask {
        super::PixelMask::of_len(self.width, self.height, self.pixels.len())
    }

    /// Checks that `other` has the same size.
    ///
    /// # Errors
    ///
    /// [`PhotometryError::SizeMismatch`].
    pub fn require_same_size(&self, other: &Self) -> Result<(), PhotometryError> {
        if self.dims() == other.dims() {
            Ok(())
        } else {
            Err(PhotometryError::SizeMismatch {
                expected: self.dims(),
                found: other.dims(),
            })
        }
    }
}
