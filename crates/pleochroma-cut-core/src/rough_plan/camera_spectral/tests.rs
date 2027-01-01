//! Tests for the camera spectral module.

use pleochroma::color::{cie1931::cie_1931_cmf, led::LedKind};

use super::{
    fallback::{SRGB_TO_XYZ, bradford_d50_to_d65, mul_vec3},
    linalg::{cholesky, cholesky_solve, nnls_normal},
    response::trapezoid_weight,
    *,
};
use crate::rough_plan::colour_fit::test_rng::Noise;

fn gauss(lambda: f64, centre: f64, sigma: f64) -> f64 {
    (-0.5 * ((lambda - centre) / sigma).powi(2)).exp()
}

/// A smooth, positive "Gaussian-sum" camera: broad channels with a little cross talk.
fn true_response() -> CameraResponse {
    let s: [[f64; GRID_LEN]; 3] = [
        std::array::from_fn(|i| {
            let l = grid_wavelength_nm(i);
            0.10f64.mul_add(gauss(l, 450.0, 35.0), gauss(l, 600.0, 40.0))
        }),
        std::array::from_fn(|i| {
            let l = grid_wavelength_nm(i);
            0.05f64.mul_add(gauss(l, 620.0, 30.0), gauss(l, 540.0, 38.0))
        }),
        std::array::from_fn(|i| {
            let l = grid_wavelength_nm(i);
            0.06f64.mul_add(gauss(l, 600.0, 40.0), gauss(l, 455.0, 38.0))
        }),
    ];
    CameraResponse::from_grid(s, ResponseTier::Measured).unwrap()
}

fn led_spd(kind: LedKind) -> [f64; GRID_LEN] {
    *BacklightSpectrum::from_led(kind).spd()
}

fn make_filters(
    truth: &CameraResponse,
    backlight: &[f64; GRID_LEN],
    centres: &[f64],
    mut noise: Option<(Noise, f64)>,
) -> Vec<ReferenceFilter> {
    let white = truth.camera_rgb_grid(backlight);
    centres
        .iter()
        .enumerate()
        .map(|(k, &centre)| {
            let mut t = [0.0; GRID_LEN];
            let mut lit = [0.0; GRID_LEN];
            for i in 0..GRID_LEN {
                t[i] = 0.96f64.mul_add(gauss(grid_wavelength_nm(i), centre, 15.0), 0.02);
                lit[i] = t[i] * backlight[i];
            }
            let through = truth.camera_rgb_grid(&lit);
            let mut rgb = [0.0; 3];
            for c in 0..3 {
                rgb[c] = through[c] / white[c];
                if let Some((generator, sigma)) = noise.as_mut() {
                    rgb[c] = f64::mul_add(*sigma, generator.gauss(), rgb[c]);
                }
            }
            ReferenceFilter::new(&format!("filter {k}"), t, rgb).unwrap()
        })
        .collect()
}

/// RMS over 400 to 700 nm of `(estimate - truth_normalised) / peak(truth_normalised)`, where
/// the truth is scaled to the calibration's normalisation (backlight-weighted mean 1).
fn recovery_rms(
    estimate: &CameraResponse,
    truth: &CameraResponse,
    backlight: &[f64; GRID_LEN],
) -> f64 {
    let omega = backlight_weights(backlight).unwrap();
    let mut sum = 0.0;
    let mut count = 0.0;
    for c in 0..3 {
        let scale: f64 = (0..GRID_LEN)
            .map(|i| omega[i] * truth.sensitivity()[c][i])
            .sum();
        let peak = truth.sensitivity()[c]
            .iter()
            .fold(0.0_f64, |m, v| m.max(*v))
            / scale;
        for i in 0..GRID_LEN {
            let l = grid_wavelength_nm(i);
            if (400.0..=700.0).contains(&l) {
                let expected = truth.sensitivity()[c][i] / scale;
                sum += ((estimate.sensitivity()[c][i] - expected) / peak).powi(2);
                count += 1.0;
            }
        }
    }
    (sum / count).sqrt()
}

const CENTRES_8: [f64; 8] = [400.0, 440.0, 480.0, 520.0, 560.0, 600.0, 640.0, 680.0];
const CENTRES_6: [f64; 6] = [420.0, 472.0, 524.0, 576.0, 628.0, 680.0];

// ---------------------------------------------------------------- tier 1 and the grid

#[test]
fn grid_wavelengths_span_380_to_780() {
    assert_eq!(grid_wavelength_nm(0), 380.0);
    assert_eq!(grid_wavelength_nm(GRID_LEN - 1), 780.0);
}

