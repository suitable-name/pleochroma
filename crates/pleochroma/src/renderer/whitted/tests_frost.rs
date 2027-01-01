//! The frosted mean under a turning HDR map. Declared from `whitted/mod.rs`.

use glam::{DVec3, Vec3};

use super::{WhittedEnv, frost};
use crate::{
    optics::raytracer::EnvironmentSource,
    renderer::env_map::{EnvRotation, EnvironmentMap},
};

const WIDTH: usize = 64;
const HEIGHT: usize = 32;
const SOURCE_COLUMN: usize = 20;
const SOURCE_ROW: usize = 12;

/// A dim map with one bright texel, about 5.6 degrees across.
fn bright_source_map() -> EnvironmentMap {
    let pixels = (0..WIDTH * HEIGHT)
        .map(|index| {
            if index == SOURCE_ROW * WIDTH + SOURCE_COLUMN {
                [3000.0; 3]
            } else {
                [0.05; 3]
            }
        })
        .collect();
    EnvironmentMap::from_rgb(WIDTH, HEIGHT, pixels).expect("a consistent buffer")
}

/// The cosine-weighted mean of the interpolated radiance over the hemisphere of `normal`, by
/// brute force on a 1 degree grid (midpoints, solid-angle weights).
pub(super) fn reference_mean(env: &WhittedEnv<'_>, normal: Vec3, observer: Vec3) -> Vec3 {
    let normal = normal.as_dvec3();
    let mut sum = DVec3::ZERO;
    let mut weights = 0.0_f64;
    for polar in 0_u16..180 {
        let theta = (f64::from(polar) + 0.5).to_radians();
        let (sin_theta, cos_theta) = theta.sin_cos();
        for azimuth in 0_u16..360 {
            let phi = (f64::from(azimuth) + 0.5).to_radians();
            let direction = DVec3::new(sin_theta * phi.cos(), cos_theta, sin_theta * phi.sin());
            let cosine = direction.dot(normal);
            if cosine <= 0.0 {
                continue;
            }
            let weight = cosine * sin_theta;
            sum += env.leaf(direction.as_vec3(), observer).as_dvec3() * weight;
            weights += weight;
        }
    }
    (sum / weights).as_vec3()
}

/// The largest step between neighbouring turns beyond the brute-force integral's own step, over
/// the peak of the integral.
// measured 0.0040 on Linux; bound = 1.5 x, rounded up to two significant digits.
const WORST_STEP_OVER_PEAK_BOUND: f32 = 0.0061;

/// The largest distance of the mean to the brute-force integral, over the peak of the integral.
// measured 0.0140 on Linux; bound = 1.5 x, rounded up to two significant digits.
const WORST_ERROR_OVER_PEAK_BOUND: f32 = 0.021;

/// A small bright source turned in half-degree steps across a frosted facet's hemisphere
/// changes the frosted mean smoothly. No step between neighbouring turns is larger than the
/// brute-force integral's own step plus 0.61 percent of its peak, and the mean follows the
/// integral within 2.1 percent of the peak; both bounds are 1.5 times the values measured on
/// Linux. The 256 fixed spiral directions the importance-sampled quadrature replaces
/// missed the source at one turn and caught it at the next, a jump several times the peak.
#[test]
fn a_small_bright_source_turned_in_small_steps_changes_the_frosted_mean_smoothly() {
    let turned = measure_turned_source();
    assert!(
        turned.peak > 1.0,
        "the source is not seen: peak {}",
        turned.peak
    );
    assert!(
        turned.worst_step_over_peak <= WORST_STEP_OVER_PEAK_BOUND,
        "the mean steps by {} of the peak beyond the integral's own step",
        turned.worst_step_over_peak
    );
    assert!(
        turned.worst_error_over_peak <= WORST_ERROR_OVER_PEAK_BOUND,
        "the mean is {} of the peak off the integral",
        turned.worst_error_over_peak
    );
}

/// What the frosted mean does under the turning bright source.
struct TurnedSource {
    /// The largest channel of the integral over all turns.
    pub peak: f32,
    /// The largest `(step of the mean - step of the integral) / peak` between neighbouring turns.
    pub worst_step_over_peak: f32,
    /// The largest distance of the mean to the integral, over the peak.
    pub worst_error_over_peak: f32,
}

/// Turns the bright source in half-degree steps and measures [`TurnedSource`].
fn measure_turned_source() -> TurnedSource {
    let map = bright_source_map();
    let normal = EnvironmentMap::uv_to_direction(
        (SOURCE_COLUMN as f32 + 0.5) / WIDTH as f32,
        (SOURCE_ROW as f32 + 0.5) / HEIGHT as f32,
    );
    let observer = Vec3::Z;
    let mut quadrature = Vec::new();
    let mut reference = Vec::new();
    for step in 0_u16..=40 {
        let rotation = EnvRotation::from_yaw(f32::from(step) * 0.5_f32.to_radians());
        let env = WhittedEnv::new(EnvironmentSource::HdrMap {
            map: &map,
            exposure: 1.0,
            rotation,
        });
        quadrature.push(frost::mean(&env, normal, observer));
        reference.push(reference_mean(&env, normal, observer));
    }
    let peak = reference
        .iter()
        .map(|mean| mean.max_element())
        .fold(0.0_f32, f32::max);
    let mut worst_step_over_peak = f32::NEG_INFINITY;
    for (index, pair) in quadrature.windows(2).enumerate() {
        let step = (pair[1] - pair[0]).abs().max_element();
        let own = (reference[index + 1] - reference[index])
            .abs()
            .max_element();
        worst_step_over_peak = worst_step_over_peak.max((step - own) / peak);
    }
    let worst_error_over_peak = quadrature
        .iter()
        .zip(&reference)
        .map(|(found, expected)| (*found - *expected).abs().max_element() / peak)
        .fold(0.0_f32, f32::max);
    TurnedSource {
        peak,
        worst_step_over_peak,
        worst_error_over_peak,
    }
}
