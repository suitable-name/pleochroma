//! CIELAB of linear camera RGB for the cross-validation of the solver.

use pleochroma::color::body_color::{delta_e_2000, xyz_to_lab};

/// CIELAB of a linear camera RGB read as linear sRGB, relative to the white `(1, 1, 1)`: the
/// color of a transmittance image, for the cross-validation and its reports.
fn rgb_to_lab(rgb: [f64; 3]) -> [f64; 3] {
    let [red, green, blue] = rgb.map(|v| v.max(0.0));
    // Each product is rounded before the sum (no fused multiply-add).
    let row = |weights: [f64; 3]| {
        let from_red = weights[0] * red;
        let from_green = weights[1] * green;
        let from_blue = weights[2] * blue;
        from_red + from_green + from_blue
    };
    let xyz = [
        row([0.412_456_4, 0.357_576_1, 0.180_437_5]),
        row([0.212_672_9, 0.715_152_2, 0.072_175_0]),
        row([0.019_333_9, 0.119_192_0, 0.950_304_1]),
    ];
    xyz_to_lab(xyz, [0.950_47, 1.0, 1.088_83])
}

/// CIEDE2000 between two linear camera RGB colors read as linear sRGB.
pub(in crate::rough_plan::colour_fit::solve) fn rgb_delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
    delta_e_2000(rgb_to_lab(a), rgb_to_lab(b))
}