#[test]
fn csv_is_resampled_linearly_onto_the_grid() {
    let csv = "wavelength,r,g,b\n400,0,1,2\n500,1,2,3\n600,2,3,4\n700,3,4,5\n";
    let response = CameraResponse::from_csv(csv).unwrap();
    assert_eq!(response.tier(), ResponseTier::Measured);
    let at = |nm: f64| pleochroma::cast::f64_to_usize((nm - 380.0) / 5.0);
    // r(450) is halfway between r(400)=0 and r(500)=1.
    assert!((response.sensitivity()[0][at(450.0)] - 0.5).abs() < 1e-12);
    assert!((response.sensitivity()[1][at(650.0)] - 3.5).abs() < 1e-12);
    assert!((response.sensitivity()[2][at(700.0)] - 5.0).abs() < 1e-12);
    // Outside the source range: zero.
    assert_eq!(response.sensitivity()[0][at(385.0)], 0.0);
    assert_eq!(response.sensitivity()[0][at(750.0)], 0.0);
}

#[test]
fn csv_accepts_comments_blank_lines_and_other_delimiters() {
    let csv = "# camera\n\n380;0.1;0.2;0.3\n780\t0.5\t0.6\t0.7\n";
    let response = CameraResponse::from_csv(csv).unwrap();
    assert!((response.sensitivity()[0][0] - 0.1).abs() < 1e-12);
    assert!((response.sensitivity()[2][GRID_LEN - 1] - 0.7).abs() < 1e-12);
    // Linear in between: r(580) is halfway.
    assert!((response.sensitivity()[0][40] - 0.3).abs() < 1e-12);
}

/// A semicolon file with decimal commas (what a German-locale spreadsheet writes) is read
/// with the commas as decimal separators, and a row of the wrong width is an error.
#[test]
fn csv_reads_decimal_commas_and_refuses_rows_of_the_wrong_width() {
    let csv = "380;12,5;30,1;25,7\n390;13,5;31,1;26,7\n";
    let response = CameraResponse::from_csv(csv).unwrap();
    assert!((response.sensitivity()[0][0] - 12.5).abs() < 1e-12);
    assert!((response.sensitivity()[1][0] - 30.1).abs() < 1e-12);
    assert!((response.sensitivity()[2][0] - 25.7).abs() < 1e-12);
    // A backlight and a filter row keep their whole number.
    let backlight = BacklightSpectrum::from_csv("380;1234,5\n780;617,25\n").unwrap();
    assert!((backlight.spd()[0] - 1.0).abs() < 1e-12);
    assert!((backlight.spd()[GRID_LEN - 1] - 0.5).abs() < 1e-12);
    let (filter, _) =
        ReferenceFilter::from_csv_checked("f", "380;0,85\n780;0,85\n", [0.5; 3]).unwrap();
    assert!((filter.transmission[10] - 0.85).abs() < 1e-12);
    // Commas as delimiters with a surplus or missing field: an error, not shifted columns.
    assert!(matches!(
        CameraResponse::from_csv("380,12,5,30,1\n390,13,5,31,1\n"),
        Err(SpectralError::Parse { line: 1, .. })
    ));
    assert!(matches!(
        CameraResponse::from_csv("380,1,2,3\n390,1,2\n"),
        Err(SpectralError::Parse { line: 2, .. })
    ));
}

/// A byte order mark is skipped, a header is a line that does not start like a number,
/// and a damaged first data row is an error instead of a silent header.
#[test]
fn csv_skips_a_byte_order_mark_and_does_not_take_a_damaged_first_row_for_a_header() {
    let with_mark = "\u{feff}380,1,2,3\n780,4,5,6\n";
    let response = CameraResponse::from_csv(with_mark).unwrap();
    assert!((response.sensitivity()[0][0] - 1.0).abs() < 1e-12);
    assert!(matches!(
        CameraResponse::from_csv("380,1,x,3\n780,4,5,6\n"),
        Err(SpectralError::Parse { line: 1, .. })
    ));
    assert!(CameraResponse::from_csv("nm,r,g,b\n380,1,2,3\n780,4,5,6\n").is_ok());
}

