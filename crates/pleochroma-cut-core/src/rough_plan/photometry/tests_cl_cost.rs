//! Photometry tests of the alpha photo features' statistics and cost: the variance of a
//! demosaiced stone on the working grid, the curve evaluations of an 8-bit transmittance
//! and the mean frames of a view calibration.

use pleochroma::cast::{f64_to_f32, f64_to_usize};

use super::{
    COMPRESSION_SIGMA_ENCODED, CalibrationFrames, LinearImage, NoiseModel, PixelMask,
    ResampleOptions, SourceKind, TransmittanceImage, TransmittanceOptions, ViewCalibration,
    WorkingGrid,
    calibrate::mean_frame_builds,
    demosaic_bilinear, encoding_variance_with, from_srgb8, linear_to_srgb,
    srgb::{block_dc_variance, curve_evaluations},
    srgb_to_linear,
    tests::{Lcg, image_from, to_f32},
};
use crate::rough_plan::colour_fit::forward::WhiteFrame;

const NOISE: NoiseModel = NoiseModel {
    a: [1e-6; 3],
    b: [1e-5; 3],
};

/// The variance a demosaiced stone reports on the working grid is the variance of the
/// working pixels. The pixels carry the demosaic correlation (every sensor sample enters the
/// bilinear kernel with a total weight of 4), so an area mean of 8 by 8 pixels has about 7 (red,
/// blue) or 3 (green) times the variance that independent pixels give; the per-pixel variance the
/// noise estimator sees cannot show it. The check runs the whole step: noise of independent
/// sensor samples, the demosaic, the per-pixel variance as estimated, `to_working`, and compares
/// the reported variance with the sample variance of the working pixels.
#[test]
fn the_reported_variance_of_a_demosaiced_stone_is_the_variance_of_its_working_pixels() {
    let (w, h) = (256_usize, 256_usize);
    let mut rng = Lcg(0x00C1_0005);
    let plane: Vec<f32> = (0..w * h).map(|_| to_f32(rng.gauss())).collect();
    let pixels = demosaic_bilinear(&plane, w, h, &[[0, 1], [1, 2]]);
    // What the noise estimator sees: the variance of one demosaiced pixel, per channel.
    let per_pixel = [0_usize, 1, 2]
        .map(|c| pixels.iter().map(|p| f64::from(p[c]).powi(2)).sum::<f64>() / pixels.len() as f64);
    let make = |demosaiced: bool| TransmittanceImage {
        width: w,
        height: h,
        values: pixels.clone(),
        variance: vec![per_pixel.map(f64_to_f32); w * h],
        block_variance: None,
        mask: PixelMask::new(w, h).expect("a small mask"),
        demosaiced,
    };
    // 30 by 30 working pixels of 8 by 8 photo pixels, clear of the image border.
    let grid = WorkingGrid {
        width: 30,
        height: 30,
        origin: [8.0, 8.0],
        scale: 8.0,
    };
    let options = ResampleOptions::default();
    let working = make(true).to_working(&grid, &options).unwrap();
    let independent = make(false).to_working(&grid, &options).unwrap();
    for c in 0..3 {
        let cells = working.values.len() as f64;
        let sample = working
            .values
            .iter()
            .map(|v| f64::from(v[c]).powi(2))
            .sum::<f64>()
            / cells;
        let reported = working
            .variance
            .iter()
            .map(|v| f64::from(v[c]))
            .sum::<f64>()
            / cells;
        let naive = independent
            .variance
            .iter()
            .map(|v| f64::from(v[c]))
            .sum::<f64>()
            / cells;
        assert!(
            sample / naive > 2.0,
            "channel {c}: the area means are not independent ({sample} against {naive})"
        );
        assert!(
            (sample / reported - 1.0).abs() < 0.3,
            "channel {c}: the working pixels vary by {sample}, the reported variance is {reported}"
        );
    }
}

/// A frame of 8-bit codes between `low` and `low + span` (of 1), as a decoded photo holds them.
fn coded_frame(side: usize, rng: &mut Lcg, low: f64, span: f64) -> LinearImage {
    let bytes: Vec<u8> = (0..side * side * 3)
        .map(|_| {
            let code = f64_to_usize(span.mul_add(rng.unit(), low) * 255.0).min(255);
            u8::try_from(code).unwrap()
        })
        .collect();
    from_srgb8(side, side, &bytes).unwrap()
}

/// An 8-bit source holds 256 values, so the encoding variance, the block-DC variance and the
/// compression estimates read the slope from the table of the codes and evaluate the sRGB curve
/// (a `powf`) for no pixel. Counted, not timed: the number of curve evaluations of a whole
/// transmittance of 8-bit frames is zero.
#[test]
fn the_transmittance_of_8bit_frames_evaluates_the_curve_for_no_pixel() {
    let mut rng = Lcg(0x00C1_0006);
    let side = 48;
    let frames = CalibrationFrames {
        white: vec![coded_frame(side, &mut rng, 0.6, 0.2)],
        dark: Vec::new(),
    };
    let stone = coded_frame(side, &mut rng, 0.2, 0.6);
    let calibration = ViewCalibration::from_parts(frames, NOISE).unwrap();
    let options = TransmittanceOptions::default();
    // The first call builds the tables of the 256 codes; that cost is paid once per process.
    let warm = calibration.transmittance(&stone, &options).unwrap();
    let before = curve_evaluations();
    let image = calibration.transmittance(&stone, &options).unwrap();
    assert_eq!(
        curve_evaluations(),
        before,
        "an 8-bit transmittance went back to the sRGB curve"
    );
    assert_eq!(
        image, warm,
        "the table path gives the same answer every time"
    );
    assert!(image.variance.iter().flatten().all(|v| v.is_finite()));
}

