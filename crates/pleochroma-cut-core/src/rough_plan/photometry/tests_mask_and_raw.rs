//! More photometry tests: the HDR merge, the noise floor, the demosaic correlation, the encoding
//! variance, the consistency check, EXIF in TIFF and PNG files, resampling coverage and the
//! holder mask. The helpers are those of `tests`.

use glam::{DVec2, DVec3};

use super::{
    COMPRESSION_SIGMA_ENCODED, CalibrationFrames, CaptureMeta, ConsistencyOptions,
    ConsistencyWarning, FrameFacts, FrameRole, HdrInput, HdrOptions, LinearImage, MeshMaskOptions, NoiseModel,
    NoiseOptions, PhotometryError, PixelMask, ResampleOptions, ResampleSource, SourceKind,
    TransmittanceImage, TransmittanceOptions, ViewCalibration, WorkingGrid, check_view,
    demosaic_bilinear, demosaic_variance_factor, estimate_noise, flag, merge_hdr, merge_hdr_to,
    mesh_masks, mesh_masks_with_holder, parse_image_exif, resample, srgb_to_linear, stone_region,
    tests::{
        Lcg, cube_scene_parts, encoding_variance, exif_tiff_block, image_from, to_f32, to_index,
    },
};
use crate::rough_plan::locate::{Rigid, Scene, box_mesh, trace_pixel};

fn hdr_pair<'a>(
    first: &'a LinearImage,
    second: &'a LinearImage,
    exposures: [f64; 2],
) -> [HdrInput<'a>; 2] {
    [
        HdrInput {
            image: first,
            exposure: Some(exposures[0]),
        },
        HdrInput {
            image: second,
            exposure: Some(exposures[1]),
        },
    ]
}

/// A short exposure that reads zero or below must not outweigh the long one: the weights
/// come from the model at the radiance both exposures predict, not from the noisy sample itself.
#[test]
fn a_dark_short_exposure_does_not_override_the_long_one() {
    let noise = NoiseModel {
        a: [0.0; 3],
        b: [1e-4; 3],
    };
    let long = image_from(2, 2, |_, _, _| 0.002);
    for short_value in [-0.0002_f32, 0.0] {
        let short = image_from(2, 2, |_, _, _| short_value);
        let merged = merge_hdr(
            &hdr_pair(&long, &short, [1.0, 0.25]),
            &noise,
            &HdrOptions::default(),
        )
        .unwrap();
        let got = merged.image.get(0, 0);
        let var = merged.image.variance.as_ref().unwrap()[0];
        for c in 0..3 {
            assert!(
                got[c] > 0.001 && (got[c] - 0.002).abs() < 0.0009,
                "short {short_value}: {got:?}"
            );
            assert!(
                var[c] > 1e-8,
                "the variance is not declared nearly exact: {var:?}"
            );
        }
    }
}

/// The merge is in the units of the exposure the white frames were shot at, and the
/// transmittance divides by the white frame without looking at exposure.
#[test]
fn the_merge_is_scaled_to_the_reference_exposure() {
    let (w, h) = (4, 4);
    let radiance = |x: usize, y: usize| 0.01 * (1 + x + 4 * y) as f32;
    let first = image_from(w, h, |x, y, _| radiance(x, y));
    let second = image_from(w, h, |x, y, _| radiance(x, y) * 4.0);
    let noise = NoiseModel {
        a: [1e-8; 3],
        b: [1e-6; 3],
    };
    let inputs = hdr_pair(&first, &second, [1.0, 4.0]);
    let options = HdrOptions::default();
    let at_first = merge_hdr_to(&inputs, &noise, &options, 0).unwrap();
    let at_longest = merge_hdr(&inputs, &noise, &options).unwrap();
    assert!(merge_hdr_to(&inputs, &noise, &options, 2).is_err());
    for y in 0..h {
        for x in 0..w {
            let want = radiance(x, y);
            assert!((at_first.image.get(x, y)[0] - want).abs() < 1e-5 * want.max(1.0));
            assert!(4.0_f32.mul_add(-want, at_longest.image.get(x, y)[0]).abs() < 1e-5);
        }
    }
    // Divided by a white frame shot at exposure 1, only the first one gives the transmittance.
    let white = image_from(w, h, |_, _, _| 0.5);
    let calibration = ViewCalibration::from_parts(
        CalibrationFrames {
            white: vec![white],
            dark: Vec::new(),
        },
        noise,
    )
    .unwrap();
    let right = calibration
        .transmittance(&at_first.image, &TransmittanceOptions::default())
        .unwrap();
    let wrong = calibration
        .transmittance(&at_longest.image, &TransmittanceOptions::default())
        .unwrap();
    let want = radiance(3, 3) / 0.5;
    assert!((right.values[15][0] - want).abs() < 1e-4);
    assert!(4.0_f32.mul_add(-want, wrong.values[15][0]).abs() < 1e-3);
}

