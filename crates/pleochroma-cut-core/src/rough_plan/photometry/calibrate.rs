//! White and dark frames, and the transmittance image they turn a stone photo into.
//!
//! `t = (stone - dark) / (white - dark)` per channel and pixel is the stone's transmittance
//! relative to the empty backlight. It removes vignetting, backlight non-uniformity and the
//! camera gain in one step. The stone must be in the units of the white frames' exposure: a
//! merged stone ([`merge_hdr_to`](super::merge_hdr_to)) is scaled to the exposure the white
//! frames were shot at, and nothing here compares exposures.
//!
//! The pixels of a demosaiced RAW are correlated; the working-grid variance of such a stone is
//! raised by [`demosaic_variance_factor`] (see [`TransmittanceImage::to_working`]).
//!
//! Error propagation (independent noise, `D = white - dark`):
//! `var(t) = (var_s + (1 - t)^2 var_d / n_d + t^2 var_w / n_w) / D^2`, with the frame variances
//! from the view's [`NoiseModel`] and `n_w`, `n_d` the numbers of averaged frames.
//!
//! # The JPEG block-DC error
//!
//! The stone frame's compression error of an 8-bit JPEG has two parts (see
//! [`estimate_stone_compression`]): the per-pixel AC error, independent from pixel to pixel, and
//! the DC quantisation offset of each 8 x 8 block, constant inside a block. The photo-resolution
//! [`TransmittanceImage::variance`] holds both (the marginal variance of one pixel), and
//! [`TransmittanceImage::block_variance`] the DC part alone. Averaging onto the working grid
//! ([`TransmittanceImage::to_working`]) treats the AC part as independent (variance divided by the
//! pixel count `N = scale^2` under a working pixel) and the DC part as fully correlated within a
//! block: for a working pixel of `N` photo pixels the DC variance is `var_dc * min(1, 64 / N)` (a
//! working pixel of one block or less does not average it down, many blocks average by the block
//! count). The correlation BETWEEN working pixels that share a block (working pixels smaller than
//! a block) is not modelled, and the white frame's own block offsets are not estimated (the
//! flat white frame is averaged over several exposures).

use pleochroma::cast::f64_to_f32;

use super::{
    demosaic::demosaic_variance_factor,
    frame_stack::{CalibrationBuilder, CalibrationOptions},
    linear::{FrameFacts, LinearImage, PhotometryError},
    mask::{PixelMask, flag},
    noise::{NoiseModel, NoiseOptions},
    resample::{ResampleOptions, ResampleSource, ResampledImage, WorkingGrid, resample},
    srgb::{
        COMPRESSION_SIGMA_ENCODED, CompressionSums, JPEG_BLOCK, StoneCompression,
        block_dc_variance, encoding_variance_with, estimate_stone_compression,
    },
};

/// The empty-rig frames of one view: the backlit white frames and the backlight-off dark frames.
/// Several of each are averaged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CalibrationFrames {
    /// White frames: the empty rig with the backlight on.
    pub white: Vec<LinearImage>,
    /// Dark frames: the backlight off.
    pub dark: Vec<LinearImage>,
}

#[cfg(test)]
thread_local! {
    /// How many mean frames this thread has built.
    static MEAN_FRAME_BUILDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The number of mean frames this thread has built so far: the mechanism a test counts,
/// so that a transmittance that averages the white stack again is seen.
#[cfg(test)]
pub(super) fn mean_frame_builds() -> u64 {
    MEAN_FRAME_BUILDS.with(std::cell::Cell::get)
}

/// Counts one mean frame (tests only).
#[cfg(test)]
pub(super) fn count_mean_frame_build() {
    MEAN_FRAME_BUILDS.with(|count| count.set(count.get() + 1));
}

/// Counts one mean frame (tests only; nothing in a normal build).
#[cfg(not(test))]
pub(super) const fn count_mean_frame_build() {}

impl CalibrationFrames {
    /// The size and shooting data of every white frame.
    #[must_use]
    pub fn white_facts(&self) -> Vec<FrameFacts> {
        self.white.iter().map(LinearImage::facts).collect()
    }

    /// The size and shooting data of every dark frame.
    #[must_use]
    pub fn dark_facts(&self) -> Vec<FrameFacts> {
        self.dark.iter().map(LinearImage::facts).collect()
    }
}

/// Settings of [`ViewCalibration::transmittance`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransmittanceOptions {
    /// A pixel is masked when `white - dark` is below this many standard deviations of its own
    /// noise in any channel (default 3).
    pub min_snr: f32,
}

