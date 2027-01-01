//! Tests of the encoding variance of 8-bit sources: the quantisation and compression terms, the
//! compression sigma of the white and stone frames, and the JPEG block-DC error. The helpers are
//! those of `tests`.

#[cfg(feature = "photo-decode")]
use pleochroma::cast::f32_to_u8;

use super::{
    CalibrationFrames, LinearImage, NoiseModel, PixelMask, ResampleOptions, ResampleSource,
    SourceKind, TransmittanceOptions, ViewCalibration, WorkingGrid, flag, linear_to_srgb, resample,
    srgb_to_linear,
    tests::{Lcg, encoding_variance, to_f32},
};

/// The smooth linear level of channel `c` at pixel `(x, y)` of a square synthetic stone of `side`
/// pixels: a gradient from 0.2 to 0.6, the channels differing by a fixed offset so their errors
/// are independent.
#[cfg(feature = "photo-decode")]
fn gradient_level(x: usize, y: usize, c: usize, side: usize) -> f32 {
    let slope = 0.4 * ((x + y) as f32 / (2 * side - 2) as f32);
    let fade = 0.1 * c as f32;
    (0.2 + slope) * (1.0 - fade)
}

/// The JPEG of the gradient stone of `side` pixels at `quality`.
#[cfg(feature = "photo-decode")]
fn gradient_jpeg(side: usize, quality: u8) -> Vec<u8> {
    use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
    let mut codes = Vec::with_capacity(side * side * 3);
    for y in 0..side {
        for x in 0..side {
            for c in 0..3 {
                // The encoded level is in 0..=1, so the rounded code is within 0..=255.
                let level = gradient_level(x, y, c, side);
                codes.push(f32_to_u8((linear_to_srgb(level) * 255.0).round()));
            }
        }
    }
    let mut bytes = Vec::new();
    let extent = u32::try_from(side).expect("small test frame");
    JpegEncoder::new_with_quality(&mut bytes, quality)
        .encode(&codes, extent, extent, ExtendedColorType::Rgb8)
        .expect("the JPEG encodes");
    bytes
}

/// The robust and the RMS spread of the codec error of channel `c` of `decoded` (the gradient
/// stone of `side` pixels): the 3 x 3 Laplacian spread of the ERROR image (decoded minus the
/// smooth truth, encoded domain), in the units of the encoded range.
#[cfg(feature = "photo-decode")]
fn error_spreads(decoded: &LinearImage, side: usize, c: usize) -> (f64, f64) {
    let error = |x: usize, y: usize| {
        let truth = linear_to_srgb(gradient_level(x, y, c, side));
        f64::from(linear_to_srgb(decoded.pixels[y * side + x][c]) - truth)
    };
    let mut laplacians = Vec::new();
    let mut squares = 0.0_f64;
    for y in 1..side - 1 {
        for x in 1..side - 1 {
            let centre = 4.0 * error(x, y);
            let laplacian =
                centre - error(x - 1, y) - error(x + 1, y) - error(x, y - 1) - error(x, y + 1);
            let square = laplacian * laplacian;
            squares += square;
            laplacians.push(laplacian);
        }
    }
    let n = laplacians.len();
    laplacians.sort_by(f64::total_cmp);
    let centre = laplacians[n / 2];
    let mut deviations: Vec<f64> = laplacians.iter().map(|l| (l - centre).abs()).collect();
    deviations.sort_by(f64::total_cmp);
    let robust = deviations[n / 2] / 0.6745 / 20.0_f64.sqrt();
    let rms = (squares / n as f64 / 20.0).sqrt();
    (robust, rms)
}