/// Exposures that were given and exposures read from the EXIF data have no common unit,
/// and the f-number counts when every input has one.
#[test]
fn hdr_exposure_units_are_not_mixed_and_the_aperture_counts() {
    let noise = NoiseModel {
        a: [1e-8; 3],
        b: [1e-6; 3],
    };
    let mut first = image_from(2, 2, |_, _, _| 0.1);
    first.meta.exposure_time_s = Some(0.01);
    first.meta.iso = Some(100);
    first.meta.f_number = Some(2.8);
    let mut second = image_from(2, 2, |_, _, _| 0.025);
    second.meta.exposure_time_s = Some(0.01);
    second.meta.iso = Some(100);
    second.meta.f_number = Some(5.6);
    let from_exif = [
        HdrInput {
            image: &first,
            exposure: None,
        },
        HdrInput {
            image: &second,
            exposure: None,
        },
    ];
    let merged = merge_hdr(&from_exif, &noise, &HdrOptions::default()).unwrap();
    assert!((merged.exposures[0] / merged.exposures[1] - 4.0).abs() < 1e-9);
    assert!((merged.image.get(0, 0)[0] - 0.1).abs() < 1e-5);
    let mixed = [
        HdrInput {
            image: &first,
            exposure: Some(1.0),
        },
        HdrInput {
            image: &second,
            exposure: None,
        },
    ];
    assert!(matches!(
        merge_hdr(&mixed, &noise, &HdrOptions::default()),
        Err(PhotometryError::Invalid(_))
    ));
}

/// A fit through the origin (a negative intercept) keeps the quantisation of the coded
/// frames as the signal-independent variance instead of zero.
#[test]
fn the_noise_floor_is_positive_for_a_shot_noise_only_sensor() {
    let b_true = 1.0e-3_f64;
    let mut rng = Lcg(0x000F_100A);
    let size = 64;
    let mut frame = |level: f64| {
        let mut pixels = Vec::with_capacity(size * size);
        for y in 0..size {
            for x in 0..size {
                let mean = level * (0.5 + (x + y) as f64 / (2.0 * size as f64));
                let sigma = (b_true * mean).sqrt();
                let mut px = [0.0_f32; 3];
                for slot in &mut px {
                    *slot = to_f32(sigma.mul_add(rng.gauss(), mean));
                }
                pixels.push(px);
            }
        }
        LinearImage::from_pixels(size, size, pixels, SourceKind::Raw).unwrap()
    };
    let frames = [frame(0.2), frame(0.4), frame(0.8)];
    let refs: Vec<&LinearImage> = frames.iter().collect();
    let model = estimate_noise(&refs, &NoiseOptions::default()).unwrap();
    for (c, a) in model.a.iter().enumerate() {
        assert!(*a >= 1.9e-11, "a[{c}] = {a}");
    }
}

