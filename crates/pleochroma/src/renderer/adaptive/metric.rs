//! The adaptive-sampling error metric (guide section 6.3).
//!
//! Each pixel holds the summed samples (`sum`) and the summed odd-index samples (`half_b`). The
//! other half is `A = sum - half_b`. Both half means are tone-mapped with the render's own
//! sRGB tone-map, converted to CIE L\*a\*b\* (D65) and compared with CIEDE2000; half of that
//! difference estimates the error of the full mean. A tile's error is the **maximum** pixel
//! error, so one glinting pixel keeps the whole tile alive.
//!
//! The display step is the export's sRGB conversion **before** its 8-bit rounding
//! (`tonemap_pixel_unquantized`): rounding both halves to display codes would read noise below
//! one code value as zero and stop dark or flat tiles too early.
//!
//! The display step is always sRGB with the ACES curve, whatever color space is exported, and it
//! follows the process-wide highlight rule ([`crate::color::highlight_rule`]); the GPU reduction
//! reads the same rule, so a run's stop decisions are reproducible only for a fixed rule.

use glam::Vec3;

use super::{LiveTiles, NoiseMetric};
use crate::{
    color::{
        HighlightRule,
        body_color::{delta_e_2000, srgb_to_lab},
        highlight_rule,
    },
    renderer::tonemap::tonemap_pixel_unquantized_under,
    share_out::share_out,
};

/// Lowest mean `L*` the relative metric divides by, so black areas do not divide by zero.
pub const L_FLOOR: f32 = 5.0;

/// Live tiles per thread below which the convergence check stays on the calling thread: a thread
/// costs more than the tiles it would measure.
const PARALLEL_CHECK_MIN_TILES: usize = 64;

/// What one tile measured: its worst pixel error and its mean lightness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileMeasure {
    /// Largest pixel error (`Delta E / 2`) in the tile; infinite when a half has no samples.
    pub max_pixel_error: f32,
    /// Mean `L*` of the tile's pixels, from the average of the two half means.
    pub mean_lightness: f32,
}

/// The display conversion works in f32; the f64 value is a Delta E or L* of normal size.
fn to_f32(value: f64) -> f32 {
    crate::cast::f64_to_f32(value)
}

/// Sample counts are far below 2^24, where f32 is exact.
pub(super) const fn count_f32(count: u32) -> f32 {
    count as f32
}

/// `L*a*b*` of a mean XYZ value after the render's tone-map (`scale` multiplies it first).
fn display_lab(mean: Vec3, scale: f32, rule: HighlightRule) -> [f64; 3] {
    let [r, g, b] = tonemap_pixel_unquantized_under(mean, scale, rule);
    srgb_to_lab([f64::from(r), f64::from(g), f64::from(b)])
}

/// Error and lightness of one pixel; `None` when either half has no samples.
///
/// `total` is the pixel's summed XYZ over `n` samples, `half_b` the sum of the `n_b` samples with
/// an odd absolute index, and `scale` the display multiplier applied to the means before the
/// tone-map.
#[must_use]
pub fn pixel_error(total: Vec3, half_b: Vec3, n: u32, n_b: u32, scale: f32) -> Option<(f32, f32)> {
    pixel_error_under_rule(total, half_b, (n, n_b), scale, highlight_rule())
}

/// [`pixel_error`] judged under an explicit highlight rule. The public form passes the
/// process-wide rule, which is what the picture shows (and what the GPU reduction reads); this
/// one fixes the rule, so the dependence is testable without touching the global. `counts` is
/// `(n, n_b)` as in [`live_tile_noises`].
pub(crate) fn pixel_error_under_rule(
    total: Vec3,
    half_b: Vec3,
    counts: (u32, u32),
    scale: f32,
    rule: HighlightRule,
) -> Option<(f32, f32)> {
    let (n, n_b) = counts;
    let n_a = n.saturating_sub(n_b);
    if n_a == 0 || n_b == 0 {
        return None;
    }
    let mean_a = (total - half_b) / count_f32(n_a);
    let mean_b = half_b / count_f32(n_b);
    // The accumulators drop non-finite samples, so a non-finite half mean comes only from an f32
    // overflow of finite samples (or a caller's own buffer). More samples cannot repair such a
    // sum, so spending them would not help: the pixel reports no error and zero lightness, the
    // same for either half that holds the overflow.
    if !(mean_a.is_finite() && mean_b.is_finite()) {
        return Some((0.0, 0.0));
    }
    let lab_a = display_lab(mean_a, scale, rule);
    let lab_b = display_lab(mean_b, scale, rule);
    let error = delta_e_2000(lab_a, lab_b) / 2.0;
    let lightness = f64::midpoint(lab_a[0], lab_b[0]);
    Some((to_f32(error), to_f32(lightness)))
}