#[test]
fn an_encoded_source_carries_quantisation_and_compression_variance() {
    use super::COMPRESSION_SIGMA_ENCODED;
    // RAW is measured as linear: no encoding term.
    assert_eq!(encoding_variance(SourceKind::Raw, false, 0.5), 0.0);
    assert_eq!(encoding_variance(SourceKind::Rgb8, false, 0.5), 0.0);
    // 8 bits at the mid-tone: the derivative of the inverse EOTF at linear 0.2 (encoded 0.484)
    // is 2.4 / 1.055 * ((0.484 + 0.055) / 1.055)^1.4, about 0.90.
    let v = encoding_variance(SourceKind::Rgb8, true, 0.2);
    let sd_encoded = COMPRESSION_SIGMA_ENCODED
        .mul_add(COMPRESSION_SIGMA_ENCODED, (1.0_f32 / 255.0).powi(2) / 12.0);
    let slope = 2.4_f32 / 1.055 * ((linear_to_srgb(0.2) + 0.055) / 1.055).powf(1.4);
    assert!((slope * slope).mul_add(-sd_encoded, v).abs() < 1e-9, "{v}");
    // A 16-bit non-linear file has no compression term, so far less variance.
    assert!(encoding_variance(SourceKind::Tiff16, true, 0.2) < 1e-3 * v);
    // The encoding term reaches the transmittance variance of a JPEG-like pair of frames.
    let (w, h) = (16, 16);
    let grey = |level: f32, source: SourceKind| {
        LinearImage::from_pixels(w, h, vec![[level; 3]; w * h], source).unwrap()
    };
    let noise = NoiseModel {
        a: [1e-6; 3],
        b: [1e-5; 3],
    };
    let variance_of = |source: SourceKind| {
        let calibration = ViewCalibration::from_parts(
            CalibrationFrames {
                white: vec![grey(0.7, source)],
                dark: Vec::new(),
            },
            noise,
        )
        .unwrap();
        calibration
            .transmittance(&grey(0.35, source), &TransmittanceOptions::default())
            .unwrap()
            .variance[0][0]
    };
    // A flat white frame has no compression error to estimate, so the 8-bit source adds only
    // its quantisation: a small excess, but still above 1.2 times RAW.
    assert!(variance_of(SourceKind::Rgb8) > 1.2 * variance_of(SourceKind::Raw));
}