/// The variance of an area mean of demosaiced noise is larger than independent pixels give,
/// by the factor the working grid applies.
#[test]
fn the_demosaic_factor_matches_the_variance_of_area_means_of_demosaiced_noise() {
    let (w, h) = (256, 256);
    let mut rng = Lcg(0x00DE_A105);
    let plane: Vec<f32> = (0..w * h).map(|_| to_f32(rng.gauss())).collect();
    let pixels = demosaic_bilinear(&plane, w, h, &[[0, 1], [1, 2]]);
    let block = 8;
    for c in [0_usize, 1] {
        // What the noise estimator sees: the variance of one demosaiced pixel.
        let per_pixel =
            pixels.iter().map(|p| f64::from(p[c]).powi(2)).sum::<f64>() / pixels.len() as f64;
        let mut squares = Vec::new();
        for by in 1..h / block - 1 {
            for bx in 1..w / block - 1 {
                let mut sum = 0.0;
                for y in by * block..(by + 1) * block {
                    for x in bx * block..(bx + 1) * block {
                        sum += f64::from(pixels[y * w + x][c]);
                    }
                }
                squares.push((sum / (block * block) as f64).powi(2));
            }
        }
        let sample = squares.iter().sum::<f64>() / squares.len() as f64;
        let ratio = sample / (per_pixel / (block * block) as f64);
        let factor = demosaic_variance_factor(c, block as f64);
        assert!(
            ratio > 2.5,
            "channel {c}: the area mean is not independent: {ratio}"
        );
        assert!(
            (ratio / factor - 1.0).abs() < 0.3,
            "channel {c}: measured {ratio}, factor {factor}"
        );
    }
    assert!((demosaic_variance_factor(0, 1.0) - 1.0).abs() < 1e-12);
}

/// The tolerances of the demosaic-factor test above are checked against an exact
/// reference that needs no random draw. Demosaicing is linear, so the weight of every sensor
/// sample on the sum of an 8 by 8 block comes from one impulse each; the variance of the block
/// mean for unit sample variance is the sum of their squares over 64 squared, the independent
/// one is the mean per-pixel variance over 64. By hand (weights 1 and 1/2 per axis for red and
/// blue, 1 and 1/4 across for green) the ratios are 210.25 / 36 for red and blue and 114.25 / 40
/// for green. The closed-form factor is an approximation of those (about 3 and 6 percent low),
/// well inside the 30 percent the sampled test allows around it.
#[test]
fn the_demosaic_factor_is_close_to_the_exact_ratio_of_a_block_mean() {
    let (w, h, block) = (24_usize, 24_usize, 8_usize);
    let colours = [[0, 1], [1, 2]];
    let mut weight_squares = [0.0_f64; 3];
    let mut pixel_squares = [0.0_f64; 3];
    for sample in 0..w * h {
        let mut plane = vec![0.0_f32; w * h];
        plane[sample] = 1.0;
        let pixels = demosaic_bilinear(&plane, w, h, &colours);
        for c in 0..3 {
            let mut sum = 0.0_f64;
            for y in 8..8 + block {
                for x in 8..8 + block {
                    let value = f64::from(pixels[y * w + x][c]);
                    sum += value;
                    pixel_squares[c] = value.mul_add(value, pixel_squares[c]);
                }
            }
            weight_squares[c] = sum.mul_add(sum, weight_squares[c]);
        }
    }
    let n = (block * block) as f64;
    let expected = [210.25 / 36.0, 114.25 / 40.0, 210.25 / 36.0];
    for c in 0..3 {
        let exact = (weight_squares[c] / (n * n)) / (pixel_squares[c] / n / n);
        assert!(
            (exact - expected[c]).abs() < 1e-5,
            "channel {c}: exact ratio {exact}, by hand {}",
            expected[c]
        );
        let factor = demosaic_variance_factor(c, block as f64);
        assert!(
            (factor / exact - 1.0).abs() < 0.1,
            "channel {c}: factor {factor}, exact ratio {exact}"
        );
    }
}