/// A filter measured from 400 to 700 nm is not opaque outside that range, and the caller
/// is told the file did not cover the grid; a table finer than the grid is averaged over each
/// cell.
#[test]
fn csv_holds_filter_ends_and_averages_fine_tables_over_the_grid_cell() {
    let (filter, range) =
        ReferenceFilter::from_csv_checked("f", "400,0.8\n700,0.6\n", [0.5; 3]).unwrap();
    assert_eq!(range, Some([400.0, 700.0]));
    assert!((filter.transmission[0] - 0.8).abs() < 1e-12);
    assert!((filter.transmission[GRID_LEN - 1] - 0.6).abs() < 1e-12);
    let (_, covered) =
        ReferenceFilter::from_csv_checked("f", "380,0.8\n780,0.6\n", [0.5; 3]).unwrap();
    assert_eq!(covered, None);
    // A camera response and a backlight stay zero outside the file's range.
    let csv = "400,1,1,1\n700,1,1,1\n";
    assert_eq!(
        CameraResponse::from_csv(csv).unwrap().sensitivity()[0][0],
        0.0
    );

    // A narrow line at 502 nm on a 1 nm table: point sampling at 500 and 505 nm loses it, the
    // cell mean keeps all of its area (a triangle of base 2 nm and height 5, over 5 nm cells).
    let wavelengths: Vec<f64> = (380..=780).map(f64::from).collect();
    let values: Vec<f64> = wavelengths
        .iter()
        .map(|&w| if (w - 502.0).abs() < 0.5 { 5.0 } else { 0.0 })
        .collect();
    let response = CameraResponse::from_samples(&wavelengths, &values, &values, &values).unwrap();
    let row = &response.sensitivity()[0];
    assert!(row[(500 - 380) / 5] > 0.5, "{}", row[(500 - 380) / 5]);
    let area: f64 = row.iter().map(|v| v * GRID_STEP_NM).sum();
    assert!(
        (area - 5.0).abs() < 1e-9,
        "the area of the line is kept: {area}"
    );
}

#[test]
fn csv_rejects_non_monotone_and_duplicate_wavelengths() {
    let backwards = "400,1,1,1\n500,1,1,1\n450,1,1,1\n";
    assert_eq!(
        CameraResponse::from_csv(backwards),
        Err(SpectralError::NotMonotone { index: 2 })
    );
    let duplicate = "400,1,1,1\n400,1,1,1\n500,1,1,1\n";
    assert_eq!(
        CameraResponse::from_csv(duplicate),
        Err(SpectralError::NotMonotone { index: 1 })
    );
}

#[test]
fn csv_rejects_large_negatives_and_clamps_tiny_ones() {
    let bad = "400,1,1,1\n500,1,-0.01,1\n";
    assert!(matches!(
        CameraResponse::from_csv(bad),
        Err(SpectralError::NegativeValue { index: 1, .. })
    ));
    let tiny = "400,0,0,0\n500,-0.0005,1,1\n";
    let response = CameraResponse::from_csv(tiny).unwrap();
    assert!(response.sensitivity()[0].iter().all(|v| *v >= 0.0));
    assert_eq!(response.sensitivity()[0][(500 - 380) / 5], 0.0);
}

#[test]
fn csv_rejects_bad_lines_and_short_input() {
    assert!(matches!(
        CameraResponse::from_csv("400,1,1,1\n500,abc,1,1\n"),
        Err(SpectralError::Parse { line: 2, .. })
    ));
    assert!(matches!(
        CameraResponse::from_csv("400,1,1,1\n"),
        Err(SpectralError::TooFewRows { found: 1 })
    ));
    assert_eq!(
        CameraResponse::from_csv("100,1,1,1\n200,1,1,1\n"),
        Err(SpectralError::NoOverlap)
    );
}

#[test]
fn camera_rgb_is_a_trapezoid_integral() {
    let mut s = [[0.0; GRID_LEN]; 3];
    s[0] = [1.0; GRID_LEN];
    s[1] = [2.0; GRID_LEN];
    let response = CameraResponse::from_grid(s, ResponseTier::Measured).unwrap();
    let rgb = response.camera_rgb(&|_| 1.0);
    assert!((rgb[0] - 400.0).abs() < 1e-9);
    assert!((rgb[1] - 800.0).abs() < 1e-9);
    assert_eq!(rgb[2], 0.0);
    // Linear spectrum: the trapezoid rule is exact. Integral of (l - 380) over 380..780 = 80000.
    let ramp = response.camera_rgb(&|l| l - 380.0);
    assert!((ramp[0] - 80_000.0).abs() < 1e-6);
    let sampled: [f64; GRID_LEN] = core::array::from_fn(|i| grid_wavelength_nm(i) - 380.0);
    assert_eq!(response.camera_rgb_grid(&sampled), ramp);
}

#[test]
fn from_grid_rejects_non_finite() {
    let mut s = [[0.0; GRID_LEN]; 3];
    s[1][3] = f64::NAN;
    assert!(CameraResponse::from_grid(s, ResponseTier::Measured).is_err());
}

