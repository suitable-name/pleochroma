//! Tests of the photometry module. Synthetic images only; no photo files.

use glam::{DVec2, DVec3};

use super::{
    COMPRESSION_SIGMA_ENCODED, CalibrationFrames, CaptureMeta, ConsistencyOptions,
    ConsistencyWarning, FrameRole, HdrInput, HdrOptions, InclusionMarker, LinearImage,
    MeshMaskOptions, NoiseModel, NoiseOptions, PhotometryError, PixelMask, ResampleOptions,
    ResampleSource, SourceKind, TransmittanceOptions, ViewCalibration, WorkingGrid, check_view,
    demosaic_bilinear, encoding_variance_with, estimate_noise, flag, from_rgb16, from_srgb8,
    icc_is_linear, linear::check_photo_size, linear_to_srgb, merge_hdr, mesh_masks,
    parse_jpeg_exif, resample, srgb_to_linear, stone_region,
};
use crate::rough_plan::locate::{
    Projection, RigProfile, Rigid, Scene, ViewPose, box_mesh, predict_ghosts,
};

/// Narrows a synthetic `f64` value to the `f32` the images store.
pub(super) fn to_f32(value: f64) -> f32 {
    pleochroma::cast::f64_to_f32(value)
}

/// A working-grid coordinate (non-negative, inside the image) as a pixel index.
pub(super) fn to_index(value: f64) -> usize {
    pleochroma::cast::f64_to_usize(value)
}

pub(super) use crate::rough_plan::colour_fit::test_rng::Lcg;

/// The variance the encoding of a non-linear source adds, with the assumed compression term.
pub(super) fn encoding_variance(source: SourceKind, non_linear: bool, linear: f32) -> f32 {
    encoding_variance_with(source, non_linear, linear, COMPRESSION_SIGMA_ENCODED)
}

pub(super) fn image_from(
    width: usize,
    height: usize,
    f: impl Fn(usize, usize, usize) -> f32,
) -> LinearImage {
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            pixels.push([f(x, y, 0), f(x, y, 1), f(x, y, 2)]);
        }
    }
    LinearImage::from_pixels(width, height, pixels, SourceKind::Raw).unwrap()
}

#[test]
fn srgb_round_trip_and_known_values() {
    for i in 0..=1000 {
        let encoded = i as f32 / 1000.0;
        let back = linear_to_srgb(srgb_to_linear(encoded));
        assert!((back - encoded).abs() < 1e-5, "{encoded}: {back}");
    }
    assert!((srgb_to_linear(0.5) - 0.214_04).abs() < 1e-4);
    assert_eq!(srgb_to_linear(0.0), 0.0);
    assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-6);
    let image = from_srgb8(2, 1, &[0, 128, 255, 255, 255, 255]).unwrap();
    assert_eq!(image.pixels[0][0], 0.0);
    assert!((image.pixels[0][1] - srgb_to_linear(128.0 / 255.0)).abs() < 1e-6);
    assert!((image.pixels[1][2] - 1.0).abs() < 1e-6);
    assert!(image.non_linear_source);
    assert_eq!(image.source, SourceKind::Rgb8);
}

#[test]
fn sixteen_bit_linear_icc_and_flagging() {
    let samples = [32768_u16, 0, 65535];
    let linear = from_rgb16(1, 1, &samples, true).unwrap();
    assert!(!linear.non_linear_source);
    assert!((linear.pixels[0][0] - 32768.0 / 65535.0).abs() < 1e-6);
    let encoded = from_rgb16(1, 1, &samples, false).unwrap();
    assert!(encoded.non_linear_source);
    assert!(encoded.pixels[0][0] < linear.pixels[0][0]);

    // A profile with an identity `rTRC` is linear; a 2.2 gamma one is not.
    let profile = |count: u32, gamma: Option<u16>| {
        let mut bytes = vec![0_u8; 128];
        bytes.extend(1_u32.to_be_bytes());
        bytes.extend(*b"rTRC");
        bytes.extend(144_u32.to_be_bytes());
        bytes.extend(14_u32.to_be_bytes());
        bytes.extend(*b"curv");
        bytes.extend(0_u32.to_be_bytes());
        bytes.extend(count.to_be_bytes());
        if let Some(g) = gamma {
            bytes.extend(g.to_be_bytes());
        }
        bytes
    };
    assert!(icc_is_linear(&profile(0, None)));
    assert!(icc_is_linear(&profile(1, Some(256))));
    assert!(!icc_is_linear(&profile(1, Some(563))));
}

