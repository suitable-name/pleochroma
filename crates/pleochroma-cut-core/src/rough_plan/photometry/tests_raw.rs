//! Tests of `linear_from_raw` on RAW images made in memory: a decoded `RawImage` has
//! public fields, so no camera file is needed. The values are chosen so that the expected image
//! follows from the recipe in the module doc of `raw.rs` by hand.

use std::io::Cursor;

use pleochroma::cast::{f32_to_u16, f32_to_usize};
use rawler::{
    CFA,
    cfa::PlaneColor,
    decoders::Camera,
    dng::{
        CropMode, DNG_VERSION_V1_4, DngCompression, DngPhotometricConversion, writer::DngWriter,
    },
    imgop::{Dim2, Point, Rect, xyz::Illuminant},
    rawimage::{
        BlackLevel, CFAConfig, RawImage, RawImageData, RawPhotometricInterpretation, WhiteLevel,
    },
    rawsource::RawSource,
};

use super::{
    LinearImage, PhotometryError, SourceKind,
    raw::{contain_panics, decode_raw_source, linear_from_raw},
};
use crate::rough_plan::camera_spectral::{CameraResponse, MatrixXyzWhite};

/// A decoded image of `width` x `height` pixels with `cpp` samples each, made in memory.
fn raw(
    (width, height, cpp): (usize, usize, usize),
    data: Vec<u16>,
    photometric: RawPhotometricInterpretation,
    black: BlackLevel,
    white: WhiteLevel,
) -> RawImage {
    let mut image = RawImage::new_with_data(
        Camera::new(),
        RawImageData::Integer(data),
        width * cpp,
        height,
        cpp,
        [1.0; 4],
        photometric,
        Some(black),
        Some(white),
        false,
    );
    image.color_matrix.insert(
        Illuminant::D65,
        vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
    );
    image
}

fn bayer(pattern: &str) -> RawPhotometricInterpretation {
    RawPhotometricInterpretation::Cfa(CFAConfig::new(&CFA::new(pattern), &PlaneColor::new("RGB")))
}

/// A mosaic of 4 x 4 pixels with the pattern `pattern`, in which every sample sits at the
/// fraction `k` of its own position's range (black `[64, 128, 192, 256]` by position, white =
/// black + 1024), `k` taken from the color of the sample.
fn mosaic(pattern: &str, k: [f32; 3]) -> RawImage {
    let cfa = CFA::new(pattern);
    let black = [64_u16, 128, 192, 256];
    let mut data = Vec::new();
    for y in 0..4 {
        for x in 0..4 {
            let position = (y & 1) * 2 + (x & 1);
            let fraction = k[cfa.color_at(y & 1, x & 1)];
            data.push(black[position] + f32_to_u16(1024.0 * fraction));
        }
    }
    raw(
        (4, 4, 1),
        data,
        bayer(pattern),
        BlackLevel::new(&black, 2, 2, 1),
        WhiteLevel::new(black.map(|b| u32::from(b) + 1024).to_vec()),
    )
}

fn assert_all_pixels(image: &LinearImage, want: [f32; 3], what: &str) {
    for (i, pixel) in image.pixels.iter().enumerate() {
        for c in 0..3 {
            assert!(
                (pixel[c] - want[c]).abs() < 1e-6,
                "{what}: pixel {i} channel {c} is {}, expected {}",
                pixel[c],
                want[c]
            );
        }
    }
}

/// Every mosaic position is scaled with its own black and white level: a sample a
/// fraction k of the way from its position's black to its position's white scales to k at every
/// position, so all pixels come out as the three fractions. Levels read with x and y swapped, or
/// one level for all positions, give other values.
#[test]
fn each_mosaic_position_is_scaled_with_its_own_levels() {
    let image = linear_from_raw(&mosaic("RGGB", [0.25, 0.5, 0.75])).unwrap();
    assert_eq!((image.width, image.height), (4, 4));
    assert_all_pixels(&image, [0.25, 0.5, 0.75], "RGGB");
}

/// The color of a position comes from the pattern, whichever corner the red pixel is in.
#[test]
fn the_color_of_a_position_comes_from_the_cfa() {
    for pattern in ["GBRG", "BGGR", "GRBG"] {
        let image = linear_from_raw(&mosaic(pattern, [0.25, 0.5, 0.75])).unwrap();
        assert_all_pixels(&image, [0.25, 0.5, 0.75], pattern);
    }
}

