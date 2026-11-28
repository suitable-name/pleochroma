//! Bilinear demosaicing of a Bayer mosaic, and what it does to the noise statistics.
//!
//! Needs no RAW decoder: the mosaic comes in as a plane of numbers, so this is always built.

/// Bilinear demosaicing of a 2 by 2 mosaic. `colours[row % 2][col % 2]` is 0 for red, 1 for
/// green, 2 for blue.
///
/// A channel missing at a pixel is the mean of that channel's samples in the
/// 3 by 3 neighbourhood (inside the image), taken in a fixed scan order.
///
/// # Panics
///
/// When `plane` holds fewer than `width * height` samples.
#[must_use]
pub fn demosaic_bilinear(
    plane: &[f32],
    width: usize,
    height: usize,
    colours: &[[usize; 2]; 2],
) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let own = colours[y & 1][x & 1];
            let mut sum = [0.0_f32; 3];
            let mut count = [0_u32; 3];
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let colour = colours[ny & 1][nx & 1];
                    sum[colour] += plane[ny * width + nx];
                    count[colour] += 1;
                }
            }
            let mut rgb = [0.0_f32; 3];
            for c in 0..3 {
                rgb[c] = if c == own {
                    plane[y * width + x]
                } else if count[c] > 0 {
                    sum[c] / count[c] as f32
                } else {
                    0.0
                };
            }
            out.push(rgb);
        }
    }
    out
}

/// The factor by which the variance of an AREA MEAN of demosaiced pixels exceeds the independent one.
///
/// The independent one is the variance that treating the pixels as independent gives, for the
/// colour `channel` (0 red, 1 green, 2 blue) and a mean over a square of `scale` pixels per side.
///
/// With `s^2` the variance of one sensor sample, the demosaiced pixels of a red or blue channel
/// have a mean per-pixel variance of `0.5625 s^2` (a quarter of the sites are native, half are
/// the mean of two samples, a quarter the mean of four) and green `0.625 s^2`. Every sample enters
/// the interpolation with a total weight of 4 (2 for green), so the mean over `N` pixels has the
/// variance `4 s^2 / N` (green `2 s^2 / N`), where independent pixels would give `0.5625 s^2 / N`
/// (`0.625 s^2 / N`): the factors `64 / 9` and `3.2`. They are exact for a large square; a square
/// of one pixel is independent (factor 1), and in between the gain grows with the square of the
/// share of the square that lies away from its edge, `(1 - 1 / scale)^2`, an approximation that is
/// exact at both ends.
#[must_use]
pub fn demosaic_variance_factor(channel: usize, scale: f64) -> f64 {
    let asymptote: f64 = if channel == 1 { 3.2 } else { 64.0 / 9.0 };
    let interior = (1.0 - 1.0 / scale.max(1.0)).powi(2);
    (asymptote - 1.0).mul_add(interior, 1.0)
}
