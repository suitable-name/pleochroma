//! Photometry for the rough-color fit: turning rig photos into calibrated, masked,
//! working-resolution transmittance data.
//!
//! No UI and no I/O beyond reading photo files.
//!
//! Decoding photo files needs the `photo-decode` cargo feature (it brings in the `image` and
//! `rawler` crates): without it `decode_file`, `decode_standard_file`, `decode_standard_bytes`,
//! `linear_from_dynamic`, `decode_raw_file` and `linear_from_raw` do not exist. Everything that
//! works on a [`LinearImage`] already in memory, and the conversions from coded samples
//! ([`from_srgb8`], [`from_rgb16`]), are always built.
//!
//! # Pipeline per view
//!
//! 1. **Decode** (`decode_file`, `decode_raw_file`, `decode_standard_file`) into a
//!    [`LinearImage`]: camera-native linear RGB for RAW (bilinear demosaic, no tone curve),
//!    inverse sRGB for 8-bit and non-linear 16-bit sources (flagged `non_linear_source`), float
//!    TIFFs as they are.
//! 2. **Calibration frames** ([`CalibrationBuilder`], which takes one frame at a time,
//!    [`CalibrationFrames`] for frames in memory, [`ViewCalibration`]): the transmittance is
//!    `(stone - dark) / (white - dark)`, with a noise-floor guard that masks pixels where the
//!    backlight does not clear the noise. The JPEG compression error of the stone frame is
//!    estimated from the stone frame by a robust Laplacian ([`estimate_stone_compression`]: the
//!    per-pixel part and the per-8x8-block DC part, which does not average down over a working
//!    pixel of one block or more), that of the flat white frame from its local variance
//!    ([`estimate_compression_sigma`]).
//! 3. **HDR merge** ([`merge_hdr`], [`merge_hdr_to`]) of two or more exposures before step 2,
//!    in the units of the exposure the white frames were shot at.
//! 4. **Noise model** ([`estimate_noise`], [`NoiseModel`]): `variance = a + b * signal` per
//!    channel from flat patches of the white and dark frames.
//! 5. **Consistency** ([`check_view`]): warnings for EXIF, size and saturation mismatches.
//! 6. **Masks** ([`PixelMask`], [`flag`], [`mesh_masks`]): saturated, below noise, outside the
//!    outline, edge band, inclusion, ghost, user.
//! 7. **Working resolution** ([`WorkingGrid`], [`resample`]): the stone's region area-averaged
//!    to at most 384 pixels across, with the footprint of every working pixel kept for the
//!    forward model and the variances propagated.
//!
//! Everything is deterministic: no hashed collections, no randomness, fixed scan orders. The
//! one map of the RAW library, the color matrices by illuminant, is read in a fixed order.

mod calibrate;
mod codes;
mod consistency;
#[cfg(feature = "photo-decode")]
mod decode;
mod demosaic;
mod exif;
mod frame_stack;
mod hdr;
mod linear;
mod mask;
mod noise;
#[cfg(all(feature = "photo-decode", not(target_arch = "wasm32")))]
mod raw;
mod resample;
mod srgb;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_mask_and_raw;
#[cfg(test)]
mod tests_cl_cost;
#[cfg(test)]
mod tests_cl_more;
#[cfg(test)]
mod tests_encoding;
#[cfg(all(test, feature = "photo-decode", not(target_arch = "wasm32")))]
mod tests_raw;

pub use calibrate::{CalibrationFrames, TransmittanceImage, TransmittanceOptions, ViewCalibration};
pub use codes::{from_rgb16, from_srgb8, icc_is_linear, icc_names_srgb};
pub use consistency::{
    ConsistencyOptions, ConsistencyReport, ConsistencyWarning, FrameRole, check_view,
};
#[cfg(feature = "photo-decode")]
pub use decode::{decode_file, decode_standard_bytes, decode_standard_file, linear_from_dynamic};
pub use demosaic::{demosaic_bilinear, demosaic_variance_factor};
pub use exif::{parse_image_exif, parse_jpeg_exif};
pub use frame_stack::{CalibrationBuilder, CalibrationOptions};
pub use hdr::{HdrInput, HdrMerged, HdrOptions, merge_hdr, merge_hdr_to};
pub use linear::{
    CameraColour, CaptureMeta, FrameFacts, LinearImage, MAX_PHOTO_PIXELS, PhotometryError,
    SourceKind,
};
pub use mask::{
    InclusionMarker, MeshMaskOptions, PixelMask, flag, mesh_masks, mesh_masks_with_holder,
    stone_region,
};
pub use noise::{NoiseModel, NoiseOptions, estimate_noise};
#[cfg(all(feature = "photo-decode", not(target_arch = "wasm32")))]
pub use raw::{decode_raw_file, linear_from_raw};
pub use resample::{
    DEFAULT_MIN_COVERAGE, DEFAULT_WORKING_PX, ResampleOptions, ResampleSource, ResampledImage,
    WorkingGrid, resample,
};
pub use srgb::{
    COMPRESSION_SIGMA_ENCODED, COMPRESSION_SIGMA_MAX, JPEG_BLOCK, StoneCompression,
    encoding_variance_with, estimate_compression_sigma, estimate_stone_compression,
    estimate_stone_compression_sigma, linear_to_srgb, srgb_to_linear,
};