/// A value that is not a code (a mean of several white frames) costs one `powf` through the
/// closed form of the slope, and the closed form is the slope the two-step form gave.
#[test]
fn an_averaged_value_costs_one_curve_evaluation_and_the_same_slope() {
    let _ = encoding_variance_with(SourceKind::Rgb8, true, srgb_to_linear(0.5), 0.0);
    let sigma = COMPRESSION_SIGMA_ENCODED;
    let step = 1.0_f32 / 255.0;
    for linear in [0.3_f32, 0.0123, 0.77, 0.001] {
        let before = curve_evaluations();
        let found = encoding_variance_with(SourceKind::Rgb8, true, linear, sigma);
        let evaluations = curve_evaluations() - before;
        assert!(evaluations <= 1, "{linear}: {evaluations} evaluations");
        let encoded = linear_to_srgb(linear);
        let slope = if encoded <= 0.040_45 {
            1.0 / 12.92
        } else {
            2.4_f32 / 1.055 * ((encoded + 0.055) / 1.055).powf(1.4)
        };
        let expected = slope * slope * sigma.mul_add(sigma, step * step / 12.0);
        assert!(
            (found - expected).abs() <= 1e-4 * expected,
            "{linear}: found {found}, expected {expected}"
        );
    }
}

/// A block-DC sigma of zero leaves no variance and does not touch the curve, whatever the
/// value; a positive sigma reads the table for a code.
#[test]
fn a_zero_block_dc_sigma_returns_before_the_curve() {
    let _ = encoding_variance_with(SourceKind::Rgb8, true, srgb_to_linear(0.5), 0.0);
    let before = curve_evaluations();
    for linear in [0.3_f32, 0.0123, 0.77] {
        assert!(
            block_dc_variance(SourceKind::Rgb8, true, linear, 0.0).abs() < f32::MIN_POSITIVE,
            "{linear}: a zero sigma has no variance"
        );
    }
    assert_eq!(curve_evaluations(), before, "the curve was evaluated");
    let code = srgb_to_linear(128.0 / 255.0);
    let positive = block_dc_variance(SourceKind::Rgb8, true, code, 0.004);
    assert!(positive > 0.0);
    assert_eq!(
        curve_evaluations(),
        before,
        "a code reads its slope from the table"
    );
}

/// The two mean frames of a view are averaged once, when the calibration is built, and no
/// transmittance, white-frame level image or mean level averages the stack again. Counted: the
/// number of mean frames built after the construction is zero, and a view without dark frames
/// builds one (the dark frame is a zero frame of the white frame's size, not an average).
#[test]
fn the_mean_frames_of_a_view_are_built_once() {
    let frame = |level: f32| image_from(8, 8, |x, _, _| 0.01_f32.mul_add(x as f32, level));
    let with_darks = CalibrationFrames {
        white: vec![frame(0.5), frame(0.6), frame(0.7)],
        dark: vec![frame(0.01), frame(0.02)],
    };
    let start = mean_frame_builds();
    let calibration = ViewCalibration::from_parts(with_darks, NOISE).unwrap();
    assert_eq!(mean_frame_builds() - start, 2, "one mean per stack");
    let built = mean_frame_builds();

    let stone = frame(0.3);
    let options = TransmittanceOptions::default();
    let first = calibration.transmittance(&stone, &options).unwrap();
    let second = calibration.transmittance(&stone, &options).unwrap();
    assert_eq!(first, second);
    let _ = calibration.mean_signal_rgb();
    let _ = calibration.mean_white();
    let _ = calibration.mean_dark();
    WhiteFrame::from_calibration(&calibration, [1.0; 3], 8).unwrap();
    assert_eq!(
        mean_frame_builds(),
        built,
        "something averaged the white or dark stack again"
    );

    let without_darks = CalibrationFrames {
        white: vec![frame(0.5), frame(0.6)],
        dark: Vec::new(),
    };
    let start = mean_frame_builds();
    ViewCalibration::from_parts(without_darks, NOISE).unwrap();
    assert_eq!(
        mean_frame_builds() - start,
        1,
        "without dark frames only the white stack is averaged"
    );
}

/// The full-resolution block plane exists only for a source that has a block-DC estimate:
/// a RAW (or 16-bit) stone has none, and `to_working` has nothing to scan.
#[test]
fn a_raw_transmittance_has_no_block_variance_plane() {
    let frame = |level: f32| image_from(16, 16, |x, _, _| 0.01_f32.mul_add(x as f32, level));
    let frames = CalibrationFrames {
        white: vec![frame(0.6)],
        dark: Vec::new(),
    };
    let calibration = ViewCalibration::from_parts(frames, NOISE).unwrap();
    let image = calibration
        .transmittance(&frame(0.3), &TransmittanceOptions::default())
        .unwrap();
    assert!(image.block_variance.is_none());
}
