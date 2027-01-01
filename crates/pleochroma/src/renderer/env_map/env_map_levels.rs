//! The luminance of an environment map's texels, and whether its upper hemisphere gives light.
//!
//! The map's turn is a yaw about the vertical axis (`EnvRotation`), which moves texels along
//! their row and never between rows. What holds of the rows above the horizon therefore holds
//! at every turn: it is a property of the map, which `EnvironmentMap::from_rgb` takes once.

/// Rec. 709 luminance weights for a texel's linear RGB: the one home of the weights.
pub(super) const LUMINANCE_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Relative luminance of a texel; a negative value counts as none.
pub(super) fn texel_luminance(rgb: [f32; 3]) -> f32 {
    let red = LUMINANCE_WEIGHTS[0] * rgb[0];
    let green = LUMINANCE_WEIGHTS[1] * rgb[1];
    let blue = LUMINANCE_WEIGHTS[2] * rgb[2];
    (red + (green + blue)).max(0.0)
}

/// Whether any texel above the horizon gives light: any with a luminance above 0 in the rows
/// of the upper hemisphere.
///
/// The middle row of an odd-height map counts, because its upper half lies above the horizon.
/// Where this is `false`, white paper lying flat gets no light from the map.
pub(super) fn has_upper_light(width: usize, height: usize, pixels: &[[f32; 3]]) -> bool {
    let rows = height / 2 + height % 2;
    pixels[..rows * width]
        .iter()
        .any(|&texel| texel_luminance(texel) > 0.0)
}