/// The compression sigma of an 8-bit white frame comes from its local variance.
#[test]
fn the_compression_sigma_is_estimated_from_the_white_frame() {
    use super::{COMPRESSION_SIGMA_MAX, estimate_compression_sigma, srgb::CompressionSums};
    let (w, h) = (32, 32);
    let noise = NoiseModel {
        a: [1e-12; 3],
        b: [0.0; 3],
    };
    // Encoded 0.8 with a pseudo-random +-2 codes: sigma = 2 / 255 in the encoded domain.
    let sigma_codes = 2.0_f32;
    let jittered: Vec<[f32; 3]> = (0..w * h)
        .map(|i| {
            let mut pixel = [0.0_f32; 3];
            for (c, slot) in pixel.iter_mut().enumerate() {
                let hash = (i as u64 * 3 + c as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let sign = if (hash >> 40) & 1 == 0 { -1.0 } else { 1.0 };
                *slot = srgb_to_linear(0.8 + sign * sigma_codes / 255.0);
            }
            pixel
        })
        .collect();
    let image = LinearImage::from_pixels(w, h, jittered, SourceKind::Rgb8).unwrap();
    let estimate = estimate_compression_sigma(&image, &noise, 0.98).expect("an 8-bit frame");
    let expected = sigma_codes / 255.0;
    for (c, value) in estimate.iter().enumerate() {
        assert!(
            (value - expected).abs() < 0.15 * expected,
            "channel {c}: estimated {value}, expected {expected}"
        );
    }
    // The split sums with the noise model put in afterwards are the estimate.
    let split = |frame: &LinearImage| {
        CompressionSums::of(frame, 0.98).and_then(|sums| sums.sigma(&noise))
    };
    let joined = split(&image).expect("an 8-bit frame");
    for c in 0..3 {
        assert!((joined[c] - estimate[c]).abs() < 1e-7, "channel {c}");
    }
    let small = LinearImage::from_pixels(6, 6, vec![[0.5; 3]; 36], SourceKind::Rgb8).unwrap();
    let clipped = LinearImage::from_pixels(w, h, vec![[1.0; 3]; w * h], SourceKind::Rgb8).unwrap();
    let measured = LinearImage::from_pixels(w, h, vec![[0.5; 3]; w * h], SourceKind::Raw).unwrap();
    for frame in [&measured, &small, &clipped] {
        assert_eq!(split(frame), None);
        assert_eq!(estimate_compression_sigma(frame, &noise, 0.98), None);
    }
    // A flat frame has none, and the estimate never exceeds the cap.
    let flat = LinearImage::from_pixels(w, h, vec![[0.5; 3]; w * h], SourceKind::Rgb8).unwrap();
    let flat_estimate = estimate_compression_sigma(&flat, &noise, 0.98).unwrap();
    assert!(flat_estimate.iter().all(|v| *v < 1e-3), "{flat_estimate:?}");
    assert!(estimate.iter().all(|v| *v <= COMPRESSION_SIGMA_MAX));
    // A RAW frame has no compression term to estimate.
    let raw = LinearImage::from_pixels(w, h, vec![[0.5; 3]; w * h], SourceKind::Raw).unwrap();
    assert!(estimate_compression_sigma(&raw, &noise, 0.98).is_none());
}

/// The stone's compression error is estimated from the stone frame by a robust Laplacian, and
/// it is what the stone's transmittance variance carries.
#[cfg(feature = "photo-decode")]
#[test]
fn the_stone_compression_sigma_is_estimated_from_the_stone_frame() {
    use super::{
        COMPRESSION_SIGMA_MAX, decode_standard_bytes, estimate_compression_sigma,
        estimate_stone_compression_sigma,
    };
    let (w, h) = (96_usize, 96_usize);
    // A smooth gradient (0.2 -> 0.6 linear) has no Laplacian, so what the decoded frame shows
    // there is the codec's own error plus the 8-bit rounding. The sensor noise is nil (a tiny
    // noise model): a codec that smooths real sensor noise away reads low, see the estimator's
    // doc. Quality 70 so the error is clearly above the rounding.
    let noise = NoiseModel {
        a: [1e-12; 3],
        b: [0.0; 3],
    };
    let bytes = gradient_jpeg(w, 70);
    let decoded = decode_standard_bytes(&bytes).expect("the JPEG decodes");
    let estimate = estimate_stone_compression_sigma(&decoded, &noise, None, 0.98)
        .expect("an 8-bit stone frame");
    assert!(estimate.iter().all(|v| *v <= COMPRESSION_SIGMA_MAX));

    // The oracle: the same robust Laplacian spread, taken on the ERROR image (decoded minus the
    // smooth truth, encoded domain), with the rounding added back to the estimate.
    let quantisation = 1.0_f64 / (255.0 * 255.0 * 12.0);
    for (c, &sigma) in estimate.iter().enumerate() {
        let (robust, rms) = error_spreads(&decoded, w, c);
        let reported = f64::from(sigma).hypot(quantisation.sqrt());
        println!(
            "channel {c}: estimate {:.3} codes (with rounding {:.3}), robust oracle {:.3}, \
             rms oracle {:.3}",
            f64::from(sigma) * 255.0,
            reported * 255.0,
            robust * 255.0,
            rms * 255.0
        );
        assert!(
            robust > 0.3 / 255.0,
            "channel {c}: the test error is below the rounding, so it proves nothing"
        );
        assert!(
            (reported - robust).abs() < 0.25 * robust,
            "channel {c}: estimated {reported}, actual {robust}"
        );
    }

    // Without texture the stone estimate is the white-frame estimate: both are zero.
    let flat = LinearImage::from_pixels(w, h, vec![[0.5; 3]; w * h], SourceKind::Rgb8).unwrap();
    let from_stone = estimate_stone_compression_sigma(&flat, &noise, None, 0.98).unwrap();
    let from_white = estimate_compression_sigma(&flat, &noise, 0.98).unwrap();
    for c in 0..3 {
        assert!(
            from_stone[c] < 1e-3 && from_white[c] < 1e-3,
            "{from_stone:?} {from_white:?}"
        );
    }

    // A RAW source, a mask of another size and a fully masked frame give no estimate.
    let raw = LinearImage::from_pixels(w, h, vec![[0.5; 3]; w * h], SourceKind::Raw).unwrap();
    assert!(estimate_stone_compression_sigma(&raw, &noise, None, 0.98).is_none());
    let small = PixelMask::new(w - 1, h).expect("a small mask");
    assert!(estimate_stone_compression_sigma(&decoded, &noise, Some(&small), 0.98).is_none());
    let mut blocked = PixelMask::new(w, h).expect("a small mask");
    for y in 0..h {
        for x in 0..w {
            blocked.set(x, y, flag::OUTSIDE_OUTLINE);
        }
    }
    assert!(estimate_stone_compression_sigma(&decoded, &noise, Some(&blocked), 0.98).is_none());

    // The stone's variance carries the stone's own estimate, not the flat white frame's: a
    // textured JPEG stone against a flat white frame.
    let calibration = ViewCalibration::from_parts(
        CalibrationFrames {
            white: vec![
                LinearImage::from_pixels(w, h, vec![[0.8; 3]; w * h], SourceKind::Rgb8).unwrap(),
            ],
            dark: Vec::new(),
        },
        noise,
    )
    .unwrap();
    let textured = calibration
        .transmittance(&decoded, &TransmittanceOptions::default())
        .unwrap();
    let mut as_raw = decoded.clone();
    as_raw.source = SourceKind::Raw;
    let raw_stone = calibration
        .transmittance(&as_raw, &TransmittanceOptions::default())
        .unwrap();
    let probe = (h / 2) * w + w / 2;
    assert!(
        textured.variance[probe][0] > raw_stone.variance[probe][0],
        "the encoding term reaches the stone's variance"
    );
    let masked = calibration
        .transmittance_masked(
            &decoded,
            &TransmittanceOptions::default(),
            Some(&PixelMask::new(w, h).expect("a small mask")),
        )
        .unwrap();
    assert_eq!(masked.variance, textured.variance);
    assert!(
        calibration
            .transmittance_masked(&decoded, &TransmittanceOptions::default(), Some(&small))
            .is_err()
    );
}

/// The per-8x8-block DC offset of a stone frame is estimated from the block means.
///
/// The oracle frame is built, not encoded: a smooth encoded-domain gradient plus a known Gaussian
/// offset per 8 x 8 block (sigma 0.9 code) plus independent pixel noise (sigma 0.9 code), rounded
/// to 8 bits. A real JPEG cannot serve as the oracle: at quality 90 the DC step is below the pixel
/// noise floor, and on a noise-free gradient the DC error is locally smooth, so no Laplacian sees
/// it. The codec is covered by the smoke test at the end.
fn block_dc_oracle_frame() -> (LinearImage, NoiseModel) {
    use super::JPEG_BLOCK;
    let (w, h) = (160_usize, 160_usize);
    let blocks_across = w / JPEG_BLOCK;
    let sigma_dc_codes = 0.9_f64;
    let sigma_pixel_codes = 0.9_f64;
    let mut rng = Lcg(0x5EED_0B10);
    let offsets: Vec<[f64; 3]> = (0..blocks_across * (h / JPEG_BLOCK))
        .map(|_| [0; 3].map(|_| rng.gauss() * sigma_dc_codes))
        .collect();
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let block = (y / JPEG_BLOCK) * blocks_across + x / JPEG_BLOCK;
            let level = 0.45 + 0.1 * (x + y) as f64 / (w + h - 2) as f64;
            let mut pixel = [0.0_f32; 3];
            for (c, slot) in pixel.iter_mut().enumerate() {
                // Pinned-seed synthetic pixel codes: the products stay unfused, as fusing would
                // change the rounded 8-bit data.
                let scaled = level * 255.0;
                let jitter = rng.gauss() * sigma_pixel_codes;
                let code = (scaled + offsets[block][c] + jitter)
                    .round()
                    .clamp(0.0, 255.0);
                *slot = srgb_to_linear(to_f32(code) / 255.0);
            }
            pixels.push(pixel);
        }
    }
    let noise = NoiseModel {
        a: [1e-12; 3],
        b: [0.0; 3],
    };
    let frame = LinearImage::from_pixels(w, h, pixels, SourceKind::Rgb8).unwrap();
    (frame, noise)
}

