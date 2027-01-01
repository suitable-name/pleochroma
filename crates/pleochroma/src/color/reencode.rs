//! Converts 8-bit pictures from one color space into another.

use glam::{Mat3, Vec3};

use super::{ColorSpace, ToneMap};

/// Converts the RGBA8 pixels of `rgba` from the color space `from` into `to`.
///
/// Alpha is kept. A fully transparent pixel carries no color and is left alone, and so are the
/// bytes after the last whole pixel. Colors outside `to` are moved toward white by
/// [`ColorSpace::encode`].
pub fn reencode_rgba8(rgba: &mut [u8], from: ColorSpace, to: ColorSpace) {
    if from == to {
        return;
    }
    let matrix = Mat3::from_cols_array_2d(&from.xyz_to_rgb_matrix())
        .transpose()
        .inverse();
    let transfer = from.transfer_function();
    let linear: [f32; 256] = std::array::from_fn(|byte| {
        transfer.decode(f32::from(u8::try_from(byte).unwrap_or(u8::MAX)) / 255.0)
    });
    for pixel in rgba.as_chunks_mut::<4>().0 {
        if pixel[3] == 0 {
            continue;
        }
        let rgb = Vec3::new(
            linear[usize::from(pixel[0])],
            linear[usize::from(pixel[1])],
            linear[usize::from(pixel[2])],
        );
        let encoded = to.encode(matrix * rgb, ToneMap::None);
        pixel[..3].copy_from_slice(&encoded[..3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLORS: [[u8; 3]; 10] = [
        [200, 40, 40],
        [16, 185, 129],
        [244, 63, 94],
        [245, 158, 11],
        [168, 85, 247],
        [148, 163, 184],
        [241, 245, 249],
        [0, 0, 0],
        [255, 255, 255],
        [90, 90, 90],
    ];

    #[test]
    fn reencoding_there_and_back_keeps_a_color_and_the_alpha() {
        for alpha in [255_u8, 128] {
            for [red, green, blue] in COLORS {
                let original = [red, green, blue, alpha];
                let mut same = original;
                reencode_rgba8(&mut same, ColorSpace::Srgb, ColorSpace::Srgb);
                assert_eq!(same, original);
                for space in [ColorSpace::Rec2020, ColorSpace::DisplayP3] {
                    let mut pixel = original;
                    reencode_rgba8(&mut pixel, ColorSpace::Srgb, space);
                    reencode_rgba8(&mut pixel, space, ColorSpace::Srgb);
                    for (got, wanted) in pixel.iter().zip(original).take(3) {
                        assert!(got.abs_diff(wanted) <= 5, "{space:?}: {original:?} {pixel:?}");
                    }
                    assert_eq!(pixel[3], alpha);
                }
            }
        }

        let mut wide = [200, 40, 40, 255];
        reencode_rgba8(&mut wide, ColorSpace::Srgb, ColorSpace::Rec2020);
        for (got, wanted) in wide.iter().zip([154_u8, 54, 33]) {
            assert!(got.abs_diff(wanted) <= 1, "{wide:?}");
        }
        for plain in [[0, 0, 0, 255], [255, 255, 255, 255]] {
            let mut pixel = plain;
            reencode_rgba8(&mut pixel, ColorSpace::Srgb, ColorSpace::Rec2020);
            assert_eq!(pixel, plain);
        }

        let mut clear = [9, 9, 9, 0];
        reencode_rgba8(&mut clear, ColorSpace::Srgb, ColorSpace::Rec2020);
        assert_eq!(clear, [9, 9, 9, 0]);
        let mut nothing: [u8; 0] = [];
        reencode_rgba8(&mut nothing, ColorSpace::Srgb, ColorSpace::Rec2020);
        assert_eq!(nothing, [] as [u8; 0]);
        let mut rest = [200, 40, 40, 255, 77];
        reencode_rgba8(&mut rest, ColorSpace::Srgb, ColorSpace::Rec2020);
        assert_eq!(rest[..4], wide);
        assert_eq!(rest[4], 77);
    }
}
