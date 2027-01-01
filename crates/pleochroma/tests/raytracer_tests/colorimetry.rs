//! CIE 1931 color-matching-function integrals and XYZ-to-sRGB gamma mapping tests.

use glam::Vec3;
use pleochroma::{
    color::{ColorSpace, cie1931::CIE_1931_Y_INTEGRAL_5NM},
    optics::raytracer::{aces_tonemap, cie_1931_cmf, xyz_to_srgb_gamma},
};

#[test]
fn test_cmf_equal_energy_white_is_neutral() {
    let mut xyz = Vec3::ZERO;
    for step in 0..=(780 - 380) {
        let lambda = 380.0f32 + step as f32;
        xyz += cie_1931_cmf(lambda);
    }

    let sum = xyz.x + xyz.y + xyz.z;
    let x = xyz.x / sum;
    let y = xyz.y / sum;

    assert!(
        (x - 1.0 / 3.0).abs() < 0.005,
        "Equal-energy white chromaticity x should be ~1/3 (got {x})"
    );
    assert!(
        (y - 1.0 / 3.0).abs() < 0.005,
        "Equal-energy white chromaticity y should be ~1/3 (got {y})"
    );
}

/// The 1 nm sums of `x_bar`, `y_bar` and `z_bar` over 380 to 780 nm, both ends included.
///
/// The observer is CIE 15:2004 Table T.4 (2 degrees, 5 nm, four decimals), whose published
/// column sums are 21.3714, 21.3711 and 21.3715, read by linear interpolation. Each 5 nm
/// interval from `a` to `b` then contributes `a + (a + (b - a) / 5) + ... = 3a + 2b` over its
/// first five nanometers, so with the last entry added the sum is `5 S - 2 (first + last)`.
/// The entries at 380 nm are 0.0014, 0 and 0.0065 and at 780 nm all zero. There is no
/// interpolation error: this is the sum of the interpolant itself, not of the continuous
/// observer.
const CMF_SUMS: [f64; 3] = [
    2.0f64.mul_add(-0.0014, 5.0 * 21.3714),
    5.0 * 21.3711,
    2.0f64.mul_add(-0.0065, 5.0 * 21.3715),
];

/// The arithmetic bound on a sum: 401 `f32` samples, each with a rounded interpolation
/// position (about 5e-6 of a step at most, times a slope below 0.5 per step), added in `f64`.
const CMF_SUM_TOLERANCE: f64 = 2e-3;

/// Which of the three channels miss their own reference.
fn channels_off(sums: [f64; 3]) -> [bool; 3] {
    std::array::from_fn(|i| (sums[i] - CMF_SUMS[i]).abs() > CMF_SUM_TOLERANCE)
}

/// Each observer integral is pinned to its own reference. A side channel
/// moved by 0.3, the two side channels moved against each other and the two swapped all fail,
/// in the channel concerned, while `y` stays.
#[test]
fn test_cmf_lobe_integrals() {
    let mut sums = [0.0_f64; 3];
    for step in 0..=(780 - 380) {
        let lambda = 380.0f32 + step as f32;
        let cmf = cie_1931_cmf(lambda);
        sums[0] += f64::from(cmf.x);
        sums[1] += f64::from(cmf.y);
        sums[2] += f64::from(cmf.z);
    }
    assert_eq!(
        channels_off(sums),
        [false; 3],
        "{sums:?} against {CMF_SUMS:?}"
    );
    // The crate's own normaliser is the 5 nm sum of y.
    assert!((f64::from(CIE_1931_Y_INTEGRAL_5NM) - CMF_SUMS[1]).abs() < 1e-4);

    let [x, y, z] = sums;
    assert_eq!(channels_off([x + 0.3, y, z]), [true, false, false]);
    assert_eq!(channels_off([x, y, z - 0.3]), [false, false, true]);
    assert_eq!(channels_off([x + 0.3, y, z - 0.3]), [true, false, true]);
    assert_eq!(channels_off([z, y, x]), [true, false, true]);
}

/// Linear 0.18 grey maps to code 141 (tone map plus transfer curve), neutral and D65.
#[test]
fn test_xyz_to_srgb_neutral_grey() {
    let k = 0.18f32;
    let xyz = Vec3::new(0.9505 * k, 1.0 * k, 1.0890 * k);
    let rgba = xyz_to_srgb_gamma(xyz);

    // `xyz_to_srgb_gamma` is not a bare transfer curve: it tone-maps the luminance with the
    // ACES filmic curve at exposure 1 (linear 0.18 becomes about 0.267) and then applies the
    // sRGB transfer curve, which encodes 0.267 to code 141. Without the tone map, linear 0.18
    // would encode to code 118 and without the transfer curve to code 68.
    assert!(
        rgba.iter()
            .take(3)
            .all(|&c| (i32::from(c) - 141).abs() <= 1),
        "linear 0.18 grey should tone-map to about 0.267 and encode to about code 141 (got \
         {rgba:?})"
    );
    let spread =
        rgba[..3].iter().max().copied().unwrap_or(0) - rgba[..3].iter().min().copied().unwrap_or(0);
    assert!(
        spread <= 1,
        "a D65-neutral grey must keep three equal channels (got {rgba:?})"
    );

    // Decode the 8-bit pixel back to linear sRGB, then to XYZ. The luminance is the
    // tone-mapped luminance, not 0.18, and the chromaticity is D65. The tolerances cover the
    // half-code-value quantisation error of a mid-grey pixel (about 0.002 in luminance and up
    // to ~0.003 in xy).
    let transfer = ColorSpace::Srgb.transfer_function();
    let lin = |c: u8| transfer.decode(f32::from(c) / 255.0);
    let [red, green, blue] = [lin(rgba[0]), lin(rgba[1]), lin(rgba[2])];
    let decoded = Vec3::new(
        0.412_456_4f32.mul_add(red, 0.357_576_1f32.mul_add(green, 0.180_437_5 * blue)),
        0.212_672_9f32.mul_add(red, 0.715_152_2f32.mul_add(green, 0.072_175 * blue)),
        0.019_333_9f32.mul_add(red, 0.119_192f32.mul_add(green, 0.950_304_1 * blue)),
    );
    let toned_luminance = aces_tonemap(k);
    assert!(
        (decoded.y - toned_luminance).abs() < 0.004,
        "the decoded luminance should be the ACES tone-mapped luminance {toned_luminance} \
         (got {} from {rgba:?})",
        decoded.y
    );
    let sum = decoded.x + decoded.y + decoded.z;
    let [cx, cy] = [decoded.x / sum, decoded.y / sum];
    assert!(
        (cx - 0.3127).abs() < 0.004 && (cy - 0.3290).abs() < 0.004,
        "D65-neutral XYZ should map to a pixel at the D65 chromaticity (got xy = ({cx}, {cy}) from {rgba:?})"
    );
}

/// The name says what the body checks: the pixel is not black.
#[test]
fn test_xyz_to_srgb_out_of_gamut_does_not_collapse_to_black() {
    let xyz = cie_1931_cmf(450.0) * 2.0;
    let rgba = xyz_to_srgb_gamma(xyz);

    assert!(
        rgba[0] > 0 || rgba[1] > 0 || rgba[2] > 0,
        "Strongly saturated out-of-gamut monochromatic color must not collapse to pure black (got {rgba:?})"
    );
}