impl Default for TransmittanceOptions {
    fn default() -> Self {
        Self { min_snr: 3.0 }
    }
}

/// The transmittance of a stone relative to its backlight, at the photo's resolution.
#[derive(Debug, Clone, PartialEq)]
pub struct TransmittanceImage {
    /// The width in pixels.
    pub width: usize,
    /// The height in pixels.
    pub height: usize,
    /// `(stone - dark) / (white - dark)` per channel; not clamped. Zero where `white - dark`
    /// is not positive.
    pub values: Vec<[f32; 3]>,
    /// The propagated variance per channel; infinite where `white - dark` is not positive.
    pub variance: Vec<[f32; 3]>,
    /// The part of [`variance`](Self::variance) that is the stone frame's JPEG block-DC error
    /// (zero where no block estimate exists): constant inside an 8 x 8 block, so it is propagated
    /// onto the working grid as fully correlated. `None` when no pixel has one, which is every
    /// source but an 8-bit one.
    pub block_variance: Option<Vec<[f32; 3]>>,
    /// [`flag::SATURATED`] (stone or white frame) and [`flag::BELOW_NOISE`].
    pub mask: PixelMask,
    /// The stone frame was demosaiced from a Bayer mosaic ([`LinearImage::demosaiced`]): its
    /// pixel noise is correlated, which [`to_working`](Self::to_working) accounts for.
    pub demosaiced: bool,
}

impl TransmittanceImage {
    /// Area-averages the transmittance onto the working grid; masked pixels do not enter the
    /// average (see [`resample`]).
    ///
    /// The per-pixel part of the variance is averaged as independent noise; the block-DC part
    /// ([`block_variance`](Self::block_variance)) as fully correlated within a block: a working
    /// pixel of `N = scale^2` photo pixels carries `var_dc * min(1, 64 / N)` of it (module notes).
    ///
    /// The pixels of a demosaiced stone ([`demosaiced`](Self::demosaiced)) are not independent:
    /// the averaged variance is multiplied by [`demosaic_variance_factor`] of the channel and the
    /// grid's scale.
    ///
    /// # Errors
    ///
    /// As [`resample`].
    pub fn to_working(
        &self,
        grid: &WorkingGrid,
        options: &ResampleOptions,
    ) -> Result<ResampledImage, PhotometryError> {
        let mut image = self.to_working_independent(grid, *options)?;
        if self.demosaiced {
            let factors = [0, 1, 2].map(|c| demosaic_variance_factor(c, grid.scale));
            for variance in &mut image.variance {
                for c in 0..3 {
                    variance[c] *= f64_to_f32(factors[c]);
                }
            }
        }
        Ok(image)
    }

    /// [`to_working`](Self::to_working) with every pixel's noise taken as independent.
    fn to_working_independent(
        &self,
        grid: &WorkingGrid,
        options: ResampleOptions,
    ) -> Result<ResampledImage, PhotometryError> {
        let source = |variance: &[[f32; 3]]| {
            resample(
                &ResampleSource {
                    width: self.width,
                    height: self.height,
                    values: &self.values,
                    variance: Some(variance),
                    mask: Some(&self.mask),
                },
                grid,
                &options,
            )
        };
        let Some(block_variance) = &self.block_variance else {
            return source(&self.variance);
        };
        let per_pixel: Vec<[f32; 3]> = self
            .variance
            .iter()
            .zip(block_variance)
            .map(|(total, block)| [0, 1, 2].map(|c| (total[c] - block[c]).max(0.0)))
            .collect();
        let mut image = source(&per_pixel)?;
        let block = source(block_variance)?;
        // The independent average of the block variance is `var_dc / N`; the correlated one is
        // `var_dc * min(1, 64 / N)`, i.e. a factor `min(N, 64)` on top.
        let photo_pixels = grid.scale * grid.scale;
        let factor = f64_to_f32(photo_pixels.min((JPEG_BLOCK * JPEG_BLOCK) as f64).max(1.0));
        for (total, dc) in image.variance.iter_mut().zip(&block.variance) {
            for c in 0..3 {
                total[c] = dc[c].mul_add(factor, total[c]);
            }
        }
        Ok(image)
    }
}

