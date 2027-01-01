//! Tests of the aggregate rules of the image comparison (mean z, per component bounds, per-pixel
//! rule over X, Y and Z); see the parent module.

use super::*;

const SIDE: u32 = 8;
const SAMPLES: u32 = 50;

/// A deterministic sample value with spread, the same for every component.
fn pattern(pixel: usize, sample: usize) -> f32 {
    0.1f32.mul_add(((sample * 7 + pixel * 3) % 5) as f32, 1.0)
}

/// The CPU samples (a `Vec3` of the pattern) and GPU samples (XYZ triples of the pattern)
/// for a `SIDE x SIDE` frame; `gpu_shift` adds a constant to one GPU component.
fn samples(gpu_shift: Option<(usize, f32)>) -> (Vec<Vec3>, Vec<f32>) {
    let pixels = (SIDE * SIDE) as usize;
    let per_pixel = SAMPLES as usize;
    let mut cpu = Vec::with_capacity(pixels * per_pixel);
    let mut gpu = Vec::with_capacity(pixels * per_pixel * 3);
    for pixel in 0..pixels {
        for sample in 0..per_pixel {
            let v = pattern(pixel, sample);
            cpu.push(Vec3::splat(v));
            for channel in 0..3 {
                gpu.push(match gpu_shift {
                    Some((shifted, delta)) if shifted == channel => v + delta,
                    _ => v,
                });
            }
        }
    }
    (cpu, gpu)
}

/// The image gate reads the aggregate mean z of X and Z as well as Y, so a uniform shift
/// of one chromatic component with Y untouched fails the image. Fails when the gate tests the
/// luminance only or ignores the aggregate mean z.
#[test]
fn equal_sample_sets_pass_and_a_shift_in_z_alone_fails_the_aggregate() {
    let (cpu, gpu) = samples(None);
    let same = compute_image_comparison_result(SIDE, SIDE, SAMPLES, SAMPLES, &cpu, &gpu);
    assert!(same.passed());

    // Y is untouched, so Y alone would pass; the Z aggregate must fail the image.
    let (cpu, gpu) = samples(Some((2, 0.05)));
    let shifted = compute_image_comparison_result(SIDE, SIDE, SAMPLES, SAMPLES, &cpu, &gpu);
    assert!(shifted.mean_z > 1.0, "mean z {}", shifted.mean_z);
    assert!(!shifted.passed());

    // The same for X alone.
    let (cpu, gpu) = samples(Some((0, 0.05)));
    let shifted = compute_image_comparison_result(SIDE, SIDE, SAMPLES, SAMPLES, &cpu, &gpu);
    assert!(shifted.mean_z > 1.0, "mean z {}", shifted.mean_z);
    assert!(!shifted.passed());
}

/// A frame whose left half is a constant backdrop counts only its stochastic right
/// half in the mean z bound. A shift of one standard error on the right half gives a mean z of
/// about 0.5, between the bound over every pixel (5 / 8 = 0.625) and the bound over the
/// stochastic half (5 * sqrt(32) / 64 = 0.44): the image fails.
#[test]
fn a_half_constant_frame_fails_the_mean_z_bound_of_its_stochastic_pixels() {
    let pixels = (SIDE * SIDE) as usize;
    let per_pixel = SAMPLES as usize;
    // One standard error of the difference of two sets of the pattern: sqrt(2 * var / n),
    // with the pattern's sample variance 0.01 * 100 / 49.
    let shift = 0.0286_f32;
    let mut cpu = Vec::with_capacity(pixels * per_pixel);
    let mut gpu = Vec::with_capacity(pixels * per_pixel * 3);
    for pixel in 0..pixels {
        let flat = (pixel % SIDE as usize) < (SIDE / 2) as usize;
        for sample in 0..per_pixel {
            let v = if flat { 1.5 } else { pattern(pixel, sample) };
            cpu.push(Vec3::splat(v));
            gpu.extend_from_slice(&[v, if flat { v } else { v + shift }, v]);
        }
    }
    let result = compute_image_comparison_result(SIDE, SIDE, SAMPLES, SAMPLES, &cpu, &gpu);
    assert_eq!(result.stochastic_pixels, pixels / 2);
    let every_pixel_bound = crate::renderer::gpu::z_stats::mean_z_bound(pixels, pixels);
    let stochastic_bound = crate::renderer::gpu::z_stats::mean_z_bound(pixels, pixels / 2);
    assert!(
        result.mean_z > stochastic_bound && result.mean_z <= every_pixel_bound,
        "mean z {} not between {stochastic_bound} and {every_pixel_bound}",
        result.mean_z
    );
    assert!(!result.passed());
}