/// The working grid applies that factor to a demosaiced stone and to no other.
#[test]
fn a_demosaiced_stone_carries_the_factor_onto_the_working_grid() {
    let (w, h) = (16_usize, 16_usize);
    let make = |demosaiced: bool| TransmittanceImage {
        width: w,
        height: h,
        values: vec![[0.5; 3]; w * h],
        variance: vec![[1e-4; 3]; w * h],
        block_variance: None,
        mask: PixelMask::new(w, h).expect("a small mask"),
        demosaiced,
    };
    let grid = WorkingGrid {
        width: 2,
        height: 2,
        origin: [0.0, 0.0],
        scale: 8.0,
    };
    let options = ResampleOptions::default();
    let plain = make(false).to_working(&grid, &options).unwrap();
    let corrected = make(true).to_working(&grid, &options).unwrap();
    for c in 0..3 {
        let want = f64::from(plain.variance[0][c]) * demosaic_variance_factor(c, 8.0);
        let got = f64::from(corrected.variance[0][c]);
        assert!(
            (got - want).abs() <= 1e-4 * want,
            "channel {c}: {got} vs {want}"
        );
    }
    assert!(corrected.variance[0][0] > 4.0 * plain.variance[0][0]);
}

/// A code of an 8-bit source takes its slope from the table, and a block-DC sigma of zero
/// leaves no variance.
#[test]
fn the_encoding_variance_of_an_8bit_code_follows_its_exact_slope() {
    let encoded = 128.0_f32 / 255.0;
    let value = srgb_to_linear(encoded);
    let slope = 2.4_f32 / 1.055 * ((encoded + 0.055) / 1.055).powf(1.4);
    let step = 1.0_f32 / 255.0;
    let expected = slope
        * slope
        * COMPRESSION_SIGMA_ENCODED.mul_add(COMPRESSION_SIGMA_ENCODED, step * step / 12.0);
    let found = encoding_variance(SourceKind::Rgb8, true, value);
    assert!(
        (found - expected).abs() <= 1e-4 * expected,
        "found {found}, expected {expected}"
    );
    // The dark end is linear: slope 1 / 12.92.
    let dark = encoding_variance(SourceKind::Rgb8, true, 0.001);
    let dark_expected = (1.0_f32 / 12.92).powi(2)
        * COMPRESSION_SIGMA_ENCODED.mul_add(COMPRESSION_SIGMA_ENCODED, step * step / 12.0);
    assert!((dark - dark_expected).abs() <= 1e-4 * dark_expected);
    assert_eq!(
        super::srgb::block_dc_variance(SourceKind::Rgb8, true, 0.3, 0.0),
        0.0
    );
}

/// An automatic white balance on a non-linear source, a camera that differs and a stone
/// photo without shooting data are reported.
#[test]
fn the_consistency_check_reports_automatic_white_balance_cameras_and_a_bare_stone() {
    let shot = |model: &str| {
        let mut image = LinearImage::filled(8, 8, [0.5; 3], SourceKind::Rgb8).unwrap();
        image.meta = CaptureMeta {
            exposure_time_s: Some(0.01),
            iso: Some(100),
            white_balance_mode: Some(0),
            camera_make: Some("Maker".to_owned()),
            camera_model: Some(model.to_owned()),
            ..CaptureMeta::default()
        };
        image
    };
    let stone = shot("A1");
    let frames = CalibrationFrames {
        white: vec![shot("B2")],
        dark: Vec::new(),
    };
    let whites = frames.white_facts();
    let report = check_view(&stone, &whites, &[], &ConsistencyOptions::default());
    assert!(
        report
            .warnings
            .contains(&ConsistencyWarning::AutomaticWhiteBalance)
    );
    assert!(
        report
            .warnings
            .contains(&ConsistencyWarning::CameraMismatch {
                frame: FrameRole::White(0),
                stone: "Maker A1".to_owned(),
                other: "Maker B2".to_owned(),
            })
    );
    // A RAW stone photo is linear: the white balance mode matters not, and without shooting data
    // the stone photo itself is named, not each frame.
    let bare = LinearImage::filled(8, 8, [0.5; 3], SourceKind::Raw).unwrap();
    let report = check_view(&bare, &whites, &[], &ConsistencyOptions::default());
    assert!(
        report
            .warnings
            .contains(&ConsistencyWarning::MissingExif { frame: None })
    );
    assert!(!report.warnings.iter().any(|w| matches!(
        w,
        ConsistencyWarning::MissingExif { frame: Some(_) }
            | ConsistencyWarning::AutomaticWhiteBalance
    )));
}