#[test]
fn the_block_dc_error_matches_the_known_block_offsets_within_thirty_percent() {
    use super::{estimate_stone_compression, estimate_stone_compression_sigma};
    let sigma_dc_codes = 0.9_f64;
    let (frame, noise) = block_dc_oracle_frame();
    let estimate = estimate_stone_compression(&frame, &noise, None, 0.98).expect("an 8-bit frame");
    let ac_only = estimate_stone_compression_sigma(&frame, &noise, None, 0.98).unwrap();
    assert_eq!(estimate.ac, ac_only, "the AC part is the old estimate");
    for (c, block_dc) in estimate.block_dc.iter().enumerate() {
        let variance_codes = (f64::from(*block_dc) * 255.0).powi(2);
        let expected = sigma_dc_codes * sigma_dc_codes;
        assert!(
            (variance_codes - expected).abs() < 0.3 * expected,
            "channel {c}: block-DC variance {variance_codes} codes^2, expected {expected}"
        );
    }
}

/// A frame with fewer than nine usable interior blocks reports no block-DC term, but keeps its
/// AC estimate.
#[test]
fn a_small_frame_reports_no_block_dc_term() {
    use super::estimate_stone_compression;
    let (w, _h) = (160_usize, 160_usize);
    let (frame, noise) = block_dc_oracle_frame();
    let small = LinearImage::from_pixels(
        24,
        24,
        (0..24 * 24)
            .map(|i| frame.pixels[(i / 24) * w + i % 24])
            .collect(),
        SourceKind::Rgb8,
    )
    .unwrap();
    let small_estimate = estimate_stone_compression(&small, &noise, None, 0.98).unwrap();
    assert_eq!(small_estimate.block_dc, [0.0; 3]);
}

