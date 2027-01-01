//! The sRGB transfer curve (IEC 61966-2-1) and its inverse.

use pleochroma::cast::f64_to_f32;

#[cfg(test)]
thread_local! {
    /// How many times this thread evaluated the curve (a `powf`) instead of reading a table.
    static CURVE_EVALUATIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The number of curve evaluations this thread has made so far: the mechanism the tests
/// count, so that a table lookup that goes back to the curve is seen.
#[cfg(test)]
pub(super) fn curve_evaluations() -> u64 {
    CURVE_EVALUATIONS.with(std::cell::Cell::get)
}

/// Counts one curve evaluation (tests only).
#[cfg(test)]
fn count_curve_evaluation() {
    CURVE_EVALUATIONS.with(|count| count.set(count.get() + 1));
}

/// Counts one curve evaluation (tests only; nothing in a normal build).
#[cfg(not(test))]
const fn count_curve_evaluation() {}

/// The inverse sRGB EOTF: encoded value in `[0, 1]` to linear light.
#[must_use]
pub fn srgb_to_linear(encoded: f32) -> f32 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// The sRGB OETF: linear light to the encoded value in `[0, 1]`.
#[must_use]
pub fn linear_to_srgb(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        count_curve_evaluation();
        1.055_f32.mul_add(linear.powf(1.0 / 2.4), -0.055)
    }
}

/// The assumed standard deviation, in the ENCODED (sRGB) domain, of the compression error of an
/// 8-bit source: 2 codes of 255.
///
/// A conservative modelling constant, not a measurement (a quality 85 to 95 JPEG reproduces a
/// code within 1 to 3 codes RMS). The calibration uses it when the stone frame's own estimate
/// ([`estimate_stone_compression_sigma`]) is unavailable.
/// A flat white patch compresses almost perfectly, so it cannot stand in for a textured stone.
pub const COMPRESSION_SIGMA_ENCODED: f32 = 0.008;

/// The derivative of the inverse sRGB EOTF at the encoded value `encoded`.
fn srgb_to_linear_slope(encoded: f32) -> f32 {
    if encoded <= 0.040_45 {
        1.0 / 12.92
    } else {
        count_curve_evaluation();
        2.4 / 1.055 * ((encoded + 0.055) / 1.055).powf(1.4)
    }
}

/// What the 256 codes of an 8-bit source give at each step of the encoding model: the linear
/// value, its encoded value and the slope of the inverse EOTF there, each computed by the same
/// functions a pixel of any other value goes through.
struct CodeTables {
    linear: [f32; 256],
    encoded: [f32; 256],
    slope: [f32; 256],
}

/// The tables of [`CodeTables`], built on first use.
fn code_tables() -> &'static CodeTables {
    static TABLES: std::sync::OnceLock<CodeTables> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let linear = srgb8_table();
        let mut encoded = [0.0_f32; 256];
        let mut slope = [0.0_f32; 256];
        for (code, &value) in linear.iter().enumerate() {
            encoded[code] = linear_to_srgb(value);
            slope[code] = srgb_to_linear_slope(encoded[code]);
        }
        CodeTables {
            linear,
            encoded,
            slope,
        }
    })
}

/// The code whose linear value is exactly `value`, when there is one (the pixels of a decoded
/// 8-bit frame are all table values).
fn code_of(value: f32) -> Option<usize> {
    let linear = &code_tables().linear;
    let at = linear.partition_point(|&t| t < value);
    (linear
        .get(at)
        .is_some_and(|t| t.to_bits() == value.to_bits()))
    .then_some(at)
}

/// The sRGB-encoded value of the linear value `linear` clamped to `[0, 1]`: a table lookup for
/// the value of an 8-bit code, [`linear_to_srgb`] otherwise.
fn encode_clamped(linear: f32) -> f32 {
    let value = linear.clamp(0.0, 1.0);
    code_of(value).map_or_else(|| linear_to_srgb(value), |code| code_tables().encoded[code])
}