/// A frame shot with the camera turned (another EXIF orientation) is reported, one with
/// the same orientation, or without the tag, is not.
#[test]
fn a_frame_shot_with_another_orientation_is_reported() {
    let shot = |orientation: Option<u16>| {
        let mut image = LinearImage::filled(8, 8, [0.5; 3], SourceKind::Raw).unwrap();
        image.meta = CaptureMeta {
            exposure_time_s: Some(0.01),
            iso: Some(100),
            orientation,
            ..CaptureMeta::default()
        };
        image
    };
    let stone = shot(Some(1));
    let check = |white: LinearImage| {
        check_view(
            &stone,
            &[white.facts()],
            &[],
            &ConsistencyOptions::default(),
        )
    };
    assert!(
        check(shot(Some(6)))
            .warnings
            .contains(&ConsistencyWarning::OrientationMismatch {
                frame: FrameRole::White(0),
                stone: 1,
                other: 6,
            })
    );
    for same in [Some(1), None] {
        assert!(
            !check(shot(same))
                .warnings
                .iter()
                .any(|w| matches!(w, ConsistencyWarning::OrientationMismatch { .. })),
            "{same:?}"
        );
    }
}

/// The orientation tag of the first IFD is read.
#[test]
fn the_exif_orientation_is_read_from_the_first_ifd() {
    let mut tiff = Vec::new();
    tiff.extend(*b"II");
    tiff.extend(42_u16.to_le_bytes());
    tiff.extend(8_u32.to_le_bytes());
    tiff.extend(1_u16.to_le_bytes());
    tiff.extend(0x0112_u16.to_le_bytes());
    tiff.extend(3_u16.to_le_bytes());
    tiff.extend(1_u32.to_le_bytes());
    tiff.extend(6_u32.to_le_bytes());
    tiff.extend(0_u32.to_le_bytes());
    assert_eq!(parse_image_exif(&tiff).orientation, Some(6));
    assert_eq!(parse_image_exif(&exif_tiff_block()).orientation, None);
}

/// The shooting data of a TIFF file and of a PNG `eXIf` chunk are read like a JPEG's.
#[test]
fn exif_is_read_from_tiff_and_png_files_too() {
    let tiff = exif_tiff_block();
    let from_tiff = parse_image_exif(&tiff);
    assert_eq!(from_tiff.exposure_time_s, Some(0.008));
    assert_eq!(from_tiff.iso, Some(400));
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let chunk = |kind: &[u8; 4], data: &[u8]| {
        let mut bytes = u32::try_from(data.len())
            .expect("a small chunk")
            .to_be_bytes()
            .to_vec();
        bytes.extend(kind);
        bytes.extend(data);
        bytes.extend([0_u8; 4]);
        bytes
    };
    png.extend(chunk(b"IHDR", &[0; 13]));
    png.extend(chunk(b"eXIf", &tiff));
    png.extend(chunk(b"IEND", &[]));
    assert_eq!(parse_image_exif(&png), from_tiff);
    assert_eq!(parse_image_exif(&[1, 2, 3]), CaptureMeta::default());
}

/// A working pixel that is mostly excluded is flagged under the default coverage.
#[test]
fn a_mostly_excluded_working_pixel_is_flagged_by_default() {
    let (w, h) = (16, 16);
    let values = vec![[0.5_f32; 3]; w * h];
    let mut mask = PixelMask::new(w, h).expect("a small mask");
    // Six of the sixteen pixels of the first 4 x 4 block: a valid share of 0.625.
    for (x, y) in [(0, 0), (1, 0), (2, 0), (3, 0), (0, 1), (1, 1)] {
        mask.set(x, y, flag::SATURATED);
    }
    let grid = WorkingGrid::fit([0, 0, 16, 16], 4).unwrap();
    let out = resample(
        &ResampleSource {
            width: w,
            height: h,
            values: &values,
            variance: None,
            mask: Some(&mask),
        },
        &grid,
        &ResampleOptions::default(),
    )
    .unwrap();
    assert!((out.coverage[0] - 0.625).abs() < 1e-6);
    assert!(out.mask.has(0, 0, flag::SATURATED));
    assert!(out.mask.is_clear(1, 0));
}

