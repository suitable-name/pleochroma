//! Tests of the priors, the basis and the export of the fitted tensors.

use super::*;

#[test]
fn the_smoothness_prior_rows_match_a_numeric_derivative() {
    use super::super::models::{FitModel, PriorContext};
    let config = FitConfig::default();
    let model = SmoothBasisModel::new(1);
    let ones = vec![1.0; BANDS];
    let ctx = PriorContext {
        config: &config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: true,
    };
    let theta = log_linear(0.07, -0.15);
    let mut rows = Vec::new();
    model
        .prior_rows(&theta, &ctx, &mut rows)
        .expect("the default priors can be built");
    for p in [0, BANDS / 2, BANDS - 1] {
        let h = 1e-6;
        let mut up = theta.clone();
        up[p] += h;
        let mut down = theta.clone();
        down[p] -= h;
        let (mut rows_up, mut rows_down) = (Vec::new(), Vec::new());
        model
            .prior_rows(&up, &ctx, &mut rows_up)
            .expect("the default priors can be built");
        model
            .prior_rows(&down, &ctx, &mut rows_down)
            .expect("the default priors can be built");
        for (i, row) in rows.iter().enumerate() {
            let analytic: f64 = row
                .entries
                .iter()
                .filter(|(q, _)| *q == p)
                .map(|(_, d)| *d)
                .sum();
            let numeric = (rows_up[i].value - rows_down[i].value) / (2.0 * h);
            assert!(
                (analytic - numeric).abs() <= 1e-6 + 1e-5 * numeric.abs(),
                "row {i} parameter {p}: {analytic} against {numeric}"
            );
        }
    }
}

#[test]
fn the_fit_basis_has_fourteen_bands_and_the_model_priors_can_be_switched_off() {
    use super::super::models::{FitModel, PriorContext};
    assert_eq!(FIT_BASIS_NM.len(), 14);
    assert_eq!(BANDS, 14);
    assert!((FIT_BASIS_NM[0].0 - 395.0).abs() < 1e-6);
    assert!((FIT_BASIS_NM[1].0 - FIT_BASIS_NM[0].0 - 25.0).abs() < 1e-6);
    let config = FitConfig::default();
    let model = SmoothBasisModel::new(2);
    let ones = vec![1.0; 2 * BANDS];
    let ctx = PriorContext {
        config: &config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: false,
    };
    let mut rows = Vec::new();
    model
        .prior_rows(&model.seed(0), &ctx, &mut rows)
        .expect("without model priors nothing can fail");
    assert!(rows.is_empty(), "the switched-off priors add no row");
}

#[test]
fn the_exported_tensors_of_a_broad_spectrum_stay_within_three_percent() {
    use super::super::models::FitModel;
    use pleochroma::optics::zoning::ZoneAbsorption;
    let model = SmoothBasisModel::new(1);
    let theta: Vec<f64> = FIT_BASIS_NM
        .iter()
        .map(|&(c, _)| {
            (0.2 * (-((f64::from(c) - 560.0) / 80.0).powi(2)).exp())
                .max(1e-6)
                .ln()
        })
        .collect();
    let tensors = model.tensors(&theta);
    assert_eq!(tensors.len(), 1);
    assert!(
        tensors[0].o_ray.len() <= 7,
        "the GPU carries at most eight bands"
    );
    let exported = ZoneAbsorption::per_mm(tensors[0].clone());
    let peak = (400..=700)
        .step_by(5)
        .map(|l| model.alpha(0, f64::from(l), &theta))
        .fold(0.0_f64, f64::max);
    for l in (400..=700).step_by(5) {
        let l = f64::from(l);
        let difference = (model.alpha(0, l, &theta) - exported.alpha(l, None)).abs();
        assert!(
            difference <= 0.03 * peak,
            "{l} nm: {difference} against peak {peak}"
        );
    }
}