/// A mask flag inside every block removes every block.
#[test]
fn a_mask_flag_in_every_block_removes_the_block_dc_term() {
    use super::{JPEG_BLOCK, estimate_stone_compression};
    let (w, h) = (160_usize, 160_usize);
    let blocks_across = w / JPEG_BLOCK;
    let (frame, noise) = block_dc_oracle_frame();
    let mut speckled = PixelMask::new(w, h).expect("a small mask");
    for by in 0..h / JPEG_BLOCK {
        for bx in 0..blocks_across {
            speckled.set(
                bx * JPEG_BLOCK + 3,
                by * JPEG_BLOCK + 3,
                flag::OUTSIDE_OUTLINE,
            );
        }
    }
    let masked = estimate_stone_compression(&frame, &noise, Some(&speckled), 0.98).unwrap();
    assert_eq!(masked.block_dc, [0.0; 3]);
}

/// Smoke check on a real quality 90 JPEG of a smooth gradient: both parts exist and respect
/// the cap, and the AC part is the per-pixel estimate alone.
#[cfg(feature = "photo-decode")]
#[test]
fn a_quality_90_jpeg_gives_a_capped_block_dc_term_and_the_old_ac_estimate() {
    use super::{
        COMPRESSION_SIGMA_MAX, decode_standard_bytes, estimate_stone_compression,
        estimate_stone_compression_sigma,
    };
    let noise = NoiseModel {
        a: [1e-12; 3],
        b: [0.0; 3],
    };
    let bytes = gradient_jpeg(96, 90);
    let decoded = decode_standard_bytes(&bytes).expect("the JPEG decodes");
    let jpeg = estimate_stone_compression(&decoded, &noise, None, 0.98).expect("an 8-bit frame");
    assert_eq!(
        jpeg.ac,
        estimate_stone_compression_sigma(&decoded, &noise, None, 0.98).unwrap()
    );
    assert!(
        jpeg.block_dc
            .iter()
            .all(|v| (0.0..=COMPRESSION_SIGMA_MAX).contains(v))
    );
}

/// The per-pixel variance averages down onto the working grid, the block-DC variance only by the
/// block count (`var_dc * min(1, 64 / N)`), and a transmittance without a block term resamples
/// exactly as before.
#[test]
fn the_block_dc_variance_is_propagated_as_correlated_within_a_block() {
    use super::TransmittanceImage;
    let (w, h) = (16_usize, 16_usize);
    let (per_pixel, block) = (1e-4_f32, 4e-4_f32);
    let make = |block_variance: f32| TransmittanceImage {
        width: w,
        height: h,
        values: vec![[0.5; 3]; w * h],
        variance: vec![[per_pixel + block_variance; 3]; w * h],
        block_variance: (block_variance > 0.0).then(|| vec![[block_variance; 3]; w * h]),
        mask: PixelMask::new(w, h).expect("a small mask"),
        demosaiced: false,
    };
    let close = |found: f32, expected: f32| {
        assert!(
            (found - expected).abs() <= 1e-3 * expected,
            "found {found}, expected {expected}"
        );
    };
    let options = ResampleOptions::default();
    let with_block = make(block);
    for (scale, side, expected) in [
        // One photo pixel per working pixel: nothing averages.
        (1.0_f64, 16, per_pixel + block),
        // One block per working pixel: the pixel part averages by 64, the block part not at all.
        (8.0, 2, per_pixel / 64.0 + block),
        // Four blocks per working pixel: the block part averages by 4 (= 64 / 256).
        (16.0, 1, per_pixel / 256.0 + block / 4.0),
    ] {
        let grid = WorkingGrid {
            width: side,
            height: side,
            origin: [0.0, 0.0],
            scale,
        };
        let working = with_block.to_working(&grid, &options).unwrap();
        for v in &working.variance {
            for &channel in v {
                close(channel, expected);
            }
        }
    }
    // Without a block term the resampling is the plain one, bit for bit.
    let plain = make(0.0);
    let grid = WorkingGrid {
        width: 2,
        height: 2,
        origin: [0.0, 0.0],
        scale: 8.0,
    };
    let direct = resample(
        &ResampleSource {
            width: w,
            height: h,
            values: &plain.values,
            variance: Some(&plain.variance),
            mask: Some(&plain.mask),
        },
        &grid,
        &options,
    )
    .unwrap();
    assert_eq!(plain.to_working(&grid, &options).unwrap(), direct);
}