// ---------------------------------------------------------------- linear algebra

#[test]
fn cholesky_solves_a_small_system() {
    // [[4, 2], [2, 3]] x = [6, 5] -> x = [1, 1].
    let a = [4.0, 2.0, 2.0, 3.0];
    let l = cholesky(&a, 2).unwrap();
    let x = cholesky_solve(&l, 2, &[6.0, 5.0]);
    assert!((x[0] - 1.0).abs() < 1e-12 && (x[1] - 1.0).abs() < 1e-12);
    assert!(cholesky(&[1.0, 2.0, 2.0, 1.0], 2).is_none());
}

#[test]
fn nnls_clamps_negative_components_and_matches_the_unconstrained_optimum_otherwise() {
    // H = I, g = (1, -1): unconstrained optimum (1, -1), constrained (1, 0).
    let s = nnls_normal(&[1.0, 0.0, 0.0, 1.0], &[1.0, -1.0], 2);
    assert!((s[0] - 1.0).abs() < 1e-12);
    assert_eq!(s[1], 0.0);
    // Coupled: H = [[2, 1], [1, 2]], g = (3, 3): optimum (1, 1), both positive.
    let s = nnls_normal(&[2.0, 1.0, 1.0, 2.0], &[3.0, 3.0], 2);
    assert!((s[0] - 1.0).abs() < 1e-10 && (s[1] - 1.0).abs() < 1e-10);
    // Coupled with a binding bound: H = [[2, 1], [1, 2]], g = (3, -1). Unconstrained
    // (7/3, -5/3) is infeasible; with s1 = 0 the optimum is s0 = 3/2.
    let s = nnls_normal(&[2.0, 1.0, 1.0, 2.0], &[3.0, -1.0], 2);
    assert!((s[0] - 1.5).abs() < 1e-10);
    assert_eq!(s[1], 0.0);
}

// ---------------------------------------------------------------- tier 2

#[test]
fn eight_filters_recover_a_gaussian_sum_response_within_3_percent() {
    let truth = true_response();
    let backlight = led_spd(LedKind::B3);
    let filters = make_filters(&truth, &backlight, &CENTRES_8, None);
    let (response, report) = calibrate_from_filters(&filters, &backlight).unwrap();
    assert_eq!(response.tier(), ResponseTier::FilterCalibrated);
    assert!(response.sensitivity().iter().flatten().all(|v| *v >= 0.0));
    let rms = recovery_rms(&response, &truth, &backlight);
    assert!(rms < 0.03, "recovery RMS {rms}, report {report:?}");
    // The fit reproduces the measured transmittances.
    let white = response.camera_rgb_grid(&backlight);
    for filter in &filters {
        let lit: [f64; GRID_LEN] = core::array::from_fn(|i| filter.transmission[i] * backlight[i]);
        let through = response.camera_rgb_grid(&lit);
        for c in 0..3 {
            assert!((through[c] / white[c] - filter.measured_rgb[c]).abs() < 5e-3);
        }
    }
}

/// Six filters recover the response to a bound that is tight enough to bite.
#[test]
fn six_filters_give_a_degraded_but_bounded_recovery() {
    let truth = true_response();
    let backlight = led_spd(LedKind::B3);
    let filters = make_filters(&truth, &backlight, &CENTRES_6, None);
    let (response, _) = calibrate_from_filters(&filters, &backlight).unwrap();
    let rms = recovery_rms(&response, &truth, &backlight);
    // Six filters leave the 380 to 780 nm fit short of equations, so the recovery is worse than
    // with eight (3 percent) but still of the right shape: a response of another shape misses by
    // far more than this share of the peak. The fit is noise-free and deterministic; it measured
    // 0.038, and the bound is about 1.5 times that (the noisy eight-filter fit
    // measured 0.063, so the bound also tells six clean filters from eight noisy ones).
    assert!(rms.is_finite() && rms < 0.06, "recovery RMS {rms}");
}

#[test]
fn noisy_measurements_still_give_a_bounded_recovery_with_a_fixed_seed() {
    let truth = true_response();
    let backlight = led_spd(LedKind::B3);
    let filters = make_filters(
        &truth,
        &backlight,
        &CENTRES_8,
        Some((Noise(0x5EED_CAFE), 0.002)),
    );
    let (response, report) = calibrate_from_filters(&filters, &backlight).unwrap();
    let rms = recovery_rms(&response, &truth, &backlight);
    assert!(rms < 0.12, "recovery RMS {rms}, report {report:?}");
    // Deterministic: a second run is bit-identical.
    let (again, report_again) = calibrate_from_filters(&filters, &backlight).unwrap();
    assert_eq!(again, response);
    assert_eq!(report_again, report);
}