#[test]
fn an_unreasonably_long_smoothness_length_is_rejected() {
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    let config = FitConfig {
        smoothness_length_nm: 1.0e9,
        ..quick_config()
    };
    let result = fit_records(
        &records,
        &photos,
        &config,
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(matches!(result.err(), Some(FitError::BadConfig(_))));
}

#[test]
fn the_structured_starts_are_full_parameter_vectors_inside_the_bounds() {
    use super::super::models::FitModel;
    let model = SmoothBasisModel::new(2);
    let seed = model.seed(0);
    let starts = model.structured_starts(&seed);
    assert_eq!(starts.len(), 2);
    let (lo, hi) = model.bounds();
    for start in &starts {
        assert_eq!(start.len(), model.n_params());
        for (i, v) in start.iter().enumerate() {
            assert!(v.is_finite() && *v >= lo[i] && *v <= hi[i], "{i}: {v}");
        }
    }
    // The flat component is removed: a flat spectrum leaves only the floor.
    let flat_removed = &starts[0];
    let largest = flat_removed.iter().map(|v| v.exp()).fold(0.0_f64, f64::max);
    assert!(largest < 0.08, "a flat seed keeps {largest} per mm");
}

#[test]
fn projecting_a_basis_absorption_onto_the_basis_returns_it() {
    let model = SmoothBasisModel::new(2);
    let truth: Vec<f64> = log_linear(0.04, 0.15)
        .into_iter()
        .chain(log_linear(0.1, -0.2))
        .collect();
    let alpha = |zone: usize, lambda: f64| model.alpha(zone, lambda, &truth);
    let (projected, worst) = SmoothBasisModel::project(2, &alpha);
    assert!(worst < 1e-4, "largest misfit {worst} per mm");
    for (a, b) in projected.iter().zip(&truth) {
        assert!((a - b).abs() < 0.05, "{a} against {b}");
    }
}
// ---------------------------------------------------------------------------------------------
// The priors, the basis and the export
// ---------------------------------------------------------------------------------------------

/// The absorption of `(centre nm, FWHM cm^-1, peak per mm)` energy-domain bands.
fn band_alpha(bands: &[(f32, f32, f32)]) -> impl Fn(usize, f64) -> f64 + '_ {
    move |_zone, lambda| {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "wavelength in nm is a few hundred; the band evaluator takes f32"
        )]
        let lambda_nm = lambda as f32;
        bands
            .iter()
            .map(|&(c, w, p)| f64::from(AbsorptionBand::energy(c, w, p).evaluate(lambda_nm)))
            .sum()
    }
}

/// The saturated truth of the validation suite (`tests/zoning_validation/synth.rs`) as
/// `(centre nm, FWHM cm^-1, peak per mm)` energy-domain bands.
const SATURATED: [(f32, f32, f32); 2] = [(545.0, 2600.0, 0.2), (390.0, 3500.0, 0.16)];

/// The prior costs `(smoothness, magnitude)` of one zone at the log-amplitudes `theta`.
fn model_prior_cost(theta: &[f64], config: &FitConfig) -> (f64, f64) {
    use super::super::models::{FitModel, PriorContext, PriorTag};
    let model = SmoothBasisModel::new(1);
    let ones = vec![1.0; theta.len()];
    let ctx = PriorContext {
        config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: true,
    };
    let mut rows = Vec::new();
    model
        .prior_rows(theta, &ctx, &mut rows)
        .expect("the default priors can be built");
    let sum = |tag: PriorTag| -> f64 {
        rows.iter()
            .filter(|r| r.tag == tag)
            .map(|r| 0.5 * r.value * r.value)
            .sum()
    };
    (sum(PriorTag::Smoothness), sum(PriorTag::Magnitude))
}

#[test]
fn the_priors_cost_the_validation_truths_almost_nothing() {
    // The broad and narrow bands of the validation suite (tests/zoning_validation/synth.rs).
    // Each must cost at most twice the band count per zone.
    const PALE: [(f32, f32, f32); 2] = [(545.0, 2600.0, 0.02), (390.0, 3500.0, 0.016)];
    const NARROW_BASE: [(f32, f32, f32); 3] = [
        (580.0, 700.0, 0.04),
        (625.0, 700.0, 0.03),
        (540.0, 700.0, 0.024),
    ];
    const NARROW_CORE: [(f32, f32, f32); 3] = [
        (580.0, 700.0, 0.08),
        (625.0, 700.0, 0.06),
        (540.0, 700.0, 0.048),
    ];
    let config = FitConfig::default();
    for (name, bands) in [
        ("saturated", &SATURATED[..]),
        ("pale", &PALE[..]),
        ("narrow base", &NARROW_BASE[..]),
        ("narrow core", &NARROW_CORE[..]),
    ] {
        let alpha = band_alpha(bands);
        let (theta, _) = SmoothBasisModel::project(1, &alpha);
        let (smooth, magnitude) = model_prior_cost(&theta, &config);
        assert!(
            smooth + magnitude <= 2.0 * BANDS as f64,
            "{name}: smoothness {smooth}, magnitude {magnitude}"
        );
    }
}

