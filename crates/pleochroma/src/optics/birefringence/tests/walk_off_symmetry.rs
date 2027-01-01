//! Walk-off symmetry tests: the optic axis is a director, so
//! [`BirefringenceParams::extraordinary_poynting_dir`] must agree for `c_axis`
//! and `-c_axis`, and must match the analytic walk-off angle.

use crate::optics::birefringence::BirefringenceParams;
use glam::Vec3;

#[cfg(test)]
mod walk_off_symmetry_tests {
    use super::*;

    /// The optic axis is a director, not a directed vector -- `c_axis` and
    /// `-c_axis` describe the identical physical crystal, so
    /// `extraordinary_poynting_dir` must return the same Poynting direction for both.
    /// Swept across many incidence angles, deliberately crossing both sides of the
    /// `wave_normal.dot(c_axis) >= 0` branch, for calcite-like ordinary/extraordinary
    /// indices and an off-axis `c_axis`.
    #[test]
    fn extraordinary_poynting_dir_is_axis_direction_symmetric() {
        let n_o = 1.658f32;
        let n_e = 1.486f32;
        let c_axis = Vec3::new(0.2, 0.9, -0.35).normalize(); // deliberately off-axis
        let perp = {
            let p = c_axis.cross(Vec3::X);
            if p.length_squared() < 1e-6 {
                c_axis.cross(Vec3::Y).normalize()
            } else {
                p.normalize()
            }
        };

        for i in 0..37 {
            let theta = (i as f32) / 36.0 * std::f32::consts::PI; // sweep 0..=180 deg
            let wave_normal = (theta.cos() * c_axis + theta.sin() * perp).normalize();

            let s_pos =
                BirefringenceParams::extraordinary_poynting_dir(wave_normal, c_axis, n_o, n_e);
            let s_neg =
                BirefringenceParams::extraordinary_poynting_dir(wave_normal, -c_axis, n_o, n_e);

            assert!(
                (s_pos - s_neg).length() < 1e-4,
                "S(c) must equal S(-c) at theta={} deg (got s_pos={s_pos:?}, s_neg={s_neg:?})",
                theta.to_degrees()
            );
        }
    }