/// `MIN_EFFECTIVE_DOF` sits between the two cases it separates. Copies of one
/// filter span two directions with the white row, so their hat trace cannot reach 2 and the
/// calibration refuses them naming the floor; the six-filter, eight-filter and noisy reference
/// sets (the sets of the recovery tests above) all report degrees of freedom at or above it.
#[test]
fn the_effective_dof_floor_refuses_copies_of_one_filter_and_passes_the_reference_sets() {
    let truth = true_response();
    let backlight = led_spd(LedKind::B3);
    let noisy = make_filters(
        &truth,
        &backlight,
        &CENTRES_8,
        Some((Noise(0x5EED_CAFE), 0.002)),
    );
    let sets = [
        make_filters(&truth, &backlight, &CENTRES_6, None),
        make_filters(&truth, &backlight, &CENTRES_8, None),
        noisy,
    ];
    for filters in &sets {
        let (_, report) = calibrate_from_filters(filters, &backlight)
            .expect("independent filters pass the degrees-of-freedom floor");
        assert!(
            report.effective_dof >= MIN_EFFECTIVE_DOF,
            "{} filters: {} degrees of freedom",
            filters.len(),
            report.effective_dof
        );
    }
    let copies = make_filters(&truth, &backlight, &[520.0; 6], None);
    match calibrate_from_filters(&copies, &backlight) {
        Err(SpectralError::DegenerateFilters {
            effective_dof,
            required,
        }) => {
            assert_eq!(required, MIN_EFFECTIVE_DOF);
            assert!(effective_dof < 2.0 + 1e-9, "{effective_dof}");
        }
        other => panic!("copies of one filter must be refused as degenerate: {other:?}"),
    }
}

/// The residual the report states is the one of the measured ratios (the filter's camera
/// RGB over the empty backlight's), recomputed here from the returned response alone, for the
/// whole fit and per channel; a residual of some other quantity (the unscaled responses, the
/// squares) does not match.
#[test]
fn the_reported_residual_is_the_rms_of_the_measured_ratios() {
    let truth = true_response();
    let backlight = led_spd(LedKind::B3);
    let filters = make_filters(
        &truth,
        &backlight,
        &CENTRES_8,
        Some((Noise(0x0123_4567), 0.01)),
    );
    let (response, report) = calibrate_from_filters(&filters, &backlight).unwrap();
    let white = response.camera_rgb_grid(&backlight);
    let mut squares = [0.0_f64; 3];
    for filter in &filters {
        let lit: [f64; GRID_LEN] = std::array::from_fn(|i| filter.transmission[i] * backlight[i]);
        let through = response.camera_rgb_grid(&lit);
        for c in 0..3 {
            let miss = through[c] / white[c] - filter.measured_rgb[c];
            squares[c] = miss.mul_add(miss, squares[c]);
        }
    }
    let count = filters.len() as f64;
    let overall = (squares.iter().sum::<f64>() / (3.0 * count)).sqrt();
    assert!(overall > 1e-4, "the noise leaves a residual: {overall}");
    assert!(
        (report.residual_rms - overall).abs() < 1e-8,
        "reported {}, recomputed {overall}",
        report.residual_rms
    );
    for c in 0..3 {
        let channel = (squares[c] / count).sqrt();
        assert!(
            (report.channel_residual_rms[c] - channel).abs() < 1e-8,
            "channel {c}: reported {}, recomputed {channel}",
            report.channel_residual_rms[c]
        );
    }
}

#[test]
fn calibration_report_is_sane() {
    let truth = true_response();
    let backlight = led_spd(LedKind::B3);
    let filters = make_filters(&truth, &backlight, &CENTRES_8, None);
    let (_, report) = calibrate_from_filters(&filters, &backlight).unwrap();
    assert_eq!(report.filter_count, 8);
    assert!(report.lambda_index < LAMBDA_GRID_LEN);
    assert_eq!(report.lambda, report.lambda_grid[report.lambda_index]);
    assert!(report.lambda_grid.windows(2).all(|w| w[1] > w[0]));
    assert!(report.gcv[report.lambda_index].is_finite());
    assert!(report.residual_rms < 5e-3, "{report:?}");
    assert!(report.condition_estimate.is_finite() && report.condition_estimate > 1.0);
    assert!(report.effective_dof > 0.0 && report.effective_dof <= 9.0 + 1e-6);
}