/// An ICC profile of one `rTRC` tag holding the given `curv` table.
fn profile_with_curve(table: &[u16]) -> Vec<u8> {
    let mut bytes = vec![0_u8; 128];
    bytes.extend(1_u32.to_be_bytes());
    bytes.extend(*b"rTRC");
    bytes.extend(144_u32.to_be_bytes());
    let count = u32::try_from(table.len()).expect("a small table");
    bytes.extend((12 + 2 * count).to_be_bytes());
    bytes.extend(*b"curv");
    bytes.extend(0_u32.to_be_bytes());
    bytes.extend(count.to_be_bytes());
    for entry in table {
        bytes.extend(entry.to_be_bytes());
    }
    bytes
}

#[test]
fn an_icc_identity_table_is_linear_and_a_text_says_linear_only_without_a_curve() {
    // A two-point table from 0 to 65535 is the identity, and so is a 17-point ramp; a squared
    // table is not.
    assert!(icc_is_linear(&profile_with_curve(&[0, 65535])));
    let ramp: Vec<u16> = (0..=16_u32)
        .map(|i| u16::try_from(i * 65535 / 16).expect("at most 65535"))
        .collect();
    assert!(icc_is_linear(&profile_with_curve(&ramp)));
    let squared: Vec<u16> = (0..=16_u32)
        .map(|i| u16::try_from(i * i * 65535 / 256).expect("at most 65535"))
        .collect();
    assert!(!icc_is_linear(&profile_with_curve(&squared)));
    // Without a tone curve tag the text decides, and "nonlinear" is not "linear".
    let text = |words: &[u8]| {
        let mut bytes = vec![0_u8; 128];
        bytes.extend(0_u32.to_be_bytes());
        bytes.extend(words);
        bytes
    };
    assert!(icc_is_linear(&text(b"Linear RGB")));
    assert!(!icc_is_linear(&text(b"a nonlinear profile")));
    assert!(!icc_is_linear(&text(b"a Non-Linear profile")));
}

/// A float TIFF is linear light as stored (0.5 stays 0.5, not 0.216); a profile
/// that does not say sRGB is recorded, also on an 8-bit picture.
#[cfg(feature = "photo-decode")]
#[test]
fn decoded_pictures_follow_their_type_and_profile() {
    use super::linear_from_dynamic;
    let samples = [32768_u16, 0, 65535];
    let linear_profile = profile_with_curve(&[0, 65535]);
    let buffer =
        image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(1, 1, samples.to_vec()).unwrap();
    let picture = image::DynamicImage::ImageRgb16(buffer);
    let with_icc =
        linear_from_dynamic(&picture, Some(&linear_profile), CaptureMeta::default()).unwrap();
    assert!(!with_icc.non_linear_source);
    assert_eq!(with_icc.source, SourceKind::Tiff16);
    assert!(
        !with_icc.non_srgb_profile,
        "a linear 16-bit profile is understood"
    );
    let without = linear_from_dynamic(&picture, None, CaptureMeta::default()).unwrap();
    assert!(without.non_linear_source);
    assert!(!without.non_srgb_profile);

    // A float picture is linear light: 0.5 stays 0.5 (it was 0.216 through the 8-bit sRGB path).
    let floats =
        image::ImageBuffer::<image::Rgb<f32>, Vec<f32>>::from_raw(1, 1, vec![0.5, 0.25, 2.0])
            .unwrap();
    let float_picture = image::DynamicImage::ImageRgb32F(floats);
    let float_image = linear_from_dynamic(&float_picture, None, CaptureMeta::default()).unwrap();
    assert!(!float_image.non_linear_source);
    assert_eq!(float_image.pixels[0], [0.5, 0.25, 2.0]);

    // An 8-bit picture whose profile does not name sRGB is recorded as such.
    let bytes =
        image::ImageBuffer::<image::Rgb<u8>, Vec<u8>>::from_raw(1, 1, vec![10, 20, 30]).unwrap();
    let eight = image::DynamicImage::ImageRgb8(bytes);
    let adobe = linear_from_dynamic(
        &eight,
        Some(&b"Adobe RGB (1998)"[..]),
        CaptureMeta::default(),
    );
    assert!(adobe.unwrap().non_srgb_profile);
    let srgb = linear_from_dynamic(
        &eight,
        Some(&b"sRGB IEC61966-2.1"[..]),
        CaptureMeta::default(),
    );
    assert!(!srgb.unwrap().non_srgb_profile);
}