/// The slope of the inverse EOTF at the encoded value of the linear value `linear` (clamped to
/// `[0, 1]`). A table lookup for the value of an 8-bit code. For any other value (an averaged
/// frame) the closed form `2.4 / 1.055 * linear^(1.4 / 2.4)` of the same slope, one `powf`.
fn slope_at_linear(linear: f32) -> f32 {
    let value = linear.clamp(0.0, 1.0);
    code_of(value).map_or_else(
        || {
            if value <= 0.003_130_8 {
                1.0 / 12.92
            } else {
                count_curve_evaluation();
                2.4 / 1.055 * value.powf(1.4 / 2.4)
            }
        },
        |code| code_tables().slope[code],
    )
}

/// The variance, in linear light, that the encoding of a non-linear source adds to a pixel of
/// linear value `linear`, with the compression term `compression_sigma`.
///
/// `compression_sigma` is the standard deviation, in the encoded domain and in units of the
/// encoded range, of the compression error of an 8-bit source; for example the estimate of
/// [`estimate_compression_sigma`], or the assumed [`COMPRESSION_SIGMA_ENCODED`].
///
/// The encoded value has the quantisation variance `step^2 / 12` (`step` = 1/255 for 8 bits,
/// 1/65535 for a 16-bit file) and, for an 8-bit source, the compression variance
/// `compression_sigma^2`. Both are propagated through the derivative of the inverse sRGB EOTF at
/// the pixel's encoded value, `var_linear = f'(e)^2 (step^2 / 12 + sigma_c^2)`. Zero for a source
/// that was measured as linear (RAW).
#[must_use]
pub fn encoding_variance_with(
    source: super::linear::SourceKind,
    non_linear: bool,
    linear: f32,
    compression_sigma: f32,
) -> f32 {
    use super::linear::SourceKind;
    if !non_linear {
        return 0.0;
    }
    let (step, compression) = match source {
        SourceKind::Raw => return 0.0,
        SourceKind::Tiff16 => (1.0 / 65535.0, 0.0),
        SourceKind::Rgb8 => (1.0 / 255.0, compression_sigma.max(0.0)),
    };
    let slope = slope_at_linear(linear);
    slope * slope * f32::mul_add(compression, compression, step * step / 12.0)
}

/// The largest compression sigma [`estimate_compression_sigma`] returns (four times the assumed
/// constant): a white frame with real texture (dust, a grainy diffuser) must not blow the noise
/// model up.
pub const COMPRESSION_SIGMA_MAX: f32 = 4.0 * COMPRESSION_SIGMA_ENCODED;

/// The half width of the box of [`estimate_compression_sigma`] (a 5 x 5 box).
const BOX_RADIUS: usize = 2;

/// Estimates the compression error of an 8-bit white frame from the frame itself.
///
/// Per channel, the standard deviation in the ENCODED domain of the difference between a pixel
/// and the mean of its 5 x 5 box, with
///
/// * the box-filter factor `1 - 1/25` divided out (for independent noise the pixel differs from
///   the box mean, which contains the pixel, by `sigma sqrt(1 - 1/25)`),
/// * the sensor noise of `noise` (propagated to the encoded domain through the slope of the sRGB
///   curve) and the quantisation `1/255^2/12` subtracted in variance,
/// * pixels whose box holds a saturated value (`white.full_scale * saturation_fraction`) skipped.
///
/// What is left is the compression error plus any real texture of the frame, capped at
/// [`COMPRESSION_SIGMA_MAX`]. `None` for a source that is not an 8-bit file, a frame smaller than
/// 7 x 7 pixels, or fewer than 16 usable pixels in a channel: the caller falls back to the
/// constant [`COMPRESSION_SIGMA_ENCODED`].
///
/// A flat white frame compresses almost perfectly, so this is the right estimate for the WHITE
/// frame's own term only and a large under-estimate for the stone: the stone frame uses
/// [`estimate_stone_compression_sigma`] instead.
#[must_use]
pub fn estimate_compression_sigma(
    white: &super::linear::LinearImage,
    noise: &super::noise::NoiseModel,
    saturation_fraction: f32,
) -> Option<[f32; 3]> {
    CompressionSums::of(white, saturation_fraction)?.sigma(noise)
}

