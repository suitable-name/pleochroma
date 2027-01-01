//! Tests of the illuminant spectrum handling of `body_color`: validation and scale
//! independence (K01a), and the one-per-batch swatch tables.

use super::{weights::VISIBLE_SAMPLES, *};

fn ramp(lambda: f64) -> f64 {
    (lambda - 380.0) / 400.0
}

fn d65(lambda: f64) -> f64 {
    Illuminant::D65.spectral_power(lambda)
}

/// The color of a lamp does not depend on the scale of its spectrum. An SPD scaled by
/// 2^k, k from -1000 to 1000, gives the unscaled XYZ (an unscaled sum would overflow the white).
#[test]
fn illuminant_scale_does_not_change_the_color() {
    let base = try_body_color_from_spectra(ramp, d65, None).expect("D65 is valid");
    for k in (-1000..=1000).step_by(50) {
        let factor = 2.0_f64.powi(k);
        let scaled = try_body_color_from_spectra(ramp, |l| d65(l) * factor, None)
            .unwrap_or_else(|e| panic!("2^{k} times D65 must be valid: {e}"));
        for axis in 0..3 {
            assert!(
                (scaled.xyz[axis] - base.xyz[axis]).abs() <= 1e-12,
                "k = {k}, axis {axis}: {} against {}",
                scaled.xyz[axis],
                base.xyz[axis]
            );
        }
    }
    let huge = try_body_color_from_spectra(ramp, |l| d65(l) * 1e305, None).expect("valid");
    assert!(huge.xyz.iter().all(|v| v.is_finite()));
    assert!((huge.xyz[1] - base.xyz[1]).abs() <= 1e-12);
}

/// An illuminant spectral power function under test.
type SpectrumFn = fn(f64) -> f64;

/// A NaN, infinite or negative sample is diagnosed, and the infallible entry shows it as
/// a NaN color, not as the black of an unlit lamp.
#[test]
fn invalid_illuminant_samples_are_diagnosed_not_unlit() {
    let cases: [(&str, SpectrumFn); 3] = [
        ("inf", |_| f64::INFINITY),
        ("nan", |_| f64::NAN),
        ("negative", |_| -1.0),
    ];
    for (name, spd) in cases {
        let err = try_body_color_from_spectra(ramp, spd, None)
            .expect_err("an invalid spectrum must be an error");
        assert_eq!(err.lambda_nm, 380.0, "{name}");
        let shown = body_color_from_spectra(ramp, spd, None);
        assert!(shown.xyz.iter().all(|v| v.is_nan()), "{name}: {shown:?}");
        assert_ne!(shown, unlit_body_color(), "{name}");
    }
}

/// A Planckian lamp whose temperature is not finite and positive is refused by the
/// fallible entries, and the infallible ones show a NaN color (never black or a normal one).
#[test]
fn invalid_planckian_temperature_is_refused_and_shown_as_nan() {
    let tensor = crate::optics::absorption::AbsorptionTensor::isotropic(Vec::new());
    for temperature in [f32::NAN, f32::INFINITY, 0.0, -300.0] {
        let ill = Illuminant::Planckian(temperature);
        assert!(matches!(
            try_body_colors(&tensor, 1.0, ill),
            Err(InvalidIlluminant::Temperature(_))
        ));
        assert!(matches!(
            try_body_color(|_| 0.0, 1.0, ill),
            Err(InvalidIlluminant::Temperature(_))
        ));
        let colors = body_colors(&tensor, 1.0, ill);
        assert!(
            colors.unpolarised.lab.iter().all(|v| v.is_nan()),
            "{temperature}"
        );
        assert!(body_color(|_| 0.0, 1.0, ill).xyz.iter().all(|v| v.is_nan()));
    }
    let sound = Illuminant::Planckian(3200.0);
    assert_eq!(
        try_body_colors(&tensor, 1.0, sound).expect("3200 K is valid"),
        body_colors(&tensor, 1.0, sound)
    );
    assert!(try_body_color(|_| 0.0, 1.0, sound).is_ok());
}

/// An all-zero spectrum is a lamp that emits nothing, still the unlit black.
#[test]
fn all_zero_illuminant_stays_unlit() {
    let color = try_body_color_from_spectra(ramp, |_| 0.0, None).expect("valid");
    assert_eq!(color, unlit_body_color());
}

/// The swatches of a batch build the band sums and the illuminant weights once, however
/// many paths there are, and each swatch equals a fresh `body_color` of that path.
#[test]
fn swatch_batch_builds_its_tables_once() {
    let amplitudes = [0.0, 0.0, 0.0, 0.0, 0.1, 0.3, 0.2];
    let few = [3.0];
    let many: Vec<f64> = (1..=40).map(|i| f64::from(i) * 0.5).collect();
    let counted = |paths: &[f64]| work::measure(|| body_color_swatches(&amplitudes, paths));
    let (_, few_counts) = counted(&few);
    let (swatches, many_counts) = counted(&many);
    for (counts, paths) in [(few_counts, few.len()), (many_counts, many.len())] {
        assert_eq!(
            (counts.band_sums, counts.illuminant_weights),
            (VISIBLE_SAMPLES, 1)
        );
        assert_eq!(counts.exponentials, VISIBLE_SAMPLES * paths);
    }

    let bands = crate::optics::absorption::body_color_bands(amplitudes);
    let alpha = |lambda: f64| -> f64 {
        f64::from(
            bands
                .iter()
                .map(|b| b.evaluate(f64_to_f32(lambda)))
                .sum::<f32>(),
        )
    };
    for (swatch, &path) in swatches.iter().zip(&many) {
        let fresh = body_color(alpha, path, Illuminant::D65);
        assert_eq!(
            *swatch,
            fresh.srgb.map(|v| f32::from(v) / 255.0),
            "path {path}"
        );
    }
}