/// The calibration of one view: the two mean frames, the noise model and what else the
/// transmittance needs of the white and dark frames. The frames themselves are not kept.
///
/// The mean white and dark frames are averaged once, when the calibration is built, and every
/// transmittance, white-frame level image and mean level of the view reads them from here.
/// [`CalibrationBuilder`] makes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewCalibration {
    pub(super) noise: NoiseModel,
    pub(super) white: (LinearImage, usize),
    pub(super) dark: (LinearImage, usize),
    pub(super) white_facts: Vec<FrameFacts>,
    pub(super) dark_facts: Vec<FrameFacts>,
    /// A bit per channel of every pixel clipped in any white frame.
    pub(super) clipped: Vec<u8>,
    /// Of the first white frame.
    pub(super) compression: Option<CompressionSums>,
    /// Saturation limit as a fraction of each frame's full scale.
    pub(super) saturation_fraction: f32,
}

impl ViewCalibration {
    /// The calibration of a view, estimating its noise from the frames.
    ///
    /// # Errors
    ///
    /// [`PhotometryError::NoFrames`] without a white frame, a size error for frames of mixed
    /// sizes, and the errors of [`estimate_noise`](super::estimate_noise).
    pub fn new(frames: CalibrationFrames, options: &NoiseOptions) -> Result<Self, PhotometryError> {
        if frames.white.is_empty() {
            return Err(PhotometryError::NoFrames);
        }
        let builder = CalibrationBuilder::new(CalibrationOptions {
            noise: *options,
            ..CalibrationOptions::default()
        })?;
        Self::fed(builder, frames)
    }

    /// The calibration of a view from its frames and a noise model that is already known.
    ///
    /// # Errors
    ///
    /// [`PhotometryError::NoFrames`] without a white frame, a size error for white frames or dark
    /// frames of mixed sizes.
    pub fn from_parts(
        frames: CalibrationFrames,
        noise: NoiseModel,
    ) -> Result<Self, PhotometryError> {
        let fraction = CalibrationOptions::default().saturation_fraction;
        Self::fed(CalibrationBuilder::with_noise(noise, fraction), frames)
    }

    /// `builder` with all of `frames`, finished.
    fn fed(
        mut builder: CalibrationBuilder,
        frames: CalibrationFrames,
    ) -> Result<Self, PhotometryError> {
        for frame in frames.white {
            builder.add_white(frame)?;
        }
        for frame in frames.dark {
            builder.add_dark(frame)?;
        }
        builder.finish()
    }

    /// The size and shooting data of the white frames.
    #[must_use]
    pub fn white_frames(&self) -> &[FrameFacts] {
        &self.white_facts
    }

    /// The size and shooting data of the dark frames.
    #[must_use]
    pub fn dark_frames(&self) -> &[FrameFacts] {
        &self.dark_facts
    }

    /// The noise model of the view.
    #[must_use]
    pub const fn noise(&self) -> &NoiseModel {
        &self.noise
    }

    /// The mean white frame and the number of frames averaged.
    #[must_use]
    pub const fn mean_white(&self) -> (&LinearImage, usize) {
        (&self.white.0, self.white.1)
    }

    /// The mean dark frame and the number of frames averaged; all zero and counted as one frame
    /// when the view has no dark frame, since RAW black levels are already removed.
    #[must_use]
    pub const fn mean_dark(&self) -> (&LinearImage, usize) {
        (&self.dark.0, self.dark.1)
    }

