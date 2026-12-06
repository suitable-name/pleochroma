//! Fixtures shared by the adaptive driver tests: the frame, the settings builder, a clean/noisy
//! sample function and the pass tracer.

use glam::Vec3;

use super::{AdaptiveSettings, NoiseMetric, Pass, tests_metric::unit};

/// Frame of three 16-pixel tiles in a row.
pub(super) const WIDTH: u32 = 48;
/// Frame height.
pub(super) const HEIGHT: u32 = 16;

/// Absolute-metric settings with the given sample counts.
pub(super) const fn settings(
    pass_spp: u32,
    min_spp: u32,
    max_spp: u32,
    target_noise: f32,
) -> AdaptiveSettings {
    AdaptiveSettings {
        target_noise,
        metric: NoiseMetric::AbsoluteDeltaE,
        min_spp,
        max_spp,
        pass_spp,
        tile: 16,
    }
}

/// Samples that are exactly 0.5 in the left two tiles and wild noise in the right one.
pub(super) fn clean_left_noisy_right(x: u32, y: u32, sample: u32) -> Vec3 {
    if x < 32 {
        Vec3::splat(0.5)
    } else {
        Vec3::splat(unit(y * WIDTH + x, sample) * 4.0)
    }
}

/// Traces `pass` with `value(x, y, sample)` into the buffers, as the pass contract says.
pub(super) fn trace_pass(
    pass: &Pass,
    width: u32,
    value: &dyn Fn(u32, u32, u32) -> Vec3,
    sum: &mut [Vec3],
    half_b: &mut [Vec3],
) {
    for &tile in pass.live.indices() {
        let (x0, y0, x1, y1) = pass.live.tile_rect(tile);
        for y in y0..y1 {
            for x in x0..x1 {
                let pixel = (y * width + x) as usize;
                for sample in pass.first_sample..pass.first_sample + pass.spp {
                    let v = value(x, y, sample);
                    sum[pixel] += v;
                    if !sample.is_multiple_of(2) {
                        half_b[pixel] += v;
                    }
                }
            }
        }
    }
}