/// Data that already holds three colors per pixel is scaled per channel with that
/// channel's levels; one sample per pixel fills all three channels; the file's color data and
/// the flags of the image come along.
#[test]
fn three_color_data_is_scaled_per_channel() {
    let data = vec![35, 120, 255, 110, 220, 330, 60, 120, 180, 10, 20, 30];
    let rgb = raw(
        (2, 2, 3),
        data,
        RawPhotometricInterpretation::LinearRaw,
        BlackLevel::new(&[10_u16, 20, 30], 1, 1, 3),
        WhiteLevel::new(vec![110, 220, 330]),
    );
    let image = linear_from_raw(&rgb).unwrap();
    let want = [
        [0.25, 0.5, 0.75],
        [1.0, 1.0, 1.0],
        [0.5, 0.5, 0.5],
        [0.0, 0.0, 0.0],
    ];
    for (i, pixel) in image.pixels.iter().enumerate() {
        for c in 0..3 {
            assert!(
                (pixel[c] - want[i][c]).abs() < 1e-6,
                "pixel {i} channel {c}"
            );
        }
    }
    assert!(!image.demosaiced);
    assert!(!image.non_linear_source);
    assert_eq!(image.source, SourceKind::Raw);
    let colour = image.colour.expect("the file's color data");
    for (row, line) in colour.camera_to_xyz.iter().enumerate() {
        for (col, &value) in line.iter().enumerate() {
            let identity = if row == col { 1.0 } else { 0.0 };
            assert!(
                (value - identity).abs() < 1e-6,
                "camera_to_xyz[{row}][{col}] = {value}"
            );
        }
    }

    let grey = raw(
        (2, 1, 1),
        vec![30, 90],
        RawPhotometricInterpretation::BlackIsZero,
        BlackLevel::new(&[10_u16], 1, 1, 1),
        WhiteLevel::new(vec![110]),
    );
    let image = linear_from_raw(&grey).unwrap();
    for (pixel, want) in image.pixels.iter().zip([0.2_f32, 0.8]) {
        assert!(pixel.iter().all(|v| (v - want).abs() < 1e-6), "{pixel:?}");
    }
    assert!(!image.demosaiced);
    assert!(
        linear_from_raw(&mosaic("RGGB", [0.5; 3]))
            .unwrap()
            .demosaiced
    );
}

/// From the bytes of a DNG file to a camera response: the matrix of the file, D65 before A,
/// inverted, and nothing set by hand after the decoding.
#[test]
fn a_dng_file_gives_the_camera_matrix_it_carries() {
    let d65 = [0.7_f32, -0.2, -0.05, -0.4, 1.2, 0.25, -0.05, 0.15, 0.6];
    let mut image = raw(
        (64, 64, 1),
        vec![1000; 64 * 64],
        bayer("RGGB"),
        BlackLevel::new(&[64_u16], 1, 1, 1),
        WhiteLevel::new(vec![4095]),
    );
    image.color_matrix.clear();
    image.color_matrix.insert(
        Illuminant::A,
        vec![1.2, -0.3, -0.1, -0.4, 1.3, 0.1, 0.0, 0.2, 0.7],
    );
    image.color_matrix.insert(Illuminant::D65, d65.to_vec());

    let mut bytes = Vec::new();
    let mut dng = DngWriter::new(Cursor::new(&mut bytes), DNG_VERSION_V1_4).unwrap();
    let mut frame = dng.subframe_on_root(0);
    frame
        .raw_image(
            &image,
            CropMode::None,
            DngCompression::Uncompressed,
            DngPhotometricConversion::Original,
            1,
        )
        .unwrap();
    frame.finalize().unwrap();
    dng.load_base_tags(&image).unwrap();
    dng.close().unwrap();

    let decoded = decode_raw_source(&RawSource::new_from_slice(&bytes)).unwrap();
    assert_eq!((decoded.width, decoded.height), (64, 64));
    let matrix = decoded
        .colour
        .expect("the matrix of the file")
        .camera_to_xyz;
    assert!(matrix.iter().flatten().all(|value| value.is_finite()));
    assert!(matrix.iter().all(|line| line[3].abs() < f32::EPSILON));
    for (row, forward) in d65.as_chunks::<3>().0.iter().enumerate() {
        for column in 0..3 {
            let product: f32 = forward
                .iter()
                .zip(&matrix)
                .map(|(factor, line)| factor * line[column])
                .sum();
            let identity = if row == column { 1.0 } else { 0.0 };
            assert!(
                (product - identity).abs() < 0.002,
                "product[{row}][{column}] = {product}"
            );
        }
    }
    let three: [[f64; 3]; 3] = std::array::from_fn(|row| {
        std::array::from_fn(|column| f64::from(matrix[row][column]))
    });
    assert!(CameraResponse::from_camera_to_xyz(three, MatrixXyzWhite::Native).is_ok());
}

