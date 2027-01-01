//! Tests of the cached working-resolution photos: half floats, the blob set of a view and what
//! is refused when a blob set is damaged.

use super::{
    MAX_CACHED_PIXELS, PhotoBlob, PhotoCodecError, PhotoEncoding, blobs_from_resampled, photo,
    resampled_from_blobs,
};
use crate::rough_plan::photometry::{PixelMask, ResampledImage, WorkingGrid, flag};

/// Reads a view from owned blobs.
fn unpack(blobs: &[PhotoBlob]) -> Result<ResampledImage, PhotoCodecError> {
    let borrowed: Vec<_> = blobs.iter().map(PhotoBlob::borrowed).collect();
    resampled_from_blobs(&borrowed)
}

#[test]
fn half_floats_round_trip_the_values_a_transmittance_takes() {
    for value in [
        0.0_f32,
        1.0,
        0.5,
        0.25,
        0.125,
        2.0,
        65504.0,
        -1.0,
        1.5,
        1365.0 / 4096.0,
    ] {
        let back = f16_round_trip(value);
        assert_eq!(back, value, "{value} is exactly representable");
    }
    assert!(f16_round_trip(f32::INFINITY).is_infinite());
    assert!(f16_round_trip(f32::NAN).is_nan());
    assert!(
        f16_round_trip(1.0e6).is_infinite(),
        "overflow gives infinity"
    );
    // Any value in [0, 1] is off by at most half a unit in the eleventh bit.
    for step in 0..=1000 {
        let value = step as f32 / 1000.0;
        let back = f16_round_trip(value);
        assert!(
            (back - value).abs() <= value.max(6.0e-8) * 5.0e-4,
            "{value} -> {back}"
        );
    }
    // Subnormal halves and the round-to-even tie.
    assert_eq!(
        f16_round_trip(f32::from_bits(0x3380_0000)),
        f32::from_bits(0x3380_0000)
    );
    assert_eq!(
        f16_round_trip(1.0 + 1.0 / 2048.0),
        1.0,
        "a tie rounds to even"
    );
    assert_eq!(f16_round_trip(1.0 + 3.0 / 2048.0), 1.0 + 4.0 / 2048.0);
}

fn f16_round_trip(value: f32) -> f32 {
    photo::f16_bits_to_f32(photo::f32_to_f16_bits(value))
}

fn small_view() -> ResampledImage {
    let grid = WorkingGrid {
        width: 3,
        height: 2,
        origin: [10.25, 20.5],
        scale: 4.0,
    };
    let mut mask = PixelMask::new(3, 2).expect("a small mask");
    mask.set(1, 0, flag::SATURATED);
    mask.set(2, 1, flag::OUTSIDE_OUTLINE | flag::EDGE_BAND);
    ResampledImage {
        grid,
        values: vec![
            [0.0, 0.5, 1.0],
            [0.25, 0.25, 0.25],
            [0.125, 0.75, 0.5],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            [0.5, 0.5, 0.5],
        ],
        variance: vec![
            [1e-4, 2e-4, 3e-4],
            [f32::INFINITY; 3],
            [1e-5; 3],
            [1e-3; 3],
            [0.1; 3],
            [1e-6; 3],
        ],
        coverage: vec![1.0, 0.5, 1.0, 1.0, 0.0, 0.25],
        mask,
    }
}

#[test]
fn a_view_survives_packing_into_blobs_and_back() {
    let image = small_view();
    let blobs = blobs_from_resampled(&image).expect("packs");
    assert_eq!(blobs.len(), 5);
    let kinds: Vec<&str> = blobs.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(
        kinds,
        ["transmittance", "variance", "coverage", "mask", "grid"]
    );
    let transmittance = &blobs[0];
    assert_eq!((transmittance.width, transmittance.height), (3, 2));
    assert_eq!(
        transmittance.data.len(),
        3 * 2 * 3 * 4,
        "f32, three channels"
    );
    assert_eq!(
        PhotoEncoding::parse(blobs[1].encoding.as_str()),
        Some(PhotoEncoding::F32)
    );

    let back = unpack(&blobs).expect("unpacks");
    assert_eq!(back.grid, image.grid);
    assert_eq!(
        back.values, image.values,
        "the transmittance is stored in full precision"
    );
    assert_eq!(
        back.variance, image.variance,
        "variance is stored in full precision"
    );
    assert_eq!(back.coverage, image.coverage);
    assert_eq!(back.mask.bits(), image.mask.bits());
}