/// Every component must pass its own mean z bound. Y has the larger `|mean z|` (about
/// 0.55) but all 64 pixels stochastic, so its bound is 0.625 and it passes; X has the smaller
/// `|mean z|` (about 0.5) but only 32 stochastic pixels, so its bound is 0.44 and it fails.
/// Choosing the component by `|mean z|` alone would report Y and pass the frame.
#[test]
fn a_component_with_fewer_stochastic_pixels_fails_its_own_mean_z_bound() {
    let pixels = (SIDE * SIDE) as usize;
    let per_pixel = SAMPLES as usize;
    let one_standard_error = 0.028_571_f32;
    let mut cpu = Vec::with_capacity(pixels * per_pixel);
    let mut gpu = Vec::with_capacity(pixels * per_pixel * 3);
    for pixel in 0..pixels {
        let left = (pixel % SIDE as usize) < (SIDE / 2) as usize;
        for sample in 0..per_pixel {
            let v = pattern(pixel, sample);
            let offset_error = 0.55 * one_standard_error;
            // X and Z are constant on the left half; Y varies everywhere.
            let x = if left { 1.5 } else { v };
            let x_gpu = if left { x } else { x + one_standard_error };
            cpu.push(Vec3::new(x, v, if left { 1.5 } else { v }));
            gpu.extend_from_slice(&[x_gpu, v + offset_error, if left { 1.5 } else { v }]);
        }
    }
    let result = compute_image_comparison_result(SIDE, SIDE, SAMPLES, SAMPLES, &cpu, &gpu);
    let bound = crate::renderer::gpu::z_stats::mean_z_bound;
    let y =
        compute_image_comparison_result_channel(SIDE, SIDE, (SAMPLES, SAMPLES), (&cpu, &gpu), 1);
    assert!(
        y.mean_z.abs() <= bound(pixels, y.stochastic_pixels),
        "Y alone passes"
    );
    let x =
        compute_image_comparison_result_channel(SIDE, SIDE, (SAMPLES, SAMPLES), (&cpu, &gpu), 0);
    assert!(y.mean_z.abs() > x.mean_z.abs(), "Y has the larger |mean z|");
    assert_eq!(x.stochastic_pixels, pixels / 2);
    assert!(x.mean_z.abs() > bound(pixels, x.stochastic_pixels));
    // X is the reported component, and the frame fails.
    assert_eq!(result.stochastic_pixels, pixels / 2);
    assert!(!result.passed());
}

#[test]
fn a_zero_mean_color_bias_fails_the_per_pixel_rule() {
    // X is high by `delta` on the left half and low by `delta` on the right half: the image
    // mean is zero and Y is untouched, so only the per-pixel statistics of X can fail it.
    let delta = 0.2f32;
    let pixels = (SIDE * SIDE) as usize;
    let per_pixel = SAMPLES as usize;
    let mut cpu = Vec::with_capacity(pixels * per_pixel);
    let mut gpu = Vec::with_capacity(pixels * per_pixel * 3);
    for pixel in 0..pixels {
        let left = (pixel % SIDE as usize) < (SIDE / 2) as usize;
        let shift = if left { delta } else { -delta };
        for sample in 0..per_pixel {
            let v = pattern(pixel, sample);
            cpu.push(Vec3::splat(v));
            gpu.extend_from_slice(&[v + shift, v, v]);
        }
    }
    let result = compute_image_comparison_result(SIDE, SIDE, SAMPLES, SAMPLES, &cpu, &gpu);
    assert!(
        result.over_3_sigma_count > 0,
        "the X failures must be reported: {result:?}"
    );
    assert!(!result.passed(), "{result:?}");
}