/// The color matrices of an image by illuminant.
type Matrices = Vec<(Illuminant, Vec<f32>)>;

/// The nine numbers of `k` times the identity.
fn diagonal(k: f32) -> Vec<f32> {
    vec![k, 0.0, 0.0, 0.0, k, 0.0, 0.0, 0.0, k]
}

/// The first entry of the camera matrix a 2 by 1 image with `matrices` gets.
fn first_entry(matrices: &Matrices) -> Option<f32> {
    let mut image = raw(
        (2, 1, 1),
        vec![30, 90],
        RawPhotometricInterpretation::BlackIsZero,
        BlackLevel::new(&[10_u16], 1, 1, 1),
        WhiteLevel::new(vec![110]),
    );
    image.color_matrix.clear();
    for (illuminant, matrix) in matrices {
        image.color_matrix.insert(*illuminant, matrix.clone());
    }
    let linear = linear_from_raw(&image).unwrap();
    linear.colour.map(|colour| colour.camera_to_xyz[0][0])
}

/// The preferred illuminant wins, without one the smallest does, and a matrix that cannot be
/// used gives no color data. The map has no order of its own, so an image built anew gives the
/// same matrix.
#[test]
fn the_matrix_choice_does_not_depend_on_the_order_of_the_map() {
    let mut not_a_number = diagonal(2.0);
    not_a_number[4] = f32::NAN;
    let cases: [(Matrices, Option<f32>); 7] = [
        (
            vec![
                (Illuminant::D65, diagonal(2.0)),
                (Illuminant::D55, diagonal(4.0)),
                (Illuminant::A, diagonal(5.0)),
            ],
            Some(0.5),
        ),
        (
            vec![
                (Illuminant::A, diagonal(5.0)),
                (Illuminant::D55, diagonal(4.0)),
            ],
            Some(0.25),
        ),
        (
            vec![
                (Illuminant::Tungsten, diagonal(2.0)),
                (Illuminant::Shade, diagonal(4.0)),
            ],
            Some(0.5),
        ),
        (Vec::new(), None),
        (vec![(Illuminant::D65, vec![1.0; 12])], None),
        (vec![(Illuminant::D65, not_a_number)], None),
        (vec![(Illuminant::D65, diagonal(0.0))], None),
    ];
    for (matrices, want) in &cases {
        for _ in 0..20 {
            let got = first_entry(matrices);
            match want {
                Some(want) => assert!(
                    got.is_some_and(|got| (got - want).abs() < 1e-6),
                    "{matrices:?}: {got:?}"
                ),
                None => assert!(got.is_none(), "{matrices:?}: {got:?}"),
            }
        }
    }
}

/// Bytes that are no photo are a decode error, whether the library refuses them or panics.
#[test]
fn bytes_that_are_no_photo_are_a_decode_error() {
    let result =
        contain_panics(|| decode_raw_source(&RawSource::new_from_slice(b"not a raw file")));
    assert!(matches!(result, Err(PhotometryError::Decode(_))));
}

fn numbered(crop: Option<Rect>, active: Option<Rect>) -> RawImage {
    let mut image = raw(
        (6, 4, 1),
        (0..24).collect(),
        RawPhotometricInterpretation::BlackIsZero,
        BlackLevel::new(&[0_u16], 1, 1, 1),
        WhiteLevel::new(vec![1000]),
    );
    image.crop_area = crop;
    image.active_area = active;
    image
}

fn area(x: usize, y: usize, w: usize, h: usize) -> Rect {
    Rect::new(Point::new(x, y), Dim2::new(w, h))
}

/// The sample numbers of the pixels of `image` (the white level is 1000, so the first channel
/// times 1000).
fn numbers(image: &LinearImage) -> Vec<usize> {
    image
        .pixels
        .iter()
        .map(|p| f32_to_usize((p[0] * 1000.0).round()))
        .collect()
}

