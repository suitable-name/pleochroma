//! The comparison of two radiance buffers the render tests share.

use glam::Vec3;

/// Panics unless `got` and `want` agree per pixel to the relative `tolerance`.
///
/// The difference of each channel over the larger of the two magnitudes (at least `1e-6`) stays below
/// it. For sums that differ only by float addition order; the message names the first pixel off.
///
/// # Panics
///
/// When the lengths differ or a pixel is outside the tolerance.
pub fn assert_radiance_close(got: &[Vec3], want: &[Vec3], tolerance: f32, what: &str) {
    assert_eq!(got.len(), want.len(), "{what}: the buffers differ in size");
    for (index, (a, b)) in got.iter().zip(want).enumerate() {
        let scale = a.abs().max(b.abs()).max(Vec3::splat(1e-6));
        let relative = ((*a - *b).abs() / scale).max_element();
        assert!(
            relative < tolerance,
            "{what}: pixel {index}: got {a:?}, want {b:?} (relative difference {relative})"
        );
    }
}