#[test]
fn bilinear_demosaic_recovers_a_flat_colour_everywhere() {
    let colour = [0.8_f32, 0.4, 0.2];
    let layout = [[0_usize, 1], [1, 2]]; // RGGB
    let (w, h) = (9, 7);
    let mut plane = Vec::new();
    for y in 0..h {
        for x in 0..w {
            plane.push(colour[layout[y & 1][x & 1]]);
        }
    }
    for pixel in demosaic_bilinear(&plane, w, h, &layout) {
        for c in 0..3 {
            assert!((pixel[c] - colour[c]).abs() < 1e-6);
        }
    }
}

/// A little-endian TIFF EXIF block: exposure time 1/125 s, ISO 400, white balance mode 1.
pub(super) fn exif_tiff_block() -> Vec<u8> {
    let mut tiff = Vec::new();
    tiff.extend(*b"II");
    tiff.extend(42_u16.to_le_bytes());
    tiff.extend(8_u32.to_le_bytes());
    // IFD0 at 8: one entry (ExifIFD pointer to 26).
    tiff.extend(1_u16.to_le_bytes());
    for part in [
        0x8769_u16.to_le_bytes().to_vec(),
        4_u16.to_le_bytes().to_vec(),
        1_u32.to_le_bytes().to_vec(),
        26_u32.to_le_bytes().to_vec(),
    ] {
        tiff.extend(part);
    }
    tiff.extend(0_u32.to_le_bytes());
    assert_eq!(tiff.len(), 26);
    // Exif IFD at 26: exposure time (RATIONAL at 68), ISO 400, white balance 1.
    tiff.extend(3_u16.to_le_bytes());
    for (tag, kind, value) in [
        (0x829A_u16, 5_u16, 68_u32),
        (0x8827, 3, 400),
        (0xA403, 3, 1),
    ] {
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(1_u32.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    }
    tiff.extend(0_u32.to_le_bytes());
    assert_eq!(tiff.len(), 68);
    tiff.extend(1_u32.to_le_bytes());
    tiff.extend(125_u32.to_le_bytes());
    tiff
}

#[test]
fn jpeg_exif_is_read() {
    let tiff = exif_tiff_block();
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    jpeg.extend(
        u16::try_from(tiff.len() + 8)
            .expect("the EXIF block is small")
            .to_be_bytes(),
    );
    jpeg.extend(*b"Exif\0\0");
    jpeg.extend(&tiff);
    jpeg.extend([0xFF, 0xD9]);
    let meta = parse_jpeg_exif(&jpeg);
    assert_eq!(meta.exposure_time_s, Some(0.008));
    assert_eq!(meta.iso, Some(400));
    assert_eq!(meta.white_balance_mode, Some(1));
    assert_eq!(parse_jpeg_exif(&[1, 2, 3]), CaptureMeta::default());
}

#[test]
fn dark_white_correction_recovers_a_known_transmittance() {
    let (w, h) = (32, 24);
    let truth =
        |x: usize, y: usize| (0.7 * (x as f32 / 31.0)).mul_add(0.5 + 0.5 * y as f32 / 23.0, 0.2);
    let backlight =
        |x: usize, y: usize| 0.1f32.mul_add(x as f32 / 31.0, 0.3f32.mul_add(y as f32 / 23.0, 0.4));
    let dark_level = 0.01_f32;
    let white = image_from(w, h, |x, y, _| backlight(x, y));
    let dark = image_from(w, h, |_, _, _| dark_level);
    let stone = image_from(w, h, |x, y, _| {
        f32::mul_add(truth(x, y), backlight(x, y) - dark_level, dark_level)
    });
    let frames = CalibrationFrames {
        white: vec![white],
        dark: vec![dark],
    };
    let calibration = ViewCalibration::from_parts(
        frames.clone(),
        NoiseModel {
            a: [1e-6; 3],
            b: [1e-5; 3],
        },
    )
    .unwrap();
    let t = calibration
        .transmittance(&stone, &TransmittanceOptions::default())
        .unwrap();
    for y in 0..h {
        for x in 0..w {
            let got = t.values[y * w + x];
            for c in 0..3 {
                assert!((got[c] - truth(x, y)).abs() < 1e-4, "({x},{y}) {got:?}");
            }
            assert!(t.variance[y * w + x][0].is_finite());
        }
    }
    assert_eq!(t.mask.count(flag::ALL), 0);

    // A pixel where the backlight does not rise above the dark level is masked.
    let mut dead_frames = frames;
    dead_frames.white[0].pixels[5] = [dark_level; 3];
    let dead = ViewCalibration::from_parts(dead_frames, *calibration.noise()).unwrap();
    let t = dead
        .transmittance(&stone, &TransmittanceOptions::default())
        .unwrap();
    assert!(t.mask.has(5, 0, flag::BELOW_NOISE));
    assert_eq!(t.values[5], [0.0; 3]);
    assert!(t.variance[5][0].is_infinite());
    assert_eq!(t.mask.count(flag::BELOW_NOISE), 1);

    // A clipped stone pixel is flagged saturated.
    let mut clipped = stone;
    clipped.pixels[7] = [1.0; 3];
    let t = calibration
        .transmittance(&clipped, &TransmittanceOptions::default())
        .unwrap();
    assert!(t.mask.has(7, 0, flag::SATURATED));
}

#[test]
fn hdr_merge_recovers_radiance_with_a_saturated_exposure() {
    let (w, h) = (16, 16);
    let radiance = |x: usize, y: usize| 1.7f32.mul_add((x + 16 * y) as f32 / 255.0, 0.1);
    let long = image_from(w, h, |x, y, _| (radiance(x, y) * 1.0).min(1.0));
    let short = image_from(w, h, |x, y, _| radiance(x, y) * 0.25);
    let noise = NoiseModel {
        a: [1e-6; 3],
        b: [1e-4; 3],
    };
    let merged = merge_hdr(
        &[
            HdrInput {
                image: &long,
                exposure: Some(1.0),
            },
            HdrInput {
                image: &short,
                exposure: Some(0.25),
            },
        ],
        &noise,
        &HdrOptions::default(),
    )
    .unwrap();
    for y in 0..h {
        for x in 0..w {
            let got = merged.image.get(x, y);
            for c in 0..3 {
                let want = radiance(x, y);
                assert!(
                    (got[c] - want).abs() < 1e-4 * want.max(1.0),
                    "({x},{y}) {got:?}"
                );
            }
        }
    }
    assert_eq!(merged.mask.count(flag::SATURATED), 0);
    assert!(merged.image.variance.is_some());
    assert!(merged.image.full_scale > 1.0);

    // Without any exposure information the merge is refused.
    let err = merge_hdr(
        &[
            HdrInput {
                image: &long,
                exposure: None,
            },
            HdrInput {
                image: &short,
                exposure: None,
            },
        ],
        &noise,
        &HdrOptions::default(),
    );
    assert!(err.is_err());

    // From EXIF: the exposure time (both have an ISO of 100).
    let mut long_meta = long;
    long_meta.meta.exposure_time_s = Some(0.04);
    long_meta.meta.iso = Some(100);
    let mut short_meta = short;
    short_meta.meta.exposure_time_s = Some(0.01);
    short_meta.meta.iso = Some(100);
    let merged = merge_hdr(
        &[
            HdrInput {
                image: &long_meta,
                exposure: None,
            },
            HdrInput {
                image: &short_meta,
                exposure: None,
            },
        ],
        &noise,
        &HdrOptions::default(),
    )
    .unwrap();
    assert!((merged.image.get(15, 15)[0] - radiance(15, 15)).abs() < 1e-3);
}

#[test]
fn noise_model_recovers_read_and_shot_noise() {
    // variance = a + b * signal, drawn as a Gaussian of that variance (the Gaussian limit of
    // Poisson plus read noise, valid for the 50+ electrons per pixel of these signals).
    let (a_true, b_true) = (1.0e-4_f64, 1.0e-3_f64);
    let mut rng = Lcg(0x5EED_1234);
    let size = 128;
    let mut frame = |mean: &dyn Fn(usize, usize) -> f64| {
        let mut pixels = Vec::with_capacity(size * size);
        for y in 0..size {
            for x in 0..size {
                let m = mean(x, y);
                let sigma = f64::mul_add(b_true, m.max(0.0), a_true).sqrt();
                let mut px = [0.0_f32; 3];
                for slot in &mut px {
                    *slot = to_f32(sigma.mul_add(rng.gauss(), m));
                }
                pixels.push(px);
            }
        }
        LinearImage::from_pixels(size, size, pixels, SourceKind::Raw).unwrap()
    };
    let white_x = frame(&|x, _| 0.05 + 0.85 * x as f64 / 127.0);
    let white_y = frame(&|_, y| 0.05 + 0.85 * y as f64 / 127.0);
    let dark = frame(&|_, _| 0.0);
    let model = estimate_noise(&[&white_x, &white_y, &dark], &NoiseOptions::default()).unwrap();
    for c in 0..3 {
        let (a, b) = (f64::from(model.a[c]), f64::from(model.b[c]));
        assert!((a - a_true).abs() < 0.2 * a_true, "a[{c}] = {a}");
        assert!((b - b_true).abs() < 0.1 * b_true, "b[{c}] = {b}");
    }
    assert!(estimate_noise(&[], &NoiseOptions::default()).is_err());
}

#[test]
fn resample_conserves_the_mean_and_propagates_variance() {
    let (w, h) = (16, 16);
    let mut rng = Lcg(7);
    let values: Vec<[f32; 3]> = (0..w * h)
        .map(|_| [to_f32(rng.unit()), to_f32(rng.unit()), to_f32(rng.unit())])
        .collect();
    let variance = vec![[0.04_f32; 3]; w * h];
    let grid = WorkingGrid::fit([0, 0, 16, 16], 4).unwrap();
    assert_eq!((grid.width, grid.height), (4, 4));
    assert_eq!(grid.scale, 4.0);
    assert_eq!(grid.footprint(1, 2), [4.0, 8.0, 8.0, 12.0]);
    let out = resample(
        &ResampleSource {
            width: w,
            height: h,
            values: &values,
            variance: Some(&variance),
            mask: None,
        },
        &grid,
        &ResampleOptions::default(),
    )
    .unwrap();
    let source_mean: f64 = values.iter().map(|p| f64::from(p[0])).sum::<f64>() / (w * h) as f64;
    let grid_mean: f64 = out.values.iter().map(|p| f64::from(p[0])).sum::<f64>() / 16.0;
    assert!((source_mean - grid_mean).abs() < 1e-6);
    for var in &out.variance {
        assert!((var[1] - 0.04 / 16.0).abs() < 1e-7);
    }
    assert!(out.coverage.iter().all(|&c| (c - 1.0).abs() < 1e-6));
    assert_eq!(out.mask.count(flag::ALL), 0);

    // A saturated source pixel leaves the average of its block.
    let mut mask = PixelMask::new(w, h).expect("a small mask");
    mask.set(0, 0, flag::SATURATED);
    let masked = resample(
        &ResampleSource {
            width: w,
            height: h,
            values: &values,
            variance: Some(&variance),
            mask: Some(&mask),
        },
        &grid,
        &ResampleOptions::default(),
    )
    .unwrap();
    let block: Vec<f64> = (0..4)
        .flat_map(|j| (0..4).map(move |i| (i, j)))
        .filter(|&(i, j)| (i, j) != (0, 0))
        .map(|(i, j)| f64::from(values[j * w + i][0]))
        .collect();
    let want = block.iter().sum::<f64>() / 15.0;
    assert!((f64::from(masked.values[0][0]) - want).abs() < 1e-6);
    assert!((masked.coverage[0] - 15.0 / 16.0).abs() < 1e-6);
    assert!((masked.variance[0][0] - 0.04 / 15.0).abs() < 1e-7);

    // A fractional scale still covers the whole region.
    let odd = WorkingGrid::fit([0, 0, 10, 10], 4).unwrap();
    assert_eq!((odd.width, odd.height), (4, 4));
    assert!((odd.scale - 2.5).abs() < 1e-12);
    assert!(WorkingGrid::fit([3, 3, 3, 9], 4).is_err());
}

#[test]
fn consistency_report_flags_mismatched_exif() {
    let with_meta = |exposure: f64, iso: u32, wb: u16, size: usize| {
        let mut image = LinearImage::filled(size, size, [0.5; 3], SourceKind::Raw).unwrap();
        image.meta = CaptureMeta {
            exposure_time_s: Some(exposure),
            iso: Some(iso),
            white_balance_mode: Some(wb),
            ..CaptureMeta::default()
        };
        image
    };
    let stone = with_meta(0.01, 100, 1, 8);
    let frames = CalibrationFrames {
        white: vec![with_meta(0.02, 200, 0, 8)],
        dark: vec![with_meta(0.01, 100, 1, 8), with_meta(0.01, 100, 1, 6)],
    };
    let (whites, darks) = (frames.white_facts(), frames.dark_facts());
    let report = check_view(&stone, &whites, &darks, &ConsistencyOptions::default());
    let white = FrameRole::White(0);
    assert!(
        report
            .warnings
            .contains(&ConsistencyWarning::ExposureMismatch {
                frame: white,
                stone: 0.01,
                other: 0.02,
            })
    );
    assert!(report.warnings.contains(&ConsistencyWarning::IsoMismatch {
        frame: white,
        stone: 100,
        other: 200,
    }));
    assert!(
        report
            .warnings
            .contains(&ConsistencyWarning::WhiteBalanceMismatch {
                frame: white,
                stone: 1,
                other: 0,
            })
    );
    assert!(report.warnings.contains(&ConsistencyWarning::SizeMismatch {
        frame: FrameRole::Dark(1),
        stone: [8, 8],
        other: [6, 6],
    }));
    // The matching dark frame draws no warning.
    assert!(!report.warnings.iter().any(|w| matches!(
        w,
        ConsistencyWarning::ExposureMismatch {
            frame: FrameRole::Dark(0),
            ..
        } | ConsistencyWarning::IsoMismatch {
            frame: FrameRole::Dark(0),
            ..
        }
    )));
    assert_eq!(report.saturated_fraction, 0.0);

    let mut clipped = stone.clone();
    for pixel in clipped.pixels.iter_mut().take(32) {
        *pixel = [1.0; 3];
    }
    let report = check_view(&clipped, &whites, &darks, &ConsistencyOptions::default());
    assert!((report.saturated_fraction - 0.5).abs() < 1e-6);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| matches!(w, ConsistencyWarning::Saturation { .. }))
    );
    let none = check_view(&stone, &[], &[], &ConsistencyOptions::default());
    assert!(none.warnings.contains(&ConsistencyWarning::NoWhiteFrame));
}