    /// The mean over the pixels of the mean white frame minus the mean dark frame (not below
    /// zero), per color channel: the camera RGB of the empty backlight.
    #[must_use]
    pub fn mean_signal_rgb(&self) -> [f64; 3] {
        let (white, dark) = (&self.white.0, &self.dark.0);
        let mut sum = [0.0_f64; 3];
        for (w, d) in white.pixels.iter().zip(&dark.pixels) {
            for c in 0..3 {
                sum[c] += f64::from((w[c] - d[c]).max(0.0));
            }
        }
        let n = white.pixels.len().max(1) as f64;
        [sum[0] / n, sum[1] / n, sum[2] / n]
    }

    /// The transmittance image of `stone` for this view.
    ///
    /// # Errors
    ///
    /// [`PhotometryError::NoFrames`] without a white frame, [`PhotometryError::SizeMismatch`]
    /// when the stone photo and the frames differ in size.
    pub fn transmittance(
        &self,
        stone: &LinearImage,
        options: &TransmittanceOptions,
    ) -> Result<TransmittanceImage, PhotometryError> {
        self.transmittance_masked(stone, options, None)
    }

    /// [`transmittance`](Self::transmittance) with the stone's exclusion mask, at the stone
    /// photo's resolution, for the estimate of the stone's compression error (the pixels the
    /// mask flags, outline and edge included, do not enter it). Without a mask every pixel does.
    ///
    /// # Errors
    ///
    /// As [`transmittance`](Self::transmittance), and [`PhotometryError::SizeMismatch`] when the
    /// mask and the stone photo differ in size.
    pub fn transmittance_masked(
        &self,
        stone: &LinearImage,
        options: &TransmittanceOptions,
        stone_mask: Option<&PixelMask>,
    ) -> Result<TransmittanceImage, PhotometryError> {
        let (white, n_white) = self.mean_white();
        let (dark, n_dark) = self.mean_dark();
        stone.require_same_size(white)?;
        white.require_same_size(dark)?;
        if let Some(mask) =
            stone_mask.filter(|m| m.width() != stone.width || m.height() != stone.height)
        {
            return Err(PhotometryError::SizeMismatch {
                expected: [stone.width, stone.height],
                found: [mask.width(), mask.height()],
            });
        }
        let (compression_white, compression_stone) = self.compression_terms(stone, stone_mask);
        let terms = PixelTerms {
            white,
            dark,
            n_w: n_white as f32,
            n_d: n_dark as f32,
            compression_white,
            compression_stone,
            stone_limit: stone.full_scale * self.saturation_fraction,
            white_limit: white.full_scale * self.saturation_fraction,
        };
        let count = stone.pixels.len();
        let mut values = Vec::with_capacity(count);
        let mut variance = Vec::with_capacity(count);
        // The block plane (12 bytes a pixel) exists only when the stone has a block-DC estimate.
        let has_block_term = compression_stone.block_dc.iter().any(|&v| v > 0.0);
        let mut block_variance = Vec::with_capacity(if has_block_term { count } else { 0 });
        let mut any_block = false;
        let mut mask = stone.clear_mask();
        for i in 0..count {
            let (x, y) = (i % stone.width, i / stone.width);
            let mut t = [0.0_f32; 3];
            let mut var = [f32::INFINITY; 3];
            let mut block = [0.0_f32; 3];
            let mut bits = 0_u8;
            for c in 0..3 {
                let result = self.channel_of(&terms, stone, *options, i, c);
                bits |= result.bits;
                t[c] = result.t;
                var[c] = result.var;
                block[c] = result.block;
                any_block |= result.block > 0.0;
            }
            if bits != 0 {
                mask.set(x, y, bits);
            }
            values.push(t);
            variance.push(var);
            if has_block_term {
                block_variance.push(block);
            }
        }
        Ok(TransmittanceImage {
            width: stone.width,
            height: stone.height,
            values,
            variance,
            block_variance: (has_block_term && any_block).then_some(block_variance),
            mask,
            demosaiced: stone.demosaiced,
        })
    }