/// The crop area the file recommends wins over its active area, the active area is used
/// alone when there is no crop, and an area that does not fit or is the whole image leaves the
/// image as it is.
#[test]
fn the_recommended_crop_wins_over_the_active_area() {
    let both = linear_from_raw(&numbered(Some(area(1, 1, 3, 2)), Some(area(0, 0, 2, 2)))).unwrap();
    assert_eq!((both.width, both.height), (3, 2));
    assert_eq!(numbers(&both), [7, 8, 9, 13, 14, 15]);
    let active = linear_from_raw(&numbered(None, Some(area(2, 0, 2, 3)))).unwrap();
    assert_eq!((active.width, active.height), (2, 3));
    assert_eq!(numbers(&active), [2, 3, 8, 9, 14, 15]);
    for (crop, active) in [
        (Some(area(4, 1, 3, 2)), None),
        (Some(area(0, 3, 2, 2)), None),
        (Some(area(0, 0, 6, 4)), None),
        (None, None),
    ] {
        let kept = linear_from_raw(&numbered(crop, active)).unwrap();
        assert_eq!((kept.width, kept.height), (6, 4), "{crop:?}");
        assert_eq!(numbers(&kept), (0..24).collect::<Vec<_>>());
    }
}

/// A RAW photo above the size limit is refused by its size, before its samples are read.
#[test]
fn a_raw_photo_above_the_limit_is_refused_before_its_samples() {
    let mut image = numbered(None, None);
    image.width = 11_000;
    image.height = 10_001;
    assert_eq!(
        linear_from_raw(&image),
        Err(PhotometryError::TooLarge { megapixels: 111 })
    );
}

/// A sensor this module does not demosaic, and data of the wrong size, are refused with
/// the matching error.
#[test]
fn unsupported_sensors_and_wrong_sizes_are_refused() {
    let one = || {
        (
            BlackLevel::new(&[0_u16], 1, 1, 1),
            WhiteLevel::new(vec![1000]),
        )
    };
    let build = |dims: (usize, usize, usize), len: usize, photometric| {
        let (black, white) = one();
        raw(dims, vec![500; len], photometric, black, white)
    };
    let cfa_three = build((4, 4, 3), 48, bayer("RGGB"));
    assert!(matches!(
        linear_from_raw(&cfa_three),
        Err(PhotometryError::Unsupported(_))
    ));
    let xtrans = build((6, 6, 1), 36, bayer(&"RGBRGB".repeat(6)));
    assert!(matches!(
        linear_from_raw(&xtrans),
        Err(PhotometryError::Unsupported(text)) if text.contains("2x2")
    ));
    let four_colour = build((4, 4, 1), 16, bayer("RGBE"));
    assert!(matches!(
        linear_from_raw(&four_colour),
        Err(PhotometryError::Unsupported(text)) if text.contains("four-color")
    ));
    let two_samples = build((4, 4, 2), 32, RawPhotometricInterpretation::LinearRaw);
    assert!(matches!(
        linear_from_raw(&two_samples),
        Err(PhotometryError::Unsupported(_))
    ));
    let long = build((4, 4, 1), 17, RawPhotometricInterpretation::BlackIsZero);
    assert!(matches!(
        linear_from_raw(&long),
        Err(PhotometryError::Invalid(_))
    ));
    let short = build((4, 4, 1), 15, RawPhotometricInterpretation::BlackIsZero);
    assert!(matches!(
        linear_from_raw(&short),
        Err(PhotometryError::Invalid(_))
    ));
    let empty = build((0, 4, 1), 0, RawPhotometricInterpretation::BlackIsZero);
    assert!(matches!(
        linear_from_raw(&empty),
        Err(PhotometryError::Invalid(_))
    ));
}

/// A black level equal to the white level does not divide by zero: every value is
/// finite, for a mosaic and for three-color data alike.
#[test]
fn equal_black_and_white_levels_do_not_divide_by_zero() {
    let flat_mosaic = raw(
        (4, 4, 1),
        vec![300; 16],
        bayer("RGGB"),
        BlackLevel::new(&[300_u16], 1, 1, 1),
        WhiteLevel::new(vec![300]),
    );
    let flat_rgb = raw(
        (2, 2, 3),
        vec![300; 12],
        RawPhotometricInterpretation::LinearRaw,
        BlackLevel::new(&[300_u16, 300, 300], 1, 1, 3),
        WhiteLevel::new(vec![300, 300, 300]),
    );
    for image in [flat_mosaic, flat_rgb] {
        let linear = linear_from_raw(&image).unwrap();
        assert!(linear.pixels.iter().flatten().all(|v| v.is_finite()));
    }
}