/// The white row is met exactly (the response is rescaled after the solve), and copies of
/// one filter do not pass for independent ones.
#[test]
fn calibration_normalises_the_white_row_and_refuses_copies_of_one_filter() {
    let truth = true_response();
    let backlight = led_spd(LedKind::B3);
    let filters = make_filters(&truth, &backlight, &CENTRES_8, None);
    let (response, _) = calibrate_from_filters(&filters, &backlight).unwrap();
    let omega = backlight_weights(&backlight).unwrap();
    for channel in response.sensitivity() {
        let white: f64 = (0..GRID_LEN).map(|i| omega[i] * channel[i]).sum();
        assert!((white - 1.0).abs() < 1e-9, "white row {white}");
    }

    let copies = make_filters(&truth, &backlight, &[520.0; 6], None);
    assert!(matches!(
        calibrate_from_filters(&copies, &backlight),
        Err(SpectralError::DegenerateFilters { .. })
    ));
}

/// The matrix the fallback inverts is the sRGB-to-XYZ matrix: its rows sum to the D65 white
/// point (white maps to white) and its middle row is the Rec. 709 luminance. Both are facts of
/// the standard, not of this code.
#[test]
fn the_fallback_matrix_maps_srgb_white_to_the_d65_white_and_has_the_rec709_luminance_row() {
    for (row, want) in SRGB_TO_XYZ.iter().zip([0.950_47, 1.0, 1.088_83]) {
        assert!((row.iter().sum::<f64>() - want).abs() < 1e-3, "{row:?}");
    }
    for (got, want) in SRGB_TO_XYZ[1].iter().zip([0.2126, 0.7152, 0.0722]) {
        assert!((got - want).abs() < 2e-4, "{:?}", SRGB_TO_XYZ[1]);
    }
}

#[test]
fn calibration_rejects_too_few_filters_and_bad_inputs() {
    let truth = true_response();
    let backlight = led_spd(LedKind::B3);
    let filters = make_filters(&truth, &backlight, &CENTRES_6[..5], None);
    assert_eq!(
        calibrate_from_filters(&filters, &backlight).map(|_| ()),
        Err(SpectralError::TooFewFilters {
            found: 5,
            required: MIN_REFERENCE_FILTERS
        })
    );
    let filters = make_filters(&truth, &backlight, &CENTRES_8, None);
    assert!(calibrate_from_filters(&filters, &[0.0; GRID_LEN]).is_err());
    let mut negative = backlight;
    negative[10] = -0.1;
    assert!(calibrate_from_filters(&filters, &negative).is_err());
    assert!(ReferenceFilter::new("percent", [50.0; GRID_LEN], [0.5; 3]).is_err());
}

#[test]
fn reference_filter_csv_is_resampled() {
    let csv = "wavelength_nm,T\n380,0.0\n780,1.0\n";
    let (filter, _) = ReferenceFilter::from_csv_checked("ramp", csv, [0.5, 0.5, 0.5]).unwrap();
    assert!((filter.transmission[40] - 0.5).abs() < 1e-12);
    assert_eq!(filter.name, "ramp");
}

#[test]
fn backlight_weights_sum_to_one() {
    let weights = backlight_weights(&led_spd(LedKind::B2)).unwrap();
    assert!((weights.iter().sum::<f64>() - 1.0).abs() < 1e-12);
}

// ---------------------------------------------------------------- tier 3

#[test]
fn srgb_fallback_reproduces_xyz_of_any_spectrum() {
    let response = CameraResponse::from_srgb();
    assert_eq!(response.tier(), ResponseTier::MatrixFallback);
    let spectrum = |l: f64| 0.5f64.mul_add((l / 60.0).sin(), 1.0);
    let rgb = response.camera_rgb(&spectrum);
    let xyz_from_matrix = mul_vec3(&SRGB_TO_XYZ, rgb);
    let mut xyz = [0.0; 3];
    for i in 0..GRID_LEN {
        let l = grid_wavelength_nm(i);
        let cmf = cie_1931_cmf(pleochroma::cast::f64_to_f32(l));
        for c in 0..3 {
            xyz[c] = (trapezoid_weight(i) * f64::from(cmf[c])).mul_add(spectrum(l), xyz[c]);
        }
    }
    for c in 0..3 {
        assert!(
            (xyz_from_matrix[c] - xyz[c]).abs() < 1e-9 * xyz[c].abs().max(1.0),
            "channel {c}: {} vs {}",
            xyz_from_matrix[c],
            xyz[c]
        );
    }
}

