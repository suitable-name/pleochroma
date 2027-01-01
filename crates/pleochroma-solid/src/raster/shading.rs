//! Flat Lambert-plus-rim shading and the color-blend helper used for the
//! selected-facet tint and the preform tint.

use super::SolidStyle;
use glam::Vec3;
use pleochroma::optics::raytracer::Camera;

/// Linearly blends `base` toward `target` by `amount` (`0.0` = `base` unchanged,
/// `1.0` = `target` exactly) -- the selected-facet tint.
pub fn blend_toward(base: [u8; 3], target: [u8; 3], amount: f32) -> [u8; 3] {
    std::array::from_fn(|i| {
        let b = f32::from(base[i]);
        let t = f32::from(target[i]);
        to_byte(amount.mul_add(t - b, b))
    })
}

/// The smallest luminance step (on a `0..=255` scale) a label keeps against the fill under it.
pub(super) const MIN_LABEL_LUMA_STEP: f32 = 90.0;

/// A label color for text drawn over `fill`: `preferred` when it differs from the fill by at
/// least [`MIN_LABEL_LUMA_STEP`] in luminance, otherwise the light or the dark neutral,
/// whichever is further from the fill. The facet's shade runs from near black (turned away from
/// the light) to near white, so a fixed dark label would vanish on the dark ones.
pub(super) fn label_text_color(fill: [u8; 3], preferred: [u8; 3]) -> [u8; 3] {
    const LIGHT: [u8; 3] = [245, 247, 250];
    const DARK: [u8; 3] = [20, 22, 28];
    let fill_luma = luma(fill);
    if (luma(preferred) - fill_luma).abs() >= MIN_LABEL_LUMA_STEP {
        return preferred;
    }
    if (luma(LIGHT) - fill_luma).abs() >= (luma(DARK) - fill_luma).abs() {
        LIGHT
    } else {
        DARK
    }
}

/// Rec. 709 luminance of an sRGB color on a `0..=255` scale.
pub(super) fn luma(color: [u8; 3]) -> f32 {
    0.0722f32.mul_add(
        f32::from(color[2]),
        0.2126f32.mul_add(f32::from(color[0]), 0.7152 * f32::from(color[1])),
    )
}

/// A color channel value as a byte: rounded to the nearest integer and clamped to `0..=255`;
/// NaN is `0`.
#[must_use]
pub fn to_byte(value: f32) -> u8 {
    u8::try_from(crate::stroke::round_to_i32(value).clamp(0, 255)).unwrap_or(u8::MAX)
}

/// Flat Lambert shading from a fixed key light, plus a small Fresnel-style rim
/// term so near-edge-on facets (`N . V` close to zero) stay distinguishable from
/// background instead of going nearly black. Computed once per facet ring (one
/// shade point) since facet normals are flat.
pub(super) fn shade(
    normal: Vec3,
    world_point: Vec3,
    camera: &Camera,
    style: &SolidStyle,
    base_color: [u8; 3],
) -> [u8; 3] {
    let n = normal.normalize();
    let light_dir = style.key_light_dir.normalize();
    let view_dir = (camera.origin - world_point).normalize();
    let n_dot_l = n.dot(light_dir).max(0.0);
    let n_dot_v = n.dot(view_dir).max(0.0);
    let rim = (1.0 - n_dot_v).powi(2) * style.rim_strength;
    let intensity = style
        .diffuse
        .mul_add(n_dot_l, style.ambient + rim)
        .clamp(0.0, 1.0);
    [
        to_byte(f32::from(base_color[0]) * intensity),
        to_byte(f32::from(base_color[1]) * intensity),
        to_byte(f32::from(base_color[2]) * intensity),
    ]
}

#[cfg(test)]
mod tests {
    use super::to_byte;

    #[test]
    fn a_byte_is_rounded_and_clamped() {
        assert_eq!(to_byte(-3.0), 0);
        assert_eq!(to_byte(-0.4), 0);
        assert_eq!(to_byte(0.0), 0);
        assert_eq!(to_byte(0.5), 1, "halves round away from zero");
        assert_eq!(to_byte(127.4), 127);
        assert_eq!(to_byte(254.5), 255);
        assert_eq!(to_byte(255.0), 255);
        assert_eq!(to_byte(255.4), 255);
        assert_eq!(to_byte(300.0), 255);
        assert_eq!(to_byte(f32::INFINITY), 255);
        assert_eq!(to_byte(f32::NEG_INFINITY), 0);
        assert_eq!(to_byte(f32::NAN), 0);
    }
}