/// A holder between the camera and the stone hides it: those pixels are flagged.
#[test]
fn a_holder_in_front_of_the_stone_flags_the_pixels_it_hides() {
    let (mesh, rig) = cube_scene_parts();
    let scene = Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect("a sound rig");
    let region = stone_region(&scene, 0, 0.1).expect("the cube is in front of the camera");
    let grid = WorkingGrid::fit(region, 96).unwrap();
    let (cx, cy) = grid
        .working_coordinates(DVec2::new(1024.0, 768.0))
        .expect("the image center is in the region");
    let (cx, cy) = (to_index(cx), to_index(cy));
    let options = MeshMaskOptions::default();
    let holder = box_mesh(DVec3::splat(2.0))
        .expect("a box")
        .translated(DVec3::new(0.0, -80.0, 0.0))
        .expect("a moved box");
    let free = mesh_masks_with_holder(&scene, 0, &grid, &[], &options, None).unwrap();
    let held = mesh_masks_with_holder(&scene, 0, &grid, &[], &options, Some(&holder)).unwrap();
    assert_eq!(free, mesh_masks(&scene, 0, &grid, &[], &options).unwrap());
    assert!(!free.has(cx, cy, flag::HOLDER));
    assert!(held.has(cx, cy, flag::HOLDER));
    assert!(
        !held.has(0, 0, flag::HOLDER),
        "outside the outline stays outside"
    );
}

/// The mask's holder flag is the verdict of `RoughMesh::blocks_ray` (one grazing
/// convention with the forward model): through the public `mesh_masks_with_holder`, every
/// pixel carries `flag::HOLDER` exactly when `blocks_ray` says the ray from the camera is
/// stopped before the stone's entry point, for holders that stand clear, cut some pixels and
/// stand on the entry of the centre pixel.
#[test]
fn the_mask_holder_flag_is_what_blocks_ray_says_for_every_pixel() {
    let (mesh, rig) = cube_scene_parts();
    let scene = Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect("a sound rig");
    let region = stone_region(&scene, 0, 0.1).expect("the cube is in front of the camera");
    let grid = WorkingGrid::fit(region, 24).unwrap();
    let options = MeshMaskOptions::default();
    let pose = &scene.rig().views[0];
    let centre = grid.centre(grid.width / 2, grid.height / 2);
    let entry = trace_pixel(&scene, 0, centre, 0)
        .expect("the centre pixel hits")
        .entry;
    let stand = scene.alignment().to_rig(entry);
    let holders = [
        box_mesh(DVec3::splat(2.0))
            .expect("a box")
            .translated(DVec3::new(0.0, -80.0, 0.0))
            .expect("a moved box"),
        box_mesh(DVec3::splat(3.0))
            .expect("a box")
            .translated(DVec3::new(0.0, -70.0, 0.0))
            .expect("a moved box"),
        // A box whose centre is the entry point: the ray starts inside it and meets the stone
        // at a point inside the holder.
        box_mesh(DVec3::splat(0.5))
            .expect("a box")
            .translated(stand)
            .expect("a moved box"),
    ];
    let mut blocked_any = false;
    for holder in &holders {
        let held = mesh_masks_with_holder(&scene, 0, &grid, &[], &options, Some(holder)).unwrap();
        for y in 0..grid.height {
            for x in 0..grid.width {
                let pixel = grid.centre(x, y);
                let Ok(path) = trace_pixel(&scene, 0, pixel, 0) else {
                    assert!(!held.has(x, y, flag::HOLDER), "outside pixel {x},{y}");
                    continue;
                };
                let (o, d) = pose.pixel_ray(pixel);
                let to_stone = (scene.alignment().to_rig(path.entry) - o).dot(d);
                let expected = holder.blocks_ray(o, d, to_stone);
                blocked_any |= expected;
                assert_eq!(held.has(x, y, flag::HOLDER), expected, "pixel {x},{y}");
            }
        }
    }
    assert!(blocked_any, "some pixel must be hidden by a holder");
}