/// Measures one tile: the maximum pixel error and the mean lightness.
///
/// `rect` is the tile's pixel rectangle `(x0, y0, x1, y1)` (end-exclusive) in a frame `width`
/// pixels wide; `sum` and `half_b` are the full-frame buffers. A pixel the buffers do not cover
/// makes the tile unmeasurable (infinite error), so it never converges by accident.
#[must_use]
pub fn tile_measure(
    sum: &[Vec3],
    half_b: &[Vec3],
    width: u32,
    rect: (u32, u32, u32, u32),
    n: u32,
    n_b: u32,
    scale: f32,
) -> TileMeasure {
    let counts = (n, n_b);
    let unmeasurable = TileMeasure {
        max_pixel_error: f32::INFINITY,
        mean_lightness: 0.0,
    };
    let (x0, y0, x1, y1) = rect;
    let mut max_error = 0.0_f32;
    let mut lightness_sum = 0.0_f64;
    let mut pixels = 0_u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let index = y as usize * width as usize + x as usize;
            let (Some(&total), Some(&half)) = (sum.get(index), half_b.get(index)) else {
                return unmeasurable;
            };
            let Some((error, lightness)) = pixel_error(total, half, counts.0, counts.1, scale)
            else {
                return unmeasurable;
            };
            // A NaN error propagates (`f32::max` would drop it) so the tile never converges by it.
            max_error = if error.is_nan() || max_error.is_nan() {
                f32::NAN
            } else {
                max_error.max(error)
            };
            lightness_sum += f64::from(lightness);
            pixels += 1;
        }
    }
    if pixels == 0 {
        return unmeasurable;
    }
    TileMeasure {
        max_pixel_error: max_error,
        mean_lightness: to_f32(lightness_sum / f64::from(pixels)),
    }
}

/// The noise of every live tile of `live` after a pass, in the order of `live.indices()`.
///
/// `counts` is `(n, n_b)`: the samples every live pixel holds and how many of them had an odd
/// absolute index. `sum` and `half_b` are the full-frame buffers. This is the CPU reference of
/// the GPU reduction (`adaptive_tile_error.wgsl`), and what [`super::AdaptiveRun::finish_pass`]
/// feeds its decision with.
#[must_use]
pub fn live_tile_noises(
    sum: &[Vec3],
    half_b: &[Vec3],
    live: &LiveTiles,
    counts: (u32, u32),
    scale: f32,
    metric: NoiseMetric,
) -> Vec<f32> {
    let indices = live.indices();
    let noise_of = |index: u32| {
        let rect = live.tile_rect(index);
        let measure = tile_measure(sum, half_b, live.width(), rect, counts.0, counts.1, scale);
        tile_noise(&measure, metric)
    };
    // A tile's noise depends on its own pixels alone, so the tiles are measured on several threads
    // and written to their own slots: the result is the serial one, bit for bit. Without threads
    // (wasm32 reports no parallelism) or with few tiles the calling thread does it all.
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(indices.len() / PARALLEL_CHECK_MIN_TILES)
        .max(1);
    if threads == 1 {
        return indices.iter().map(|&index| noise_of(index)).collect();
    }
    let per_thread = indices.len().div_ceil(threads);
    let mut noises = vec![0.0_f32; indices.len()];
    let noise_of = &noise_of;
    share_out(
        indices
            .chunks(per_thread)
            .zip(noises.chunks_mut(per_thread))
            .collect(),
        |(tiles, slots): (&[u32], &mut [f32])| {
            for (slot, &index) in slots.iter_mut().zip(tiles) {
                *slot = noise_of(index);
            }
        },
    );
    noises
}

/// The tile's error in the unit of `metric`, to be compared with the target noise.
///
/// The relative metric divides by `max(mean L*, L_FLOOR)`; the absolute one is the worst pixel
/// error itself.
#[must_use]
pub fn tile_noise(measure: &TileMeasure, metric: NoiseMetric) -> f32 {
    match metric {
        NoiseMetric::RelativeLstar => measure.max_pixel_error / measure.mean_lightness.max(L_FLOOR),
        NoiseMetric::AbsoluteDeltaE => measure.max_pixel_error,
    }
}