/// The pixels of the box of [`estimate_compression_sigma`].
const BOX_PIXELS: f64 = ((2 * BOX_RADIUS + 1) * (2 * BOX_RADIUS + 1)) as f64;

/// What [`estimate_compression_sigma`] takes from a white frame: the sums over its usable
/// pixels, per channel. The noise model is not needed for them, so they can be made while the
/// frame is at hand and the model is not known yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CompressionSums {
    count: [u64; 3],
    squares: [f64; 3],
    per_slope: [f64; 3],
    signal_per_slope: [f64; 3],
}

impl CompressionSums {
    /// The sums of `white`; `None` for a source that is not an 8-bit file or a frame smaller
    /// than 7 x 7 pixels.
    pub(super) fn of(
        white: &super::linear::LinearImage,
        saturation_fraction: f32,
    ) -> Option<Self> {
        use super::linear::SourceKind;
        if white.source != SourceKind::Rgb8 || !white.non_linear_source {
            return None;
        }
        let (width, height) = (white.width, white.height);
        if width < 2 * BOX_RADIUS + 3 || height < 2 * BOX_RADIUS + 3 {
            return None;
        }
        let limit = white.full_scale * saturation_fraction;
        let encoded: Vec<[f32; 3]> = white.pixels.iter().map(|p| p.map(encode_clamped)).collect();
        let mut sums = Self {
            count: [0; 3],
            squares: [0.0; 3],
            per_slope: [0.0; 3],
            signal_per_slope: [0.0; 3],
        };
        for c in 0..3 {
            for y in BOX_RADIUS..height - BOX_RADIUS {
                for x in BOX_RADIUS..width - BOX_RADIUS {
                    let (mut sum, mut saturated) = (0.0_f64, false);
                    for dy in 0..=2 * BOX_RADIUS {
                        for dx in 0..=2 * BOX_RADIUS {
                            let i = (y + dy - BOX_RADIUS) * width + (x + dx - BOX_RADIUS);
                            saturated |= white.pixels[i][c] >= limit;
                            sum += f64::from(encoded[i][c]);
                        }
                    }
                    if saturated {
                        continue;
                    }
                    let i = y * width + x;
                    let difference = f64::from(encoded[i][c]) - sum / BOX_PIXELS;
                    sums.squares[c] = difference.mul_add(difference, sums.squares[c]);
                    let slope = f64::from(slope_at_linear(white.pixels[i][c]));
                    let inverse = 1.0 / (slope * slope);
                    sums.per_slope[c] += inverse;
                    sums.signal_per_slope[c] = f64::from(white.pixels[i][c].max(0.0))
                        .mul_add(inverse, sums.signal_per_slope[c]);
                    sums.count[c] += 1;
                }
            }
        }
        Some(sums)
    }

    /// The compression sigma with the sensor noise of `noise` taken out; `None` with fewer than
    /// 16 usable pixels in a channel.
    pub(super) fn sigma(&self, noise: &super::noise::NoiseModel) -> Option<[f32; 3]> {
        let quantisation = 1.0 / (255.0 * 255.0 * 12.0);
        let mut out = [0.0_f32; 3];
        for c in 0..3 {
            if self.count[c] < 16 {
                return None;
            }
            let n = self.count[c] as f64;
            let sensor = f64::from(noise.a[c]).mul_add(
                self.per_slope[c],
                f64::from(noise.b[c]) * self.signal_per_slope[c],
            );
            let variance =
                self.squares[c] / n / (1.0 - 1.0 / BOX_PIXELS) - sensor / n - quantisation;
            out[c] = sigma_f32(variance);
        }
        Some(out)
    }
}

/// The standard deviation of a (possibly negative, estimated) variance as `f32`, capped at
/// [`COMPRESSION_SIGMA_MAX`].
fn sigma_f32(variance: f64) -> f32 {
    f64_to_f32(variance.max(0.0).sqrt()).min(COMPRESSION_SIGMA_MAX)
}