/// A profile whose tag offsets and table counts point far outside it is read without a
/// panic and without a verdict of "linear".
#[test]
fn a_hostile_icc_profile_is_not_linear_and_does_not_panic() {
    let tag_table = |offset: u32| {
        let mut profile = vec![0_u8; 128];
        profile.extend(1_u32.to_be_bytes());
        profile.extend(*b"rTRC");
        profile.extend(offset.to_be_bytes());
        profile.extend(0_u32.to_be_bytes());
        profile
    };
    // The tag offset is the largest a 32-bit file offset can be.
    assert!(!super::icc_is_linear(&tag_table(u32::MAX)));
    // A `curv` tag that claims four billion entries and holds none.
    let mut profile = tag_table(144);
    profile.extend(*b"curv");
    profile.extend(0_u32.to_be_bytes());
    profile.extend(u32::MAX.to_be_bytes());
    assert!(!super::icc_is_linear(&profile));
}

/// A panic inside the RAW decode (rawler has `panic!` paths for damaged files) comes back
/// as `PhotometryError::Decode`; a decode that does not panic keeps its own result. Without
/// the guard in `contain_panics` the first call would unwind through this test.
#[cfg(all(feature = "photo-decode", not(target_arch = "wasm32")))]
#[test]
fn a_panic_inside_the_raw_decode_becomes_a_decode_error() {
    let caught = super::raw::contain_panics(|| panic!("a damaged file reached a panic path"));
    assert!(
        matches!(caught, Err(PhotometryError::Decode(_))),
        "{caught:?}"
    );
    let refused = super::raw::contain_panics(|| Err(PhotometryError::NoFrames));
    assert_eq!(refused, Err(PhotometryError::NoFrames));
    let fine = super::raw::contain_panics(|| LinearImage::filled(1, 1, [0.5; 3], SourceKind::Raw));
    assert!(fine.is_ok());
}

