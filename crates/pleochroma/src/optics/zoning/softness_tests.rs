//! The f32 soft kernel at the ends of the softness range `validate` accepts.

use super::{
    MAX_SOFTNESS_MM, MIN_SOFTNESS_MM, ZoneShape,
    test_support::{Rng, build, test_frame, unit},
    zone_lengths, zone_lengths_f32,
};
use glam::DVec3;
use std::f64::consts::TAU;

/// At both ends of the accepted softness range, with a full-turn sector (the `F::MAX`
/// depth sentinel) and a half space, the f32 kernel stays finite, non-negative, sums to the
/// segment and agrees with the f64 kernel. It pins finiteness and f32/f64 agreement at the
/// limits, not the depth clamp itself (which is value-neutral inside the accepted range).
#[test]
fn the_f32_soft_kernel_is_finite_and_matches_f64_at_the_softness_limits() {
    for softness in [MIN_SOFTNESS_MM, MAX_SOFTNESS_MM] {
        let z = build(
            vec![
                ZoneShape::Sector {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Z,
                    angle_from: 0.0,
                    angle_to: TAU,
                },
                ZoneShape::HalfSpace {
                    normal: unit(0.3, 0.5, 0.8),
                    offset: 0.2,
                },
            ],
            test_frame(),
            softness,
        );
        let mut rng = Rng(613);
        for _ in 0..50 {
            let a = rng.point(2.5).as_vec3();
            let b = rng.point(2.5).as_vec3();
            let l32 = zone_lengths_f32(&z, a, b).expect("analytic zones only");
            let l64 = zone_lengths(&z, a.as_dvec3(), b.as_dvec3());
            let total = f64::from((b - a).length());
            let mut sum = 0.0;
            for (k, (g, w)) in l32.iter().zip(&l64).enumerate() {
                let g = f64::from(*g);
                assert!(
                    g.is_finite() && g >= 0.0,
                    "softness {softness}: zone {k}: {g}"
                );
                assert!(
                    (g - w).abs() <= 1e-4 * total,
                    "softness {softness}: zone {k}: f32 {g}, f64 {w}"
                );
                sum += g;
            }
            assert!(
                (sum - total).abs() <= 1e-4 * total,
                "softness {softness}: sum {sum} vs segment {total}"
            );
        }
    }
}