#[test]
fn d50_forward_matrix_is_adapted_back_before_inversion() {
    let response = CameraResponse::from_camera_to_xyz(SRGB_TO_XYZ, MatrixXyzWhite::D50).unwrap();
    let rgb = response.camera_rgb(&|l| 0.3f64.mul_add((l / 50.0).cos(), 1.0));
    // camera -> M -> XYZ(D50) -> Bradford D50->D65 -> native XYZ.
    let adapted = mul_vec3(&bradford_d50_to_d65().unwrap(), mul_vec3(&SRGB_TO_XYZ, rgb));
    let mut xyz = [0.0; 3];
    for i in 0..GRID_LEN {
        let l = grid_wavelength_nm(i);
        let cmf = cie_1931_cmf(pleochroma::cast::f64_to_f32(l));
        for c in 0..3 {
            xyz[c] = (trapezoid_weight(i) * f64::from(cmf[c]))
                .mul_add(0.3f64.mul_add((l / 50.0).cos(), 1.0), xyz[c]);
        }
    }
    for c in 0..3 {
        assert!((adapted[c] - xyz[c]).abs() < 1e-9 * xyz[c].abs().max(1.0));
    }
}

#[test]
fn bradford_maps_the_d50_white_to_the_d65_white() {
    let adapted = mul_vec3(&bradford_d50_to_d65().unwrap(), [0.964_22, 1.0, 0.825_21]);
    for (got, want) in adapted.iter().zip([0.950_47, 1.0, 1.088_83]) {
        assert!((got - want).abs() < 1e-9, "{adapted:?}");
    }
}

#[test]
fn singular_camera_matrix_is_rejected() {
    let singular = [[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 1.0, 1.0]];
    assert_eq!(
        CameraResponse::from_camera_to_xyz(singular, MatrixXyzWhite::Native),
        Err(SpectralError::Singular)
    );
}

// ---------------------------------------------------------------- backlight

#[test]
fn led_backlight_is_peak_normalised_and_interpolates() {
    let backlight = BacklightSpectrum::from_led(LedKind::B3);
    assert_eq!(backlight.source(), BacklightSource::Led(LedKind::B3));
    assert_eq!(backlight.tilt(), SpectralTilt::IDENTITY);
    let peak = backlight.spd().iter().fold(0.0_f64, |m, v| m.max(*v));
    assert!((peak - 1.0).abs() < 1e-12);
    let mid = backlight.spectral_power(502.5);
    let expected = f64::midpoint(backlight.spd()[24], backlight.spd()[25]);
    assert!((mid - expected).abs() < 1e-12);
    assert_eq!(backlight.spectral_power(379.0), 0.0);
    assert_eq!(backlight.spectral_power(781.0), 0.0);
}

/// A camera channel and a backlight share one grid interpolation, so the same table gives
/// the same value at every wavelength, inside the grid, at its ends and outside it.
#[test]
fn a_response_and_a_backlight_interpolate_one_table_alike() {
    // A table with peak 1 (so the backlight's peak normalisation changes nothing) and a kink.
    let table: [f64; GRID_LEN] = std::array::from_fn(|i| 1.0 - (i % 7) as f64 / 10.0);
    let response = CameraResponse::from_grid([table; 3], ResponseTier::Measured).unwrap();
    let backlight = BacklightSpectrum::from_grid(&table).unwrap();
    for lambda in [
        379.0, 380.0, 382.5, 402.4, 502.5, 633.3, 777.7, 780.0, 781.0, 1000.0,
    ] {
        let from_response = response.sensitivity_at(1, lambda);
        assert_eq!(
            from_response.to_bits(),
            backlight.spectral_power(lambda).to_bits(),
            "{lambda} nm"
        );
    }
    assert_eq!(response.sensitivity_at(0, 379.0), 0.0);
}

/// Every bundled LED table is a valid spectrum: `from_led` has nothing to refuse, and it gives the
/// same spectrum as the validating constructor of a measured one.
#[test]
fn every_bundled_led_table_is_a_valid_peak_normalised_spectrum() {
    for kind in LedKind::ALL {
        let led = BacklightSpectrum::from_led(kind);
        let checked = BacklightSpectrum::from_grid(kind.samples())
            .unwrap_or_else(|e| panic!("{} is not a valid spectrum: {e:?}", kind.name()));
        assert_eq!(led.spd(), checked.spd(), "{}", kind.name());
        assert_eq!(led.source(), BacklightSource::Led(kind));
    }
}

