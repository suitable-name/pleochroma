//! The horizon blend of the rig, its cosine form and the height about the sky axis.

use super::*;

/// Over the table the height is the `y` component bit for bit, the sign of a zero
/// included, also for an axis whose other components are negative zeros (what a level camera
/// gives). Fails when the `+Y` path goes through the dot product, which returns `+0.0` here.
#[test]
fn the_table_up_height_is_the_y_component_itself() {
    let d = Vec3::new(1.0, -0.0, 1.0);
    assert_eq!(
        d.dot(Vec3::Y).to_bits(),
        0.0_f32.to_bits(),
        "premise: the dot product loses the sign"
    );
    for axis in [Vec3::Y, Vec3::new(-0.0, 1.0, -0.0)] {
        assert_eq!(
            height_about(d, axis).to_bits(),
            (-0.0_f32).to_bits(),
            "{axis}"
        );
    }
    // Another axis is a dot product: 0.6 * 1 + 0.8 * -0.0 + 0 * 1.
    let tilted = height_about(d, Vec3::new(0.6, 0.8, 0.0));
    assert_eq!(tilted.to_bits(), 0.6_f32.to_bits());
}

/// Fails when `horizon_blend` or `horizon_blend_cos` moves by one bit from
/// `t^2 (3 - 2t)` with `t = (y + 0.05) / 0.1`, clamped to `[0, 1]`.
///
/// The right hand side is the smoothstep of the edges `-0.05` and `0.05` written out: their
/// distance is `0.05 + 0.05`, which is exactly `0.1_f32`, and the polynomial is fused as in
/// the shader copies.
#[test]
fn horizon_blend_keeps_its_bits() {
    let mut inside = 0;
    for step in 0..=400_u16 {
        // -0.1 to 0.1 in steps of 0.0005, then the two edges and the two poles.
        let fine = f32::from(step).mul_add(0.0005, -0.1);
        for y in [fine, -0.05, 0.05, -1.0, 1.0] {
            let t = ((y + 0.05) / 0.1).clamp(0.0, 1.0);
            let literal = t * t * (-2.0_f32).mul_add(t, 3.0);
            let d = Vec3::new(0.6, y, 0.8);
            assert_eq!(horizon_blend(d).to_bits(), literal.to_bits(), "y = {y}");
            assert_eq!(horizon_blend_cos(y).to_bits(), literal.to_bits(), "c = {y}");
        }
        let value = horizon_blend_cos(fine);
        inside += usize::from(value > 0.0 && value < 1.0);
    }
    // The blend band was walked: 0.1 wide in steps of 0.0005 is 200 steps.
    assert!(inside >= 190, "{inside} values inside the blend");
}