#[test]
fn the_facts_of_a_frame_are_its_size_and_shooting_data() {
    let mut frame = LinearImage::filled(6, 4, [0.5; 3], SourceKind::Raw).unwrap();
    frame.meta.iso = Some(200);
    let facts = frame.facts();
    assert_eq!(facts.size, [6, 4]);
    assert_eq!(facts.meta, frame.meta);
}

#[test]
fn a_photo_above_the_limit_is_refused_with_its_size() {
    assert_eq!(check_photo_size(11_000, 10_000), Ok(()));
    assert_eq!(
        check_photo_size(11_000, 10_001),
        Err(PhotometryError::TooLarge { megapixels: 111 })
    );
    let large = check_photo_size(14_204, 10_652).unwrap_err();
    assert_eq!(large, PhotometryError::TooLarge { megapixels: 151 });
    assert_eq!(
        large.to_string(),
        "the photo has 151 megapixels, at most 110 can be read; save a smaller copy"
    );
    assert!(matches!(
        check_photo_size(usize::MAX, 2),
        Err(PhotometryError::TooLarge { .. })
    ));
}

/// The CRC-32 of a PNG chunk.
#[cfg(feature = "photo-decode")]
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[cfg(feature = "photo-decode")]
#[test]
fn a_photo_above_the_limit_is_refused_before_its_pixels_are_made() {
    use super::{decode::photo_limits, decode_standard_bytes};
    assert_eq!(photo_limits().max_alloc, Some(2_028_435_456));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::new(1, 1))
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("a PNG");
    bytes[16..20].copy_from_slice(&20_000_u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&10_000_u32.to_be_bytes());
    let crc = crc32(&bytes[12..29]);
    bytes[29..33].copy_from_slice(&crc.to_be_bytes());
    assert_eq!(
        decode_standard_bytes(&bytes),
        Err(PhotometryError::TooLarge { megapixels: 200 })
    );
}