/// A tilt that is not finite, or that overflows the spectrum, is refused.
#[test]
fn a_tilt_that_is_not_finite_is_refused() {
    let base = BacklightSpectrum::from_led(LedKind::B3);
    for slope in [f64::NAN, f64::INFINITY, 1e6] {
        assert!(
            base.with_tilt(SpectralTilt {
                slope,
                curvature: 0.0,
            })
            .is_err(),
            "slope {slope}"
        );
    }
}

#[test]
fn measured_backlight_csv_is_imported_and_validated() {
    let csv = "nm,power\n380,2\n580,4\n780,2\n";
    let backlight = BacklightSpectrum::from_csv(csv).unwrap();
    assert_eq!(backlight.source(), BacklightSource::Measured);
    assert!((backlight.spd()[40] - 1.0).abs() < 1e-12);
    assert!((backlight.spd()[0] - 0.5).abs() < 1e-12);
    assert!(BacklightSpectrum::from_csv("380,0\n780,0\n").is_err());
}

#[test]
fn the_correct_led_kind_is_picked_from_synthetic_data() {
    let response = true_response();
    for kind in LedKind::ALL {
        let white = response.camera_rgb_grid(&led_spd(kind));
        // Any overall exposure scale.
        let scaled = [white[0] * 0.37, white[1] * 0.37, white[2] * 0.37];
        let fit = BacklightSpectrum::closest_to_white_frame(scaled, &response).unwrap();
        assert_eq!(fit.kind, kind, "wrong kind for {}", kind.name());
        assert!(fit.chromaticity_distance < 1e-12);
        assert!(fit.tilt.slope.abs() < 1e-4 && fit.tilt.curvature.abs() < 1e-4);
    }
}

#[test]
fn a_mild_tilt_does_not_change_the_picked_kind() {
    let response = true_response();
    let tilt = SpectralTilt {
        slope: 0.03,
        curvature: -0.01,
    };
    let tilted = BacklightSpectrum::from_led(LedKind::B4)
        .with_tilt(tilt)
        .unwrap();
    let white = tilted.camera_rgb(&response);
    let fit = BacklightSpectrum::closest_to_white_frame(white, &response).unwrap();
    assert_eq!(fit.kind, LedKind::B4);
    assert!((fit.tilt.slope - 0.03).abs() < 1e-4);
    assert!((fit.tilt.curvature + 0.01).abs() < 1e-4);
}

#[test]
fn the_tilt_fit_recovers_a_known_tilt() {
    let response = true_response();
    let base = BacklightSpectrum::from_led(LedKind::B3);
    let truth = SpectralTilt {
        slope: 0.4,
        curvature: -0.2,
    };
    let white = base.with_tilt(truth).unwrap().camera_rgb(&response);
    let (found, residual) = fit_white_point_tilt(&base, &response, white).unwrap();
    assert!(residual < 1e-9, "residual {residual}");
    assert!((found.slope - truth.slope).abs() < 1e-5, "{found:?}");
    assert!(
        (found.curvature - truth.curvature).abs() < 1e-5,
        "{found:?}"
    );
}

#[test]
fn the_white_frame_fit_matches_the_measured_chromaticity() {
    let response = true_response();
    let white = BacklightSpectrum::from_led(LedKind::B2)
        .with_tilt(SpectralTilt {
            slope: 0.25,
            curvature: -0.10,
        })
        .unwrap()
        .camera_rgb(&response);
    let fit = BacklightSpectrum::closest_to_white_frame(white, &response).unwrap();
    let predicted = fit.backlight.camera_rgb(&response);
    assert!((predicted[0] / predicted[1] - white[0] / white[1]).abs() < 1e-6);
    assert!((predicted[2] / predicted[1] - white[2] / white[1]).abs() < 1e-6);
    assert!(fit.residual < 1e-6);
}

#[test]
fn white_frame_rgb_must_be_positive() {
    let response = true_response();
    assert!(BacklightSpectrum::closest_to_white_frame([1.0, 0.0, 1.0], &response).is_err());
    assert!(BacklightSpectrum::closest_to_white_frame([1.0, f64::NAN, 1.0], &response).is_err());
}

#[test]
fn tilt_factor_has_the_documented_form() {
    assert_eq!(SpectralTilt::IDENTITY.factor(500.0), 1.0);
    let tilt = SpectralTilt {
        slope: 0.5,
        curvature: 0.0,
    };
    // u = (780 - 580) / 200 = 1.
    assert!((tilt.factor(780.0) - 0.5_f64.exp()).abs() < 1e-12);
    let combined = tilt.then(SpectralTilt {
        slope: 0.1,
        curvature: 0.2,
    });
    assert!((combined.slope - 0.6).abs() < 1e-15 && (combined.curvature - 0.2).abs() < 1e-15);
}