    /// `mode_state` returns, for each mode, exactly the index, E direction and Poynting
    /// direction the separate helpers return.
    #[test]
    fn mode_state_equals_the_separate_biaxial_helpers() {
        let axes = glam::Mat3::from_cols(
            Vec3::new(0.6, 0.0, 0.8),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-0.8, 0.0, 0.6),
        );
        let indicatrix =
            crate::optics::birefringence::BiaxialIndicatrix::new(1.60, 1.65, 1.75, axes);
        for i in 0..24 {
            let a = (i as f32).mul_add(0.27, 0.3);
            let k = Vec3::new(a.sin() * 0.7, a.cos(), (a * 1.3).sin() * 0.5).normalize();
            let (n_slow, n_fast) = indicatrix.wave_indices(k);
            for want_slow in [true, false] {
                let state = indicatrix.mode_state(k, want_slow);
                let index = if want_slow { n_slow } else { n_fast };
                assert_eq!(state.index.to_bits(), index.to_bits());
                assert_eq!(
                    state.e_hat.to_array().map(f32::to_bits),
                    indicatrix
                        .assigned_mode_e_field(k, want_slow)
                        .to_array()
                        .map(f32::to_bits)
                );
                let (d_slow, d_fast) = indicatrix.eigen_polarizations(k);
                let d = if want_slow { d_slow } else { d_fast };
                assert_eq!(
                    state.d_hat.to_array().map(f32::to_bits),
                    d.to_array().map(f32::to_bits)
                );
            }
        }
    }

    /// One mode at one wave normal costs one wave-index solve, however many of its values
    /// (index, D and E direction, Poynting direction) the caller reads; the helpers that return
    /// one of them share that single solve instead of building both eigenvectors.
    #[test]
    fn one_biaxial_mode_costs_one_wave_index_solve() {
        let axes = glam::Mat3::IDENTITY;
        let indicatrix =
            crate::optics::birefringence::BiaxialIndicatrix::new(1.60, 1.65, 1.75, axes);
        let k = Vec3::new(0.3, 0.8, 0.5).normalize();
        for want_slow in [true, false] {
            let before = crate::optics::birefringence::BiaxialIndicatrix::wave_index_solves();
            let state = indicatrix.mode_state(k, want_slow);
            let after_state = crate::optics::birefringence::BiaxialIndicatrix::wave_index_solves();
            assert_eq!(after_state - before, 1);
            let poynting = indicatrix.mode_poynting_dir(k, want_slow);
            let e_hat = indicatrix.assigned_mode_e_field(k, want_slow);
            let after_helpers =
                crate::optics::birefringence::BiaxialIndicatrix::wave_index_solves();
            assert_eq!(after_helpers - after_state, 2);
            assert_eq!(
                poynting.to_array().map(f32::to_bits),
                state.poynting.to_array().map(f32::to_bits)
            );
            assert_eq!(
                e_hat.to_array().map(f32::to_bits),
                state.e_hat.to_array().map(f32::to_bits)
            );
        }
    }

    /// A wave normal 45 degrees from the optic axis in a calcite-like negative uniaxial
    /// material (`n_o`=1.658, `n_e`=1.486) must walk off to 51.23 degrees from the axis, for
    /// either `c_axis` or `-c_axis` (see the symmetry test above).
    #[test]
    fn extraordinary_poynting_dir_matches_analytic_walk_off_both_hemispheres() {
        let n_o = 1.658f32;
        let n_e = 1.486f32;
        let c_axis = Vec3::Y;
        let theta = 45.0f32.to_radians();
        let wave_normal = Vec3::new(theta.sin(), theta.cos(), 0.0); // 45 deg from +Y

        for c in [c_axis, -c_axis] {
            let s = BirefringenceParams::extraordinary_poynting_dir(wave_normal, c, n_o, n_e);
            let angle_from_axis = s.dot(c_axis).clamp(-1.0, 1.0).abs().acos().to_degrees();
            assert!(
                (angle_from_axis - 51.23).abs() < 0.05,
                "expected walk-off to land at 51.23 deg from the axis for c={c:?}, got {angle_from_axis}"
            );
        }
    }

    /// Quartz-like, calcite-like and zircon-like `(n_o, n_e)` pairs.
    const INDEX_PAIRS: [(f32, f32); 3] = [(1.544, 1.553), (1.658, 1.486), (1.925, 1.984)];

    /// A hashed value in `[0, 1)` for the counter `i` and the stream `salt`.
    fn hashed_unit(i: u64, salt: u64) -> f32 {
        let mut x = i
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(salt.wrapping_mul(0xBF58_476D_1CE4_E5B9));
        x ^= x >> 30;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 27;
        x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^= x >> 31;
        (x >> 40) as f32 / 16_777_216.0
    }

    /// A hashed unit vector for the counter `i`.
    fn hashed_unit_vector(i: u64) -> Vec3 {
        let z = hashed_unit(i, 1).mul_add(2.0, -1.0);
        let phi = hashed_unit(i, 2) * std::f32::consts::TAU;
        let r = z.mul_add(-z, 1.0).max(0.0).sqrt();
        Vec3::new(r * phi.cos(), r * phi.sin(), z)
    }

    /// The walk-off direction built through the walk-off angle: `atan`, then `cos` and `sin`.
    fn angle_form_poynting_dir(wave_normal: Vec3, c_axis: Vec3, n_o: f32, n_e: f32) -> Vec3 {
        let cos_theta = wave_normal.dot(c_axis).clamp(-1.0, 1.0);
        let abs_cos = cos_theta.abs();
        let sin_t = ((1.0 - abs_cos) * (1.0 + abs_cos)).max(0.0).sqrt();
        let delta = BirefringenceParams::walk_off_from_sin_cos(n_o, n_e, sin_t, abs_cos);
        if delta.abs() < 1e-5 {
            return wave_normal;
        }
        let c_proj = (c_axis - cos_theta * wave_normal).normalize_or_zero();
        if c_proj.length_squared() < 1e-6 {
            return wave_normal;
        }
        let sign = if cos_theta >= 0.0 { 1.0 } else { -1.0 };
        (wave_normal * delta.cos() - sign * c_proj * delta.sin()).normalize()
    }

    /// The tangent form of the walk-off direction agrees with the angle form, and the result is
    /// a unit vector.
    #[test]
    fn the_walk_off_direction_matches_the_angle_form() {
        let c_axis = Vec3::new(0.3, -0.5, 0.8).normalize();
        for (n_o, n_e) in INDEX_PAIRS {
            for i in 0..2_000u64 {
                let wave_normal = hashed_unit_vector(i);
                let got =
                    BirefringenceParams::extraordinary_poynting_dir(wave_normal, c_axis, n_o, n_e);
                let want = angle_form_poynting_dir(wave_normal, c_axis, n_o, n_e);
                let diff = (got - want).abs().max_element();
                assert!(
                    diff <= 2e-6,
                    "n_o={n_o} n_e={n_e} i={i}: got {got:?}, angle form {want:?}"
                );
                assert!(
                    (got.length() - 1.0).abs() <= 1e-6,
                    "n_o={n_o} n_e={n_e} i={i}: length {}",
                    got.length()
                );
            }
        }
    }

    /// The optic axis is a director: the walk-off direction is the same for `c` and `-c`.
    #[test]
    fn the_walk_off_direction_ignores_the_sign_of_the_axis() {
        let c_axis = Vec3::new(0.3, -0.5, 0.8).normalize();
        for (n_o, n_e) in INDEX_PAIRS {
            for i in 0..2_000u64 {
                let wave_normal = hashed_unit_vector(i);
                let s_pos =
                    BirefringenceParams::extraordinary_poynting_dir(wave_normal, c_axis, n_o, n_e);
                let s_neg =
                    BirefringenceParams::extraordinary_poynting_dir(wave_normal, -c_axis, n_o, n_e);
                assert!(
                    (s_pos - s_neg).abs().max_element() <= 1e-6,
                    "n_o={n_o} n_e={n_e} i={i}: S(c)={s_pos:?}, S(-c)={s_neg:?}"
                );
            }
        }
    }

    /// The effective index from the `(sin, cos)` pair equals the angle form.
    #[test]
    fn the_effective_index_from_the_pair_matches_the_angle_form() {
        for (n_o, n_e) in INDEX_PAIRS {
            for i in 0..1_000u64 {
                let cos_t = hashed_unit(i, 3);
                let sin_t = ((1.0 - cos_t) * (1.0 + cos_t)).max(0.0).sqrt();
                let got =
                    BirefringenceParams::effective_extraordinary_index_sc(n_o, n_e, sin_t, cos_t);
                let want =
                    BirefringenceParams::effective_extraordinary_index(n_o, n_e, cos_t.acos());
                assert!(
                    ((got - want) / want).abs() <= 1e-6,
                    "n_o={n_o} n_e={n_e} cos={cos_t}: pair {got}, angle {want}"
                );
            }
        }
    }
}