/// The median of `values` (the upper middle element for an even count); reorders the slice.
/// `values` must not be empty.
fn median(values: &mut [f64]) -> f64 {
    let middle = values.len() / 2;
    *values.select_nth_unstable_by(middle, f64::total_cmp).1
}

/// The ratio of the median absolute deviation of a normal variable to its standard deviation.
const MAD_TO_SIGMA: f64 = 0.6745;

/// The variance gain of the 3 x 3 Laplacian `4 p - (left + right + up + down)` for independent
/// noise: `4^2 + 4 * 1^2`.
const LAPLACIAN_VARIANCE_GAIN: f64 = 20.0;

/// The fewest pixels a channel needs for [`estimate_stone_compression_sigma`].
const MIN_STONE_PIXELS: usize = 16;

/// The side of a JPEG transform block in pixels (the grid the block-mean estimate of
/// [`estimate_stone_compression`] is aligned to: pixel 0 of the decoded image).
pub const JPEG_BLOCK: usize = 8;

/// The fewest usable block-mean Laplacians a channel needs for the block-DC estimate; below this
/// the block-DC term is reported as zero.
const MIN_STONE_BLOCKS: usize = 9;

/// The compression error of an 8-bit stone frame in the ENCODED domain, in units of the encoded
/// range, split into the two parts that propagate differently.
///
/// A JPEG's error on smooth content is the per-pixel AC quantisation error, which averages down
/// when pixels are averaged, plus one DC quantisation offset per 8 x 8 block. The DC offset is
/// constant inside a block, so it does NOT average down over a region of one block or less.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StoneCompression {
    /// The per-pixel (AC and high-frequency) standard deviation, per channel: what
    /// [`estimate_stone_compression_sigma`] returns.
    pub ac: [f32; 3],
    /// The standard deviation of the per-block DC offset, per channel (zero when the frame holds
    /// too few clear blocks to estimate it).
    pub block_dc: [f32; 3],
}

/// The linear-light variance of the block-DC error `block_dc_sigma` (encoded domain) at the pixel
/// of linear value `linear`: `f'(e)^2 sigma_dc^2`. Zero for a source that is not an 8-bit
/// non-linear file.
#[must_use]
pub(super) fn block_dc_variance(
    source: super::linear::SourceKind,
    non_linear: bool,
    linear: f32,
    block_dc_sigma: f32,
) -> f32 {
    if !non_linear || source != super::linear::SourceKind::Rgb8 {
        return 0.0;
    }
    let sigma = block_dc_sigma.max(0.0);
    if sigma <= 0.0 {
        return 0.0;
    }
    let slope = slope_at_linear(linear);
    slope * slope * sigma * sigma
}

/// The standard deviation of the per-block DC offset of channel `c`, from the robust Laplacian
/// of the 8 x 8 block means (`pixel_total` is the pixel-level variance estimate that the block
/// means also contain, divided by 64 and subtracted).
fn block_dc_sigma(
    encoded: &[[f32; 3]],
    clear: &[bool],
    c: usize,
    (width, height): (usize, usize),
    pixel_total: f64,
) -> f32 {
    let (nbx, nby) = (width / JPEG_BLOCK, height / JPEG_BLOCK);
    if nbx < 3 || nby < 3 {
        return 0.0;
    }
    let mut means = vec![0.0_f64; nbx * nby];
    let mut usable = vec![false; nbx * nby];
    let block_area = (JPEG_BLOCK * JPEG_BLOCK) as f64;
    for by in 0..nby {
        for bx in 0..nbx {
            let (mut sum, mut all_clear) = (0.0_f64, true);
            for y in by * JPEG_BLOCK..(by + 1) * JPEG_BLOCK {
                for x in bx * JPEG_BLOCK..(bx + 1) * JPEG_BLOCK {
                    all_clear &= clear[y * width + x];
                    sum += f64::from(encoded[y * width + x][c]);
                }
            }
            means[by * nbx + bx] = sum / block_area;
            usable[by * nbx + bx] = all_clear;
        }
    }
    let mut laplacians: Vec<f64> = Vec::new();
    for by in 1..nby - 1 {
        for bx in 1..nbx - 1 {
            let i = by * nbx + bx;
            let around = [i, i - 1, i + 1, i - nbx, i + nbx];
            if around.iter().all(|&k| usable[k]) {
                laplacians.push(4.0_f64.mul_add(
                    means[i],
                    -(means[i - 1] + means[i + 1] + means[i - nbx] + means[i + nbx]),
                ));
            }
        }
    }
    if laplacians.len() < MIN_STONE_BLOCKS {
        return 0.0;
    }
    let centre = median(&mut laplacians);
    let mut deviations: Vec<f64> = laplacians.iter().map(|l| (l - centre).abs()).collect();
    let spread = median(&mut deviations) / MAD_TO_SIGMA;
    let variance = spread * spread / LAPLACIAN_VARIANCE_GAIN - pixel_total / block_area;
    sigma_f32(variance)
}