/// Damaged files of a RAW name give an error from both entry points (the guard above
/// and rawler's own refusals together).
#[cfg(all(feature = "photo-decode", not(target_arch = "wasm32")))]
#[test]
fn a_damaged_raw_file_is_an_error_and_not_a_panic() {
    let dir = std::env::temp_dir().join(format!("photometry-raw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty.dng", Vec::new()),
        ("noise.dng", (0..=255_u8).cycle().take(4096).collect()),
    ];
    // A TIFF header whose first IFD offset points past the end of the file.
    let mut header = b"II".to_vec();
    header.extend(42_u16.to_le_bytes());
    header.extend(u32::MAX.to_le_bytes());
    cases.push(("offset.dng", header.clone()));
    // The same header with a one-entry IFD cut off in the middle.
    let mut cut = b"II".to_vec();
    cut.extend(42_u16.to_le_bytes());
    cut.extend(8_u32.to_le_bytes());
    cut.extend(1_u16.to_le_bytes());
    cut.extend([0xFE, 0x00, 0x04]);
    cases.push(("cut.dng", cut));
    for (name, bytes) in cases {
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("a scratch file");
        assert!(
            super::decode_raw_file(&path).is_err(),
            "{name} must not decode"
        );
        assert!(super::decode_file(&path).is_err(), "{name} must not decode");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A mask whose size overflows is refused with a typed error, and so is a resample onto
/// a grid whose pixel count overflows. A mask that fits the multiplication but cannot be
/// allocated is an error too, not the `capacity overflow` panic of `vec![0; count]`
/// (`usize::MAX` x 1 panicked before).
#[test]
fn a_mask_too_large_to_allocate_is_an_error_not_a_panic() {
    assert!(matches!(
        PixelMask::new(usize::MAX, 1),
        Err(PhotometryError::Invalid(_))
    ));
    assert!(matches!(
        PixelMask::new(1, usize::MAX),
        Err(PhotometryError::Invalid(_))
    ));
}

/// The masks of an image and of another mask have the size of their source and are all
/// clear, with no size to check.
#[test]
fn a_mask_made_from_an_image_has_its_size() {
    let image = LinearImage::from_pixels(5, 3, vec![[0.5; 3]; 15], SourceKind::Raw).unwrap();
    let mut mask = image.clear_mask();
    assert_eq!((mask.width(), mask.height(), mask.bits().len()), (5, 3, 15));
    assert!(mask.bits().iter().all(|&b| b == 0));
    mask.set(4, 2, flag::USER);
    let like = PixelMask::cleared_like(&mask);
    assert_eq!((like.width(), like.height(), like.bits().len()), (5, 3, 15));
    assert!(like.bits().iter().all(|&b| b == 0));
    assert_eq!(like, image.clear_mask());
}

/// A mask size that overflows is refused with a typed error, and so is a resample onto a
/// grid whose pixel count overflows.
#[test]
fn a_mask_size_that_overflows_is_refused() {
    assert!(matches!(
        PixelMask::new(usize::MAX, 2),
        Err(PhotometryError::Invalid(_))
    ));
    assert_eq!(PixelMask::new(3, 2).unwrap().bits(), [0_u8; 6]);
    let values = vec![[0.5_f32; 3]; 4];
    let grid = WorkingGrid {
        width: usize::MAX / 2 + 1,
        height: 2,
        origin: [0.0, 0.0],
        scale: 1.0,
    };
    let source = ResampleSource {
        width: 2,
        height: 2,
        values: &values,
        variance: None,
        mask: None,
    };
    assert!(matches!(
        resample(&source, &grid, &ResampleOptions::default()),
        Err(PhotometryError::Invalid(_))
    ));
}

/// The mean frames are averaged when the calibration is built, and they are those of its
/// frames.
#[test]
fn a_calibration_keeps_the_mean_frames_of_its_frames() {
    let noise = NoiseModel {
        a: [1e-6; 3],
        b: [1e-5; 3],
    };
    let frames = CalibrationFrames {
        white: vec![
            image_from(4, 4, |x, _, _| 0.01_f32.mul_add(x as f32, 0.2)),
            image_from(4, 4, |x, _, _| 0.01_f32.mul_add(x as f32, 0.4)),
        ],
        dark: Vec::new(),
    };
    let calibration = ViewCalibration::from_parts(frames.clone(), noise).unwrap();
    let (white, n_white) = calibration.mean_white();
    assert_eq!(n_white, 2);
    for (i, pixel) in white.pixels.iter().enumerate() {
        let expected = 0.01_f32.mul_add((i % 4) as f32, 0.3);
        assert!(
            pixel.iter().all(|v| (v - expected).abs() < 1e-6),
            "{pixel:?}"
        );
    }
    let (dark, n_dark) = calibration.mean_dark();
    assert_eq!(n_dark, 1, "no dark frame counts as one");
    assert!(
        dark.pixels.iter().all(|p| *p == [0.0; 3]),
        "an all-zero dark frame"
    );
    // The two white frames average to 0.3 + 0.01 x; x averages 1.5 over the four columns.
    for channel in calibration.mean_signal_rgb() {
        assert!((channel - 0.315).abs() < 1e-5, "{channel}");
    }
    let facts: Vec<_> = frames.white.iter().map(LinearImage::facts).collect();
    assert_eq!(calibration.white_frames(), facts);
    assert_eq!(calibration.dark_frames(), [] as [FrameFacts; 0]);
    assert!(
        ViewCalibration::from_parts(CalibrationFrames::default(), noise).is_err(),
        "a calibration without a white frame is refused"
    );
}
