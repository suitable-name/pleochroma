//! Independent wide-precision checks of the incidence geometry at the pole.

use super::{UniaxialFrame, entry_solve_pair, frame::uniaxial_q_roots};
use glam::{DVec3, Vec3};

pub fn pole_cases() -> Vec<(Vec3, Vec3, Vec3)> {
    let mut cases = vec![(-Vec3::Z, Vec3::Z, Vec3::Y)];
    for n in [Vec3::Z, Vec3::new(0.2, -0.6, 0.77).normalize()] {
        let t = (Vec3::X - n * n.x).normalize();
        let s = n.cross(t);
        cases.push((-n, n, Vec3::Y));
        for azimuth in 0..16u8 {
            let (sin, cos) = (f32::from(azimuth) * std::f32::consts::TAU / 16.0).sin_cos();
            let tangent = t * cos + s * sin;
            for step in [1e-4, 1e-6, -1e-6] {
                cases.push(((-n + tangent * step).normalize(), n, Vec3::Y));
            }
        }
        let k = -n;
        if n.x != 0.0 {
            cases.push((Vec3::new(k.x.next_up(), k.y, k.z), n, Vec3::Y));
            cases.push((Vec3::new(k.x.next_down(), k.y, k.z), n, Vec3::Y));
        }
    }
    cases
}

pub fn reference_axes(k: Vec3, n: Vec3) -> (DVec3, DVec3, f64) {
    let z = -n.as_dvec3();
    let cross = k.as_dvec3().cross(n.as_dvec3());
    let sin = cross.length();
    let s = if sin == 0.0 {
        let seed = if z.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
        z.cross(seed).normalize()
    } else {
        cross / sin
    };
    (s.cross(z).normalize(), s, sin)
}

fn mean_reflectance(wave: Vec3, normal: Vec3, axis: Vec3) -> f32 {
    let frame = UniaxialFrame::build(wave, normal, axis, (-wave).dot(normal).clamp(0.0, 1.0));
    let (sol_s, sol_p) = entry_solve_pair(1.0, 1.925, 1.984, axis, &frame);
    0.5 * (sol_s.r_s.norm_sqr()
        + sol_s.r_p.norm_sqr()
        + sol_p.r_s.norm_sqr()
        + sol_p.r_p.norm_sqr())
}

#[test]
fn pole_frames_match_wide_precision_and_keep_physical_reflectance_continuous() {
    for (k, n, c) in pole_cases() {
        let frame = UniaxialFrame::build(k, n, c, (-k).dot(n).clamp(0.0, 1.0));
        let (want_t, want_s, want_sin) = reference_axes(k, n);
        for (got, want) in [(frame.that, want_t), (frame.s_axis, want_s)] {
            assert!((got.as_dvec3() - want).length() < 2e-6, "{k:?} {n:?}");
        }
        assert!((f64::from(frame.sin_i) - want_sin).abs() <= 2e-6 * want_sin);
        assert!(frame.that.dot(frame.s_axis).abs() < 2e-6);
        assert!(frame.that.dot(frame.zhat).abs() < 2e-6);
        assert!(frame.s_axis.dot(frame.zhat).abs() < 2e-6);
        assert!(frame.that.cross(frame.s_axis).dot(frame.zhat) > 1.0 - 2e-6);
        let projected = Vec3::new(frame.alpha, frame.beta, frame.gamma);
        assert!((projected.length_squared() - 1.0).abs() < 2e-6);
        let q = uniaxial_q_roots(1.925, 1.984, &frame, frame.sin_i);
        for root in [q.qo_plus, q.qo_minus, q.qe_plus, q.qe_minus] {
            assert!(root.re.is_finite() && root.im == 0.0);
        }
        assert!((mean_reflectance(k, n, c) - mean_reflectance(-n, n, c)).abs() < 2e-6);
    }
}

#[test]
fn cosine_rounded_to_one_collapses_the_old_crystal_projection() {
    let k = Vec3::new(0.0, 1e-4, -1.0).normalize();
    let (n, c) = (Vec3::Z, Vec3::Y);
    let cos_i = (-k).dot(n);
    let old_sin = cos_i.mul_add(-cos_i, 1.0).max(0.0).sqrt();
    assert_eq!(old_sin, 0.0);
    let old_t = Vec3::X;
    let old_s = k.cross(n).normalize();
    assert_eq!(old_t.dot(old_s), 1.0);
    assert_eq!(Vec3::new(c.dot(old_t), c.dot(old_s), c.dot(-n)), Vec3::ZERO);
    let f = UniaxialFrame::build(k, n, c, cos_i);
    assert_eq!(f.alpha, 1.0);
    assert!((f.sin_i - 1e-4).abs() < 1e-10);
}