/// The transmittance is stored as f32 (half precision would add an unstated rounding
/// term to the variance), an older half-precision blob is still read, and `Json` is refused as a
/// sample encoding instead of giving an empty vector.
#[test]
fn a_transmittance_stored_in_half_precision_is_still_read() {
    assert_eq!(
        photo::encode_samples(&[0.5], PhotoEncoding::Json, "transmittance"),
        Err(PhotoCodecError::Encoding("transmittance"))
    );
    let mut image = small_view();
    // A value that half precision cannot hold: only the full-precision blob keeps it.
    image.values[0][0] = 0.1234;
    let blobs = blobs_from_resampled(&image).unwrap();
    assert_eq!(unpack(&blobs).unwrap().values, image.values);

    let mut old = blobs;
    let flat: Vec<f32> = image.values.iter().flatten().copied().collect();
    old[0].encoding = PhotoEncoding::F16;
    old[0].data = photo::encode_samples(&flat, PhotoEncoding::F16, "transmittance").unwrap();
    let back = unpack(&old).expect("an older view is read");
    assert_eq!(back.values[1], image.values[1]);
    assert!((back.values[0][0] - 0.1234).abs() <= 0.1234 * 5.0e-4);
    assert_ne!(back.values[0][0], 0.1234);
}

/// The zero-size grid and `MAX_CACHED_PIXELS`: a blob whose stored width or
/// height differs from the grid is refused, a zero-size grid is refused on read and on write, and
/// a grid over the pixel limit is refused before any array is looked at.
#[test]
fn a_blob_of_another_size_or_an_empty_grid_is_refused() {
    let blobs = blobs_from_resampled(&small_view()).unwrap();

    let mut wide = blobs.clone();
    wide[1].width += 1;
    assert_eq!(
        unpack(&wide),
        Err(PhotoCodecError::Dimensions {
            kind: "variance",
            expected: (3, 2),
            found: (4, 2),
        })
    );

    let mut empty = blobs;
    empty[4].data = b"{\"width\":0,\"height\":0,\"origin\":[0,0],\"scale\":1}".to_vec();
    assert!(matches!(
        unpack(&empty),
        Err(PhotoCodecError::Grid(_))
    ));

    let mut no_pixels = small_view();
    no_pixels.grid.width = 0;
    no_pixels.values.clear();
    no_pixels.variance.clear();
    no_pixels.coverage.clear();
    assert!(matches!(
        blobs_from_resampled(&no_pixels),
        Err(PhotoCodecError::Grid(_))
    ));

    // The size limit is checked before any array is looked at.
    let mut huge = small_view();
    huge.grid.width = 4097;
    huge.grid.height = 4096;
    assert!(huge.grid.width * huge.grid.height > MAX_CACHED_PIXELS);
    assert_eq!(blobs_from_resampled(&huge), Err(PhotoCodecError::TooLarge));
}

#[test]
fn a_damaged_blob_set_is_refused_with_a_reason() {
    let image = small_view();
    let blobs = blobs_from_resampled(&image).unwrap();

    let mut missing = blobs.clone();
    missing.retain(|b| b.kind != "mask");
    assert_eq!(
        unpack(&missing),
        Err(PhotoCodecError::Missing("mask"))
    );

    let mut short = blobs.clone();
    short[0].data.pop();
    assert!(matches!(
        unpack(&short),
        Err(PhotoCodecError::Size {
            kind: "transmittance",
            ..
        })
    ));

    let mut wrong_encoding = blobs.clone();
    wrong_encoding[2].encoding = PhotoEncoding::F32;
    assert_eq!(
        unpack(&wrong_encoding),
        Err(PhotoCodecError::Encoding("coverage"))
    );

    let mut bad_grid = blobs;
    bad_grid[4].data = b"{\"width\":3}".to_vec();
    assert!(matches!(
        unpack(&bad_grid),
        Err(PhotoCodecError::Grid(_))
    ));

    // An image whose arrays do not match its grid cannot be packed.
    let mut inconsistent = small_view();
    inconsistent.coverage.pop();
    assert!(matches!(
        blobs_from_resampled(&inconsistent),
        Err(PhotoCodecError::Size {
            kind: "coverage",
            ..
        })
    ));
}