/// Estimates the compression error of an 8-bit STONE frame from the frame itself, as the
/// per-pixel part only.
///
/// This is [`estimate_stone_compression`] without the block-DC part; see there for the method.
#[must_use]
pub fn estimate_stone_compression_sigma(
    image: &super::linear::LinearImage,
    noise: &super::noise::NoiseModel,
    mask: Option<&super::mask::PixelMask>,
    saturation_fraction: f32,
) -> Option<[f32; 3]> {
    estimate_stone_compression(image, noise, mask, saturation_fraction).map(|s| s.ac)
}

/// Estimates the compression error of an 8-bit STONE frame from the frame itself: the per-pixel
/// part ([`StoneCompression::ac`]) and the block-DC part ([`StoneCompression::block_dc`]).
///
/// JPEG error is high frequency, while the stone's radiance is smooth at the working resolution
/// of the rig (about 24 pixels per mm), so a robust high-pass estimator separates the two. Per
/// channel, on the ENCODED frame:
///
/// 1. the 3 x 3 Laplacian `4 p - (left + right + up + down)` of every usable pixel (variance
///    `20 sigma^2` for independent noise, and zero for a locally linear radiance);
/// 2. the robust spread `MAD / 0.6745` of those values, which ignores the outline, inclusions and
///    facet edges that are a minority of the pixels, divided by `sqrt(20)`;
/// 3. the sensor noise of `noise` (propagated to the encoded domain through the slope of the sRGB
///    curve, median over the same pixels) and the quantisation `1/255^2/12` subtracted in
///    variance;
/// 4. the square root of what is left (zero when negative), capped at
///    [`COMPRESSION_SIGMA_MAX`]: the AC part.
///
/// The block-DC part is what the Laplacian cannot see: the DC offset of each 8 x 8 JPEG block is
/// constant inside the block, so it shows only on the one-pixel seams, which the robust spread
/// discards. It is estimated from the 8 x 8 block means of the encoded frame (blocks aligned to
/// pixel 0, the JPEG grid of the decoded image, every one of whose 64 pixels is clear), by the
/// same robust Laplacian over the blocks whose four neighbours are clear too:
/// `sigma_block^2 = (MAD / 0.6745)^2 / 20`. The block mean also holds the pixel-level noise
/// averaged down by 64, so `total / 64` (the pixel-level variance of step 2, before the sensor
/// and quantisation subtraction) is subtracted; what is left, clamped at zero, is the DC variance,
/// capped at [`COMPRESSION_SIGMA_MAX`]. Fewer than nine usable blocks (or fewer than three blocks
/// across or down) report zero. The estimate assumes the stone's radiance is smooth over a block,
/// as it is at the rig's working resolution, so a crop of the decoded frame must keep the 8-pixel
/// alignment.
///
/// `mask` (the stone's exclusion mask at the frame's resolution, [`super::PixelMask`]) removes
/// every pixel with a flag at it or at one of its four neighbours; without a mask every pixel is
/// used. Pixels whose neighbourhood holds a saturated value (`image.full_scale *
/// saturation_fraction`) are skipped as well.
///
/// `None` for a source that is not an 8-bit file, a frame smaller than 5 x 5 pixels, a mask of
/// another size, or fewer than 16 usable pixels in a channel: the caller falls back to the
/// constant [`COMPRESSION_SIGMA_ENCODED`].
///
/// This measures the excess high-frequency noise of the decoded frame. A codec that smooths the
/// sensor noise away (a strong JPEG on a noisy frame) leaves less than the noise model predicts
/// and the estimate then reads low (it never goes negative); chroma subsampling correlates the
/// error between neighbouring pixels, which also reads low. Both errors are on the optimistic
/// side by a bounded amount; the Birge ratio of the fit remains the backstop.
#[must_use]
pub fn estimate_stone_compression(
    image: &super::linear::LinearImage,
    noise: &super::noise::NoiseModel,
    mask: Option<&super::mask::PixelMask>,
    saturation_fraction: f32,
) -> Option<StoneCompression> {
    use super::linear::SourceKind;
    if image.source != SourceKind::Rgb8 || !image.non_linear_source {
        return None;
    }
    let (width, height) = (image.width, image.height);
    if width < 5 || height < 5 {
        return None;
    }
    if mask.is_some_and(|m| m.width() != width || m.height() != height) {
        return None;
    }
    let limit = image.full_scale * saturation_fraction;
    let encoded: Vec<[f32; 3]> = image.pixels.iter().map(|p| p.map(encode_clamped)).collect();
    let quantisation = 1.0 / (255.0 * 255.0 * 12.0);
    let mut out = StoneCompression {
        ac: [0.0_f32; 3],
        block_dc: [0.0_f32; 3],
    };
    for c in 0..3 {
        // A pixel is clear when it is unsaturated and carries no mask flag (the block-DC estimate
        // needs whole blocks of them).
        let clear: Vec<bool> = (0..width * height)
            .map(|i| {
                image.pixels[i][c] < limit && mask.is_none_or(|m| m.is_clear(i % width, i / width))
            })
            .collect();
        let mut laplacians: Vec<f64> = Vec::new();
        let mut sensors: Vec<f64> = Vec::new();
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                let i = y * width + x;
                let around = [i, i - 1, i + 1, i - width, i + width];
                if around.iter().any(|&k| image.pixels[k][c] >= limit) {
                    continue;
                }
                if let Some(mask) = mask {
                    let blocked = [(x, y), (x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                        .iter()
                        .any(|&(px, py)| !mask.is_clear(px, py));
                    if blocked {
                        continue;
                    }
                }
                let neighbours = encoded[i - 1][c]
                    + encoded[i + 1][c]
                    + encoded[i - width][c]
                    + encoded[i + width][c];
                laplacians.push(f64::from(4.0_f32.mul_add(encoded[i][c], -neighbours)));
                let slope = f64::from(slope_at_linear(image.pixels[i][c]));
                sensors.push(f64::from(noise.variance(c, image.pixels[i][c])) / (slope * slope));
            }
        }
        if laplacians.len() < MIN_STONE_PIXELS {
            return None;
        }
        let centre = median(&mut laplacians);
        let mut deviations: Vec<f64> = laplacians.iter().map(|l| (l - centre).abs()).collect();
        let spread = median(&mut deviations) / MAD_TO_SIGMA;
        let total = spread * spread / LAPLACIAN_VARIANCE_GAIN;
        let variance = total - median(&mut sensors) - quantisation;
        out.ac[c] = sigma_f32(variance);
        out.block_dc[c] = block_dc_sigma(&encoded, &clear, c, (width, height), total);
    }
    Some(out)
}

/// The linear value of every 8-bit code.
#[must_use]
pub fn srgb8_table() -> [f32; 256] {
    let mut table = [0.0_f32; 256];
    for (code, slot) in table.iter_mut().enumerate() {
        *slot = srgb_to_linear(code as f32 / 255.0);
    }
    table
}