#[test]
fn zero_absorption_is_free_and_an_isolated_band_is_cheap() {
    let config = FitConfig::default();
    let empty = vec![-13.8; BANDS];
    let (smooth, magnitude) = model_prior_cost(&empty, &config);
    assert!(smooth + magnitude < 1e-3, "{smooth} + {magnitude}");
    let mut isolated = empty;
    isolated[BANDS / 2] = 0.2_f64.ln();
    let (smooth, magnitude) = model_prior_cost(&isolated, &config);
    assert!(
        smooth + magnitude < 2.0 * BANDS as f64,
        "{smooth} + {magnitude}"
    );
    // L1: 0.2 per mm at the scale 0.05 costs 4.0.
    assert!((magnitude - 4.0).abs() < 0.05, "magnitude {magnitude}");
}

/// A piecewise-linear absorption through `values` at the centres of the fit basis (constant
/// beyond the ends), so the test does not depend on the basis width.
fn through_centres(values: [f64; 14]) -> impl Fn(usize, f64) -> f64 {
    move |_zone, lambda| {
        if lambda <= f64::from(FIT_BASIS_NM[0].0) {
            return values[0];
        }
        for (pair, v) in FIT_BASIS_NM.windows(2).zip(values.windows(2)) {
            let (c0, c1) = (f64::from(pair[0].0), f64::from(pair[1].0));
            if lambda <= c1 {
                return v[0] + (lambda - c0) / (c1 - c0) * (v[1] - v[0]);
            }
        }
        values[values.len() - 1]
    }
}

/// The saturated truth of the validation suite at the centres of the fit basis, per mm, to four
/// decimals: [`SATURATED`] sampled there (the test below checks it).
const TRUTH: [f64; 14] = [
    0.1562, 0.0749, 0.0167, 0.0081, 0.0491, 0.1454, 0.2000, 0.1533, 0.0754, 0.0265, 0.0072, 0.0016,
    0.0003, 0.0001,
];

/// A camera metamer of [`TRUTH`] at the centres of the fit basis, per mm, to four decimals: the
/// same colour to the camera with a red hump of about 0.38 per mm in place of the absorption at
/// 395 to 420 nm. It is a recorded set of numbers with no generating code in this repository; the
/// test below checks the two features that the description names.
const METAMER: [f64; 14] = [
    0.0000, 0.0005, 0.0073, 0.0348, 0.0719, 0.1503, 0.2125, 0.1299, 0.0388, 0.0308, 0.1661, 0.3772,
    0.3794, 0.1847,
];

#[test]
fn the_recorded_truth_and_metamer_are_what_they_are_said_to_be() {
    let truth = band_alpha(&SATURATED);
    for (k, &(centre, _)) in FIT_BASIS_NM.iter().enumerate() {
        let sampled = truth(0, f64::from(centre));
        assert!(
            (sampled - TRUTH[k]).abs() <= 2e-4,
            "band {k} at {centre} nm: the saturated stone gives {sampled}, the record {}",
            TRUTH[k]
        );
    }
    // The metamer has no absorption at the blue end and its red hump is the largest part.
    const {
        assert!(
            METAMER[0] < 1e-3,
            "the blue end of the metamer is not absorbed"
        );
    }
    let hump = METAMER[10..13].iter().copied().fold(0.0_f64, f64::max);
    assert!(
        (0.37..=0.39).contains(&hump),
        "the red hump is {hump} per mm"
    );
}

#[test]
fn the_priors_prefer_the_truth_to_its_camera_metamer() {
    // The saturated truth of the validation suite and a camera metamer of it (see `METAMER`).
    // Both are projected onto the basis, so the figure does not depend on its width.
    let config = FitConfig::default();
    let cost = |values: [f64; 14]| -> f64 {
        let alpha = through_centres(values);
        let (theta, _) = SmoothBasisModel::project(1, &alpha);
        let (smooth, magnitude) = model_prior_cost(&theta, &config);
        smooth + magnitude
    };
    let (truth, metamer) = (cost(TRUTH), cost(METAMER));
    assert!(
        metamer - truth >= 10.0,
        "the metamer costs {metamer}, the truth {truth}: the priors do not separate them"
    );
}
