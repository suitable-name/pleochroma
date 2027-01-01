//! The floor a finished sample's XYZ takes before it leaves the bounce loop.

use glam::Vec3;

/// `xyz` with every non-positive component set to 0 and a NaN component kept.
///
/// `f32::max` would turn a NaN into 0, so the sample would become a silently dark component
/// instead of being rejected downstream (`add_finite_sample`).
#[must_use]
pub(super) fn floor_keeping_nan(xyz: Vec3) -> Vec3 {
    Vec3::from_array(xyz.to_array().map(|c| if c <= 0.0 { 0.0 } else { c }))
}

#[cfg(test)]
mod tests {
    use super::floor_keeping_nan;
    use glam::Vec3;

    /// A negative component floors to 0, a positive one is kept, and a NaN component stays
    /// NaN so the sample is dropped rather than counted as a dark component.
    #[test]
    fn the_sample_floor_keeps_a_nan_component_for_rejection() {
        let floored = floor_keeping_nan(Vec3::new(-0.5, f32::NAN, 2.0));
        assert_eq!(floored.x.to_bits(), 0.0f32.to_bits());
        assert!(floored.y.is_nan(), "a NaN must not become 0");
        assert_eq!(floored.z.to_bits(), 2.0f32.to_bits());
    }
}
