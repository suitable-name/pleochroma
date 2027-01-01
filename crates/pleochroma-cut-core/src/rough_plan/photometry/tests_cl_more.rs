//! Tests of the smaller gaps of the transmittance: the encoding variance of a merged
//! 8-bit stone, and the saturation of one of several white frames.

use super::{
    COMPRESSION_SIGMA_ENCODED, CalibrationFrames, LinearImage, NoiseModel, SourceKind,
    TransmittanceOptions, ViewCalibration, encoding_variance_with, flag, tests::image_from,
};
use super::CalibrationOptions;

const NOISE: NoiseModel = NoiseModel {
    a: [1e-6; 3],
    b: [1e-5; 3],
};

/// A stone that carries its own variance (an HDR merge) of an 8-bit source still gets the
/// quantisation and compression variance of the encoding added in the transmittance, exactly as
/// a single frame does: the same merged stone read as linear is below it by that term.
#[test]
fn a_merged_8bit_stone_carries_the_encoding_variance() {
    let (w, h) = (4_usize, 4_usize);
    let sensor = 1e-4_f32;
    let frames = CalibrationFrames {
        white: vec![image_from(w, h, |_, _, _| 0.6)],
        dark: Vec::new(),
    };
    let calibration = ViewCalibration::from_parts(frames, NOISE).unwrap();
    let stone = |source: SourceKind| {
        let mut image = LinearImage::from_pixels(w, h, vec![[0.3; 3]; w * h], source).unwrap();
        image.variance = Some(vec![[sensor; 3]; w * h]);
        image.non_linear_source = true;
        image
    };
    let options = TransmittanceOptions::default();
    let coded = calibration
        .transmittance(&stone(SourceKind::Rgb8), &options)
        .unwrap();
    let linear = calibration
        .transmittance(&stone(SourceKind::Raw), &options)
        .unwrap();
    // The white frame is linear (no encoding term of its own), so the whole difference is the
    // stone's: its encoding variance at the pixel value, over the squared span.
    let span = 0.6_f32;
    let encoding = encoding_variance_with(SourceKind::Rgb8, true, 0.3, COMPRESSION_SIGMA_ENCODED);
    let expected = encoding / (span * span);
    assert!(expected > 1e-5, "the term is not negligible: {expected}");
    for c in 0..3 {
        let found = coded.variance[0][c] - linear.variance[0][c];
        assert!(
            (found - expected).abs() <= 2e-3 * expected,
            "channel {c}: the encoding adds {found}, expected {expected}"
        );
    }
}

/// A pixel that is clipped in one of several white frames is flagged saturated, although
/// the mean of the frames is below the limit.
#[test]
fn a_pixel_clipped_in_one_white_frame_is_flagged_saturated() {
    let (w, h) = (4_usize, 4_usize);
    let frames = CalibrationFrames {
        white: vec![
            image_from(w, h, |x, y, _| if (x, y) == (1, 1) { 1.0 } else { 0.5 }),
            image_from(w, h, |_, _, _| 0.5),
        ],
        dark: Vec::new(),
    };
    let calibration = ViewCalibration::from_parts(frames, NOISE).unwrap();
    let stone = image_from(w, h, |_, _, _| 0.3);
    let options = TransmittanceOptions::default();
    let (mean, count) = calibration.mean_white();
    assert_eq!(count, 2);
    assert!(
        mean.pixels[w + 1][0]
            < CalibrationOptions::default().saturation_fraction * mean.full_scale,
        "the mean of the two frames is below the limit"
    );
    let image = calibration.transmittance(&stone, &options).unwrap();
    assert!(image.mask.has(1, 1, flag::SATURATED));
    assert!(!image.mask.has(0, 0, flag::SATURATED));
    assert!(!image.mask.has(2, 1, flag::SATURATED));
}