    /// The compression error of an 8-bit source, as `(white and dark frames, stone)`. The
    /// stone's own term comes from the stone frame (a robust Laplacian: a flat frame compresses
    /// almost perfectly, a textured stone does not); the white and dark frames use the local
    /// variance of the first white frame, which is correctly tiny for a flat frame. The assumed
    /// constant only where the frame offers no usable estimate.
    fn compression_terms(
        &self,
        stone: &LinearImage,
        stone_mask: Option<&PixelMask>,
    ) -> ([f32; 3], StoneCompression) {
        let compression_white = self
            .compression
            .and_then(|sums| sums.sigma(&self.noise))
            .unwrap_or([COMPRESSION_SIGMA_ENCODED; 3]);
        let compression_stone = if stone.variance.is_some() {
            StoneCompression {
                ac: compression_white,
                block_dc: [0.0; 3],
            }
        } else {
            estimate_stone_compression(stone, &self.noise, stone_mask, self.saturation_fraction)
                .unwrap_or(StoneCompression {
                    ac: [COMPRESSION_SIGMA_ENCODED; 3],
                    block_dc: [0.0; 3],
                })
        };
        (compression_white, compression_stone)
    }

    /// Channel `channel` of pixel `pixel`: the transmittance, its variance, the block-DC part of
    /// it and the mask bits.
    fn channel_of(
        &self,
        terms: &PixelTerms<'_>,
        stone: &LinearImage,
        options: TransmittanceOptions,
        pixel: usize,
        channel: usize,
    ) -> ChannelResult {
        let (stone_value, white_value, dark_value) = (
            stone.pixels[pixel][channel],
            terms.white.pixels[pixel][channel],
            terms.dark.pixels[pixel][channel],
        );
        let mut result = ChannelResult {
            t: 0.0,
            var: f32::INFINITY,
            block: 0.0,
            bits: 0,
        };
        // A clip in any one of the averaged white frames counts, not only in the mean.
        if stone_value >= terms.stone_limit
            || white_value >= terms.white_limit
            || self.clipped[pixel] & (1 << channel) != 0
        {
            result.bits |= flag::SATURATED;
        }
        let span = white_value - dark_value;
        // The sensor noise plus, for a source that went through an assumed transfer curve, the
        // quantisation and compression variance of the encoding. A merged stone (HDR) brings its
        // own sensor variance; the encoding of an 8-bit source adds to it exactly as it does to
        // a single frame.
        let sensor_s = stone.variance.as_ref().map_or_else(
            || self.noise.variance(channel, stone_value),
            |variance| variance[pixel][channel],
        );
        let var_s = sensor_s
            + encoding_variance_with(
                stone.source,
                stone.non_linear_source,
                stone_value,
                terms.compression_stone.ac[channel],
            );
        let var_w = (self.noise.variance(channel, white_value)
            + encoding_variance_with(
                terms.white.source,
                terms.white.non_linear_source,
                white_value,
                terms.compression_white[channel],
            ))
            / terms.n_w;
        let var_d = (self.noise.variance(channel, dark_value)
            + encoding_variance_with(
                terms.dark.source,
                terms.dark.non_linear_source,
                dark_value,
                terms.compression_white[channel],
            ))
            / terms.n_d;
        let var_span = var_w + var_d;
        if span <= 0.0 || span < options.min_snr * var_span.sqrt() {
            result.bits |= flag::BELOW_NOISE;
        }
        if span > 0.0 {
            result.t = (stone_value - dark_value) / span;
            let one_minus = 1.0 - result.t;
            result.var = (one_minus * one_minus)
                .mul_add(var_d, (result.t * result.t).mul_add(var_w, var_s))
                / (span * span);
            // The stone frame's block-DC error, divided by the span like the rest.
            let dc = block_dc_variance(
                stone.source,
                stone.non_linear_source,
                stone_value,
                terms.compression_stone.block_dc[channel],
            ) / (span * span);
            result.block = dc;
            result.var += dc;
        }
        result
    }
}

/// What every pixel of one transmittance shares: the mean frames, their counts, the compression
/// terms and the saturation limits.
struct PixelTerms<'a> {
    white: &'a LinearImage,
    dark: &'a LinearImage,
    n_w: f32,
    n_d: f32,
    compression_white: [f32; 3],
    compression_stone: StoneCompression,
    stone_limit: f32,
    white_limit: f32,
}

/// One channel of one pixel of a transmittance.
struct ChannelResult {
    t: f32,
    var: f32,
    block: f32,
    bits: u8,
}