#[cfg(all(feature = "photo-decode", not(target_arch = "wasm32")))]
#[test]
fn a_raw_photo_that_is_too_large_is_not_read_as_its_preview() {
    use super::decode::after_raw;
    let preview = || LinearImage::filled(4, 4, [0.5; 3], SourceKind::Rgb8);
    let large = PhotometryError::TooLarge { megapixels: 151 };
    assert_eq!(after_raw(large.clone(), preview), Err(large));
    let refused = PhotometryError::Unsupported("layout".to_owned());
    assert_eq!(after_raw(refused.clone(), preview), preview());
    let missing = || Err(PhotometryError::NoFrames);
    assert_eq!(after_raw(refused.clone(), missing), Err(refused));
}

/// One camera at -Y looking at a 10 mm cube at the origin.
pub(super) fn cube_scene_parts() -> (crate::rough_plan::RoughMesh, RigProfile) {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube is a valid mesh");
    let view = ViewPose::look_at(
        "front",
        DVec3::new(0.0, -150.0, 0.0),
        DVec3::ZERO,
        DVec3::Z,
        Projection::Pinhole { focal_px: 4000.0 },
        [2048, 1536],
    );
    let rig = RigProfile::new("test", vec![view], 1.5168);
    (mesh, rig)
}

#[test]
fn mesh_masks_mark_outline_edge_inclusion_and_ghosts() {
    let (mesh, rig) = cube_scene_parts();
    let scene = Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect("a sound rig");
    let region = stone_region(&scene, 0, 0.1).expect("the cube is in front of the camera");
    assert!(region[0] < 1024 && 1024 < region[2] && region[1] < 768 && 768 < region[3]);
    let grid = WorkingGrid::fit(region, 96).unwrap();
    let (cx, cy) = grid
        .working_coordinates(DVec2::new(1024.0, 768.0))
        .expect("the image center is in the region");
    let (cx, cy) = (to_index(cx), to_index(cy));

    let options = MeshMaskOptions::default();
    let plain = mesh_masks(&scene, 0, &grid, &[], &options).expect("a small mask");
    // The region's corner lies outside the cube's outline; its centre inside, clear of the band.
    assert!(plain.has(0, 0, flag::OUTSIDE_OUTLINE));
    assert!(plain.is_clear(cx, cy));
    assert_eq!(plain.count(flag::INCLUSION), 0);
    // Along the middle row, the last inside pixel is in the edge band and a pixel ten further
    // in is not.
    let last_inside = (0..grid.width)
        .rev()
        .find(|&x| !plain.has(x, cy, flag::OUTSIDE_OUTLINE))
        .expect("some pixel of the row is inside");
    assert!(plain.has(last_inside, cy, flag::EDGE_BAND));
    assert!(!plain.has(last_inside - 10, cy, flag::EDGE_BAND));

    // An inclusion at the cube's centre masks the pixels whose rays pass within its radius.
    let marker = InclusionMarker {
        centre: DVec3::ZERO,
        radius_mm: 1.0,
    };
    let masked = mesh_masks(&scene, 0, &grid, &[marker], &options).expect("a small mask");
    assert!(masked.has(cx, cy, flag::INCLUSION));
    assert!(masked.count(flag::INCLUSION) > 0);
    assert!(masked.count(flag::INCLUSION) < plain.clear_count());
    assert!(!masked.has(last_inside - 10, cy, flag::INCLUSION));

    // Ghosts: every ghost `predict_ghosts` lists inside the grid is flagged.
    let ghosts = predict_ghosts(
        &scene,
        0,
        marker.centre,
        options.max_bounces,
        options.ghost_max_miss_mm,
    );
    for ghost in &ghosts {
        if let Some((gx, gy)) = grid.working_coordinates(DVec2::from_array(ghost.pixel)) {
            assert!(masked.has(to_index(gx), to_index(gy), flag::GHOST));
        }
    }
}

#[test]
fn inclusion_marker_from_shell_reaches_the_shell() {
    let (points, triangles) =
        crate::rough_plan::locate::sphere_shell(DVec3::new(1.0, 2.0, 3.0), 0.5);
    let shell = crate::rough_plan::locate::InclusionShell {
        points,
        triangles,
        margin_mm: 0.3,
    };
    let marker = InclusionMarker::from_shell(&shell).unwrap();
    assert!((marker.centre - DVec3::new(1.0, 2.0, 3.0)).length() < 1e-9);
    assert!(marker.radius_mm >= 0.5 + 0.3);
}

// The encoding variance and the JPEG block-DC error are tested in `tests_encoding`.
