//! Tests for [`downsample_preview`]'s reduced-resolution snapshot.

use crate::stream_emit::downsample::downsample_preview;
use glam::Vec3;

/// Requires exactly the expected pixels, in row-major order and in every channel.
fn assert_pixels(out: &[Vec3], expected: &[Vec3]) {
    assert_eq!(out.len(), expected.len(), "output dimensions: {out:?}");
    for (index, (got, want)) in out.iter().zip(expected).enumerate() {
        assert!(
            (*got - *want).abs().max_element() < 1e-5,
            "pixel {index}: got {got:?}, wanted {want:?}"
        );
    }
}

#[test]
fn downsample_preview_produces_the_requested_dimensions() {
    let buf = vec![Vec3::ONE; 8 * 8];
    let out = downsample_preview(&buf, 8, 8, 2, 2);
    assert_eq!(out.len(), 4);
}

#[test]
fn downsample_preview_of_a_uniform_buffer_preserves_the_value() {
    let buf = vec![Vec3::new(2.0, 4.0, 6.0); 8 * 8];
    let out = downsample_preview(&buf, 8, 8, 2, 2);
    assert_pixels(&out, &[Vec3::new(2.0, 4.0, 6.0); 4]);
}

/// Each output pixel is the mean of its source box, not one pixel of it: a 4x4 picture whose
/// pixels all differ goes to 2x2 as the mean of each 2x2 block. A filter that returns any single
/// source pixel fails this.
#[test]
fn downsample_preview_averages_each_source_box() {
    let buf: Vec<Vec3> = (0..16)
        .map(|i| Vec3::new(i as f32, 2.0 * i as f32, 0.0))
        .collect();
    let out = downsample_preview(&buf, 4, 4, 2, 2);
    let mean = |indices: [usize; 4]| indices.iter().map(|&i| buf[i]).sum::<Vec3>() / 4.0;
    let expected = [
        mean([0, 1, 4, 5]),
        mean([2, 3, 6, 7]),
        mean([8, 9, 12, 13]),
        mean([10, 11, 14, 15]),
    ];
    assert_pixels(&out, &expected);
}

/// Fails when any box of an uneven size is swapped, loses a pixel or mixes
/// a channel. 5 rows and 5 columns split into the groups 0-1 and 2-4; each channel has its own
/// pattern (`5r + c`, `7c + r`, `r^2 + c`) and each of the four means is worked out by hand.
#[test]
fn downsample_preview_handles_a_size_that_does_not_divide() {
    let buf: Vec<Vec3> = (0..5_u8)
        .flat_map(|r| (0..5_u8).map(move |c| (f32::from(r), f32::from(c))))
        .map(|(r, c)| Vec3::new(5.0f32.mul_add(r, c), 7.0f32.mul_add(c, r), r.mul_add(r, c)))
        .collect();
    let out = downsample_preview(&buf, 5, 5, 2, 2);
    assert_pixels(
        &out,
        &[
            Vec3::new(3.0, 4.0, 1.0),
            Vec3::new(5.5, 21.5, 3.5),
            Vec3::new(15.5, 6.5, 61.0 / 6.0),
            Vec3::new(18.0, 24.0, 38.0 / 3.0),
        ],
    );
    // A target wider than the source repeats pixels, and 1 x 1 is the mean of the picture.
    let two = [Vec3::splat(1.0), Vec3::splat(3.0)];
    let wider = downsample_preview(&two, 2, 1, 4, 1);
    assert_pixels(&wider, &[two[0], two[0], two[1], two[1]]);
    assert_pixels(&downsample_preview(&two, 2, 1, 1, 1), &[Vec3::splat(2.0)]);
}

/// Fails when a source pixel is dropped, counted twice or put in the wrong
/// box. One lit pixel is moved through all 25 places against a map written out by hand.
#[test]
fn downsample_preview_puts_each_source_pixel_in_one_box() {
    const BOX_OF: [[usize; 5]; 5] = [
        [0, 0, 1, 1, 1],
        [0, 0, 1, 1, 1],
        [2, 2, 3, 3, 3],
        [2, 2, 3, 3, 3],
        [2, 2, 3, 3, 3],
    ];
    const WEIGHT: [f32; 4] = [1.0 / 4.0, 1.0 / 6.0, 1.0 / 6.0, 1.0 / 9.0];
    let impulse = Vec3::new(36.0, 72.0, 108.0);
    for (at, &pixel_box) in BOX_OF.as_flattened().iter().enumerate() {
        let mut buf = vec![Vec3::ZERO; 25];
        buf[at] = impulse;
        let out = downsample_preview(&buf, 5, 5, 2, 2);
        let mut expected = [Vec3::ZERO; 4];
        expected[pixel_box] = impulse * WEIGHT[pixel_box];
        assert_pixels(&out, &expected);
    }
}

/// Fails when rows and columns or the stride are confused. A 5x3 picture:
/// rows split into 0 and 1-2, columns into 0-1 and 2-4.
#[test]
fn downsample_preview_of_an_uneven_rectangle_keeps_rows_and_columns_apart() {
    let buf: Vec<Vec3> = (0..3_u8)
        .flat_map(|r| (0..5_u8).map(move |c| (f32::from(r), f32::from(c))))
        .map(|(r, c)| Vec3::new(5.0f32.mul_add(r, c), c, r))
        .collect();
    let out = downsample_preview(&buf, 5, 3, 2, 2);
    assert_pixels(
        &out,
        &[
            Vec3::new(0.5, 0.5, 0.0),
            Vec3::new(3.0, 3.0, 0.0),
            Vec3::new(8.0, 0.5, 1.5),
            Vec3::new(10.5, 3.0, 1.5),
        ],
    );
}

/// A target larger than the source repeats source pixels instead of reading outside the
/// buffer, and a single pixel of the source fills a whole target.
#[test]
fn downsample_preview_to_a_wider_target_repeats_source_pixels() {
    let buf = vec![Vec3::splat(1.0), Vec3::splat(2.0)];
    let out = downsample_preview(&buf, 2, 1, 4, 2);
    assert_eq!(out.len(), 8);
    assert!(out[..2].iter().all(|v| *v == Vec3::splat(1.0)));
    assert!(out[2..4].iter().all(|v| *v == Vec3::splat(2.0)));
    assert_eq!(out[4..], out[..4]);
}

/// Down to one pixel is the mean of the whole picture.
#[test]
fn downsample_preview_to_one_pixel_is_the_mean() {
    let buf: Vec<Vec3> = (0..6).map(|i| Vec3::splat(i as f32)).collect();
    let out = downsample_preview(&buf, 3, 2, 1, 1);
    assert_eq!(out.len(), 1);
    assert!((out[0] - Vec3::splat(2.5)).length() < 1e-5);
}
