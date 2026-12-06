//! [`BiaxialIndicatrix`] reduction/regression tests: the uniaxial and
//! isotropic degeneracies, eigenvector orthonormality across a dense sweep,
//! the discriminant reformulation, [`poynting_direction`], and the
//! absorption/index frame identity.

use crate::optics::birefringence::{
    AbsorptionTensor3, BiaxialIndicatrix, BirefringenceParams, poynting_direction,
};
use glam::{Mat3, Vec3};

#[cfg(test)]
mod biaxial_reduction_tests {
    use super::*;

    /// Setting `n_alpha == n_beta` must reproduce
    /// `BirefringenceParams::effective_extraordinary_index` to within float tolerance, across
    /// many propagation directions and an off-axis c-axis. This pins the reduction of the
    /// biaxial Fresnel equation.
    #[test]
    fn biaxial_wave_indices_reduce_to_uniaxial_formula() {
        let n_o = 1.65f32;
        let n_e = 1.72f32; // positive uniaxial
        let c_axis = Vec3::new(0.35, 0.82, -0.45).normalize(); // deliberately off-axis
        let indicatrix = BiaxialIndicatrix::uniaxial(n_o, n_e, c_axis);

        let directions = [
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            c_axis, // exactly along the optic axis
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.2, 0.9, 0.1).normalize(),
            Vec3::new(-0.5, 0.3, 0.8).normalize(),
            Vec3::new(0.7, -0.6, 0.2).normalize(),
            Vec3::new(0.1, 0.1, 0.99).normalize(),
            Vec3::new(-0.9, -0.3, 0.2).normalize(),
        ];

        for wave_normal in directions {
            let (n_slow, n_fast) = indicatrix.wave_indices(wave_normal);
            let cos_theta = wave_normal.normalize().dot(c_axis).clamp(-1.0, 1.0).abs();
            let theta = cos_theta.acos();
            let n_eff = BirefringenceParams::effective_extraordinary_index(n_o, n_e, theta);

            let expected_lo = n_o.min(n_eff);
            let expected_hi = n_o.max(n_eff);

            assert!(
                (n_fast - expected_lo).abs() < 1e-3,
                "n_fast should match min(n_o, n_eff) at direction {wave_normal:?} (theta={theta}): got {n_fast}, expected {expected_lo}"
            );
            assert!(
                (n_slow - expected_hi).abs() < 1e-3,
                "n_slow should match max(n_o, n_eff) at direction {wave_normal:?} (theta={theta}): got {n_slow}, expected {expected_hi}"
            );
        }
    }

    /// At normal incidence the refracted wave normal is the incident direction, and the converged
    /// index is that direction's own root of `wave_indices`.
    #[test]
    fn resolve_entry_mode_at_normal_incidence_keeps_the_direction() {
        let indicatrix = BiaxialIndicatrix::new(1.60, 1.62, 1.66, Mat3::IDENTITY);
        let (incident, normal) = (Vec3::NEG_Z, Vec3::Z);
        let (n_slow, n_fast) = indicatrix.wave_indices(incident);
        for (want_slow, expected) in [(true, n_slow), (false, n_fast)] {
            let (n, wave_dir) =
                indicatrix.resolve_entry_mode(incident, normal, 1.0, 1.62, want_slow);
            assert!((wave_dir - incident).length() < 1e-5, "{wave_dir:?}");
            assert!((n - expected).abs() < 1e-5, "n {n} expected {expected}");
        }
    }

    /// A uniaxial pair just either side of the 1e-5 degeneracy threshold both give a finite
    /// index within 1e-5 of `n_o`.
    #[test]
    fn the_uniaxial_index_is_continuous_across_the_degeneracy_threshold() {
        let n_o = 1.6_f32;
        for delta in [0.99e-5_f32, 1.01e-5] {
            let n = BirefringenceParams::effective_extraordinary_index(n_o, n_o + delta, 0.7);
            assert!(
                n.is_finite() && (n - n_o).abs() < 1e-5,
                "delta {delta}: {n}"
            );
        }
    }

    /// The eigenvector sign canonicalisation is stable when two components tie in magnitude.
    #[test]
    fn the_eigenvector_sign_is_stable_under_negation_on_a_tie() {
        use crate::optics::birefringence::helpers::canonicalize_eigenvector_sign;
        for v in [
            Vec3::new(0.5, 0.5, 0.1),
            Vec3::new(0.5, -0.5, 0.1),
            Vec3::new(0.1, 0.5, -0.5),
        ] {
            assert_eq!(
                canonicalize_eigenvector_sign(v),
                canonicalize_eigenvector_sign(-v),
                "{v:?}"
            );
        }
    }

    /// Isotropic special case (all three principal indices equal): both roots must
    /// equal that single index for every direction.
    #[test]
    fn biaxial_wave_indices_reduce_to_isotropic_when_all_equal() {
        let n = 1.9f32;
        let indicatrix = BiaxialIndicatrix::new(n, n, n, Mat3::IDENTITY);
        for wave_normal in [
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            Vec3::new(0.3, 0.5, 0.8).normalize(),
        ] {
            let (n_slow, n_fast) = indicatrix.wave_indices(wave_normal);
            assert!(
                (n_slow - n).abs() < 1e-4,
                "isotropic n_slow should equal {n}, got {n_slow}"
            );
            assert!(
                (n_fast - n).abs() < 1e-4,
                "isotropic n_fast should equal {n}, got {n_fast}"
            );
        }
    }

    /// For a genuinely biaxial indicatrix (three distinct principal indices), the two
    /// eigen D-directions returned by `eigen_polarizations` must (a) be finite, (b) be
    /// unit length, (c) be mutually perpendicular, and (d) each be perpendicular to
    /// the wave normal -- D is always transverse, that's the defining property the
    /// Fresnel equation is built from.
    #[test]
    fn biaxial_eigen_polarizations_are_orthonormal_and_transverse() {
        let axes = Mat3::from_cols(Vec3::X, Vec3::Y, Vec3::Z);
        let indicatrix = BiaxialIndicatrix::new(1.60, 1.65, 1.75, axes);

        for wave_normal in [
            Vec3::new(0.3, 0.5, 0.8).normalize(),
            Vec3::new(0.9, 0.1, -0.2).normalize(),
            Vec3::new(-0.4, 0.6, 0.5).normalize(),
        ] {
            let (d_slow, d_fast) = indicatrix.eigen_polarizations(wave_normal);
            assert!(
                d_slow.is_finite() && d_fast.is_finite(),
                "eigenvectors must be finite (d_slow={d_slow:?}, d_fast={d_fast:?})"
            );
            assert!(
                (d_slow.length() - 1.0).abs() < 1e-3,
                "d_slow must be unit length, got {}",
                d_slow.length()
            );
            assert!(
                (d_fast.length() - 1.0).abs() < 1e-3,
                "d_fast must be unit length, got {}",
                d_fast.length()
            );
            assert!(
                d_slow.dot(d_fast).abs() < 1e-2,
                "eigenvectors must be mutually perpendicular, got dot={}",
                d_slow.dot(d_fast)
            );
            assert!(
                d_slow.dot(wave_normal).abs() < 1e-2,
                "d_slow must be transverse to the wave normal, got dot={}",
                d_slow.dot(wave_normal)
            );
            assert!(
                d_fast.dot(wave_normal).abs() < 1e-2,
                "d_fast must be transverse to the wave normal, got dot={}",
                d_fast.dot(wave_normal)
            );
        }
    }

    /// The well-conditioned `eigenvector_world` (cross-product-of-rows of the
    /// "transverse impermeability" matrix `Gamma - x*I`) must satisfy the
    /// eigen-equation tightly across a dense direction sweep for the biaxial built-ins
    /// (Alexandrite, Topaz, Tanzanite), whose small birefringence makes a
    /// cleared-denominator construction ill-conditioned.
    ///
    /// The residual checked is the textbook relation the eigenvector must satisfy
    /// independent of ANY particular matrix construction (so this is a genuine
    /// correctness check, not a tautological re-derivation of `eigenvector_world`'s own
    /// algebra): in the principal-axis frame, `D_i (x - b_i) = -k_i (k . E)` with
    /// `E_j = b_j D_j` (see `eigenvector_world`'s doc comment). Also pins unit length
    /// and continuous-sign (adjacent samples along the sweep must have `|dot| ~= 1`,
    /// i.e. the eigen-LINE direction -- which is only defined up to sign -- varies
    /// smoothly; an isolated sign flip at the deterministic sign convention's own
    /// crossover is fine and is exactly why this checks `abs(dot)`, not `dot`, against
    /// its floor).
    #[test]
    fn biaxial_eigenvectors_satisfy_eigen_equation_across_dense_sweep() {
        use crate::optics::materials::GemMaterial;

        const RESIDUAL_BOUND: f32 = 2e-4;

        for name in ["Alexandrite", "Topaz", "Tanzanite"] {
            let material = GemMaterial::by_name(name)
                .unwrap_or_else(|| panic!("{name} must be a built-in material"));
            let indicatrix = material
                .biaxial_indicatrix(589.3)
                .unwrap_or_else(|| panic!("{name} must expose a biaxial indicatrix"));
            let b = indicatrix.b_coeffs();

            let samples = 181;
            let mut prev_slow: Option<Vec3> = None;
            let mut prev_fast: Option<Vec3> = None;
            for i in 0..samples {
                // Dense sweep covering a full great-circle arc, deliberately not
                // aligned to any principal axis, so it crosses many directions where
                // the two mode indices sit close together (the common case for these
                // materials' small birefringence).
                let theta = (i as f32) / (samples as f32 - 1.0) * std::f32::consts::PI;
                let wave_normal = (theta.cos() * Vec3::new(0.4, 0.6, 0.69).normalize()
                    + theta.sin() * Vec3::new(0.8, -0.3, 0.2).normalize())
                .normalize();
                let k = wave_normal; // already unit
                let local = indicatrix.axes.transpose() * k;

                let (n_slow, n_fast) = indicatrix.wave_indices(wave_normal);
                let (d_slow, d_fast) = indicatrix.eigen_polarizations(wave_normal);

                for (n, d_hat, prev) in [
                    (n_slow, d_slow, &mut prev_slow),
                    (n_fast, d_fast, &mut prev_fast),
                ] {
                    assert!(
                        (d_hat.length() - 1.0).abs() < 1e-4,
                        "{name}: eigenvector must be unit length at theta={theta}, got {}",
                        d_hat.length()
                    );

                    let x = 1.0 / (n * n);
                    let d_local = indicatrix.axes.transpose() * d_hat;
                    let e_dot_k = (local.z * b[2]).mul_add(
                        d_local.z,
                        (local.y * b[1]).mul_add(d_local.y, local.x * b[0] * d_local.x),
                    );
                    let residual = Vec3::new(
                        d_local.x.mul_add(x - b[0], local.x * e_dot_k),
                        d_local.y.mul_add(x - b[1], local.y * e_dot_k),
                        d_local.z.mul_add(x - b[2], local.z * e_dot_k),
                    );
                    assert!(
                        residual.length() < RESIDUAL_BOUND,
                        "{name}: eigen-equation residual too large at theta={theta} \
                         (wave_normal={wave_normal:?}): |residual|={} >= {RESIDUAL_BOUND}",
                        residual.length()
                    );

                    if let Some(p) = *prev {
                        let cos = p.dot(d_hat).clamp(-1.0, 1.0).abs();
                        assert!(
                            cos > 0.98,
                            "{name}: eigenvector direction should vary continuously \
                             (up to sign) between adjacent sweep samples at theta={theta}, \
                             got |dot|={cos}"
                        );
                    }
                    *prev = Some(d_hat);
                }
            }
        }
    }

    /// Pins `precise_root_near`'s discriminant reformulation against the expanded `B^2 - 4C`
    /// form of Fresnel's quadratic. The comparison runs in `f64`, so this test's own
    /// arithmetic does not share the `f32` rounding under scrutiny. It sweeps direction-cosine
    /// and principal `1/n^2` triples and checks the discriminants agree to a tight `f64`
    /// tolerance. The identity is algebraic, so a disagreement means a transcription error.
    #[test]
    fn discriminant_reformulation_matches_naive_b2_minus_4c() {
        fn naive_disc_sq(a: f64, bb: f64, cc: f64, p: f64, q: f64, r: f64) -> f64 {
            let big_b = cc.mul_add(p + q, bb.mul_add(p + r, a * (q + r)));
            let big_c = (cc * p).mul_add(q, (bb * p).mul_add(r, a * q * r));
            4.0f64.mul_add(-big_c, big_b * big_b)
        }

        fn reformulated_disc_sq(a: f64, bb: f64, cc: f64, p: f64, q: f64, r: f64) -> f64 {
            let xdiff = p - q;
            let ydiff = r - p;
            let a_plus_c = a + cc;
            let a_plus_bb = a + bb;
            let two_a_minus_bc = 2.0 * bb.mul_add(-cc, a);
            (a_plus_bb * a_plus_bb).mul_add(
                ydiff * ydiff,
                (two_a_minus_bc * xdiff).mul_add(ydiff, (a_plus_c * a_plus_c) * (xdiff * xdiff)),
            )
        }

        let cosine_triples: [(f64, f64, f64); 6] = [
            (0.046_512, 0.011_628, 0.941_860),
            (1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0),
            (0.7, 0.2, 0.1),
            (0.02, 0.9, 0.08),
            (0.5, 0.0, 0.5),
            (0.9999, 0.00005, 0.00005),
        ];
        let index_triples = [
            (
                1.0 / 1.60_f64.powi(2),
                1.0 / 1.65_f64.powi(2),
                1.0 / 1.75_f64.powi(2),
            ),
            (
                1.0 / 1.740_778_4_f64.powi(2),
                1.0 / 1.742_729_4_f64.powi(2),
                1.0 / 1.748_378_4_f64.powi(2),
            ),
            (
                1.0 / 1.4_f64.powi(2),
                1.0 / 2.4_f64.powi(2),
                1.0 / 2.49_f64.powi(2),
            ),
        ];

        for &(a, bb, cc) in &cosine_triples {
            assert!(
                (a + bb + cc - 1.0).abs() < 1e-9,
                "test premise: direction cosines squared must sum to 1"
            );
            for &(p, q, r) in &index_triples {
                let naive = naive_disc_sq(a, bb, cc, p, q, r);
                let reformulated = reformulated_disc_sq(a, bb, cc, p, q, r);
                let scale = naive.abs().max(reformulated.abs()).max(1e-12);
                assert!(
                    (naive - reformulated).abs() / scale < 1e-9,
                    "discriminant reformulation disagrees with naive B^2-4C: \
                     cosines=({a},{bb},{cc}) indices=({p},{q},{r}) naive={naive:e} \
                     reformulated={reformulated:e}"
                );
            }
        }
    }

    /// `poynting_direction` must reduce to zero walk-off (S == `k_hat`) whenever the
    /// electric field is already perpendicular to the wave normal (the isotropic /
    /// ordinary-ray case), and must be finite and unit length in general.
    #[test]
    fn poynting_direction_has_no_walk_off_when_e_is_transverse() {
        let k_hat = Vec3::new(0.3, 0.6, 0.74).normalize();
        let e_hat = k_hat.cross(Vec3::Y).normalize(); // exactly transverse to k_hat
        let s = poynting_direction(k_hat, e_hat);
        assert!(
            (s - k_hat).length() < 1e-4,
            "S should equal k_hat when E is exactly transverse, got {s:?}"
        );
    }

    /// `poynting_direction` must always return a finite unit vector, including for an
    /// E direction with a genuine (non-degenerate) component along `k_hat` (the walk-off
    /// case).
    #[test]
    fn poynting_direction_is_finite_unit_vector_with_walk_off() {
        let k_hat = Vec3::new(0.0, 0.0, 1.0);
        let e_hat = Vec3::new(0.1, 0.0, 0.99).normalize(); // tilted toward k_hat
        let s = poynting_direction(k_hat, e_hat);
        assert!(s.is_finite(), "S must be finite, got {s:?}");
        assert!(
            (s.length() - 1.0).abs() < 1e-4,
            "S must be unit length, got {}",
            s.length()
        );
        assert!(
            s.dot(e_hat).abs() < 1e-3,
            "S must be perpendicular to E, got dot={}",
            s.dot(e_hat)
        );
    }

    /// The axis frame of `AbsorptionTensor3::biaxial` is bit-identical to that of
    /// `BiaxialIndicatrix::from_gamma_axis`, since both call `stable_orthonormal_basis` on the
    /// same `gamma_axis`. The two `Mat3`s are compared column by column with `to_bits()`, over
    /// several non-axis-aligned `gamma_axis` directions. A drifting completion would score
    /// absorption against axes other than the eigenmodes' own.
    #[test]
    fn absorption_frame_is_bit_identical_to_index_frame() {
        let gamma_axes = [
            Vec3::Y,
            Vec3::X,
            Vec3::Z,
            Vec3::new(0.35, 0.82, -0.45).normalize(),
            Vec3::new(-0.6, 0.1, 0.79).normalize(),
        ];
        for gamma_axis in gamma_axes {
            let tensor = AbsorptionTensor3::biaxial(1.0, 2.0, 3.0, gamma_axis);
            let indicatrix = BiaxialIndicatrix::from_gamma_axis(1.6, 1.65, 1.75, gamma_axis);

            let pairs = [
                ("x_axis", tensor.axes.x_axis, indicatrix.axes.x_axis),
                ("y_axis", tensor.axes.y_axis, indicatrix.axes.y_axis),
                ("z_axis", tensor.axes.z_axis, indicatrix.axes.z_axis),
            ];
            for (label, t_col, i_col) in pairs {
                assert_eq!(
                    t_col.x.to_bits(),
                    i_col.x.to_bits(),
                    "gamma_axis={gamma_axis:?} {label}: x component bits differ (tensor={t_col:?}, indicatrix={i_col:?})"
                );
                assert_eq!(
                    t_col.y.to_bits(),
                    i_col.y.to_bits(),
                    "gamma_axis={gamma_axis:?} {label}: y component bits differ (tensor={t_col:?}, indicatrix={i_col:?})"
                );
                assert_eq!(
                    t_col.z.to_bits(),
                    i_col.z.to_bits(),
                    "gamma_axis={gamma_axis:?} {label}: z component bits differ (tensor={t_col:?}, indicatrix={i_col:?})"
                );
            }
        }
    }

    /// Pins the worked example: with `gamma_axis = +Y`, the deterministic
    /// `stable_orthonormal_basis` completion must place `alpha` on `+X`, `beta` on
    /// `-Z`, and `gamma` on `+Y` itself.
    #[test]
    fn absorption_frame_matches_worked_example_for_plus_y_gamma_axis() {
        let tensor = AbsorptionTensor3::biaxial(1.0, 2.0, 3.0, Vec3::Y);
        assert!(
            (tensor.axes.x_axis - Vec3::X).length() < 1e-6,
            "alpha axis should be +X, got {:?}",
            tensor.axes.x_axis
        );
        assert!(
            (tensor.axes.y_axis - (-Vec3::Z)).length() < 1e-6,
            "beta axis should be -Z, got {:?}",
            tensor.axes.y_axis
        );
        assert!(
            (tensor.axes.z_axis - Vec3::Y).length() < 1e-6,
            "gamma axis should be +Y, got {:?}",
            tensor.axes.z_axis
        );
    }

    /// Three-coefficient test: for a tensor with three genuinely distinct principal
    /// coefficients, `quadratic_form` evaluated exactly along each principal axis must
    /// return exactly that axis's own coefficient (not some blend with the other two).
    #[test]
    fn biaxial_tensor_quadratic_form_matches_each_principal_coefficient_on_axis() {
        let gamma_axis = Vec3::new(0.2, 0.6, 0.77).normalize();
        let (alpha, beta, gamma) = (1.5f32, 4.0f32, 9.0f32);
        let tensor = AbsorptionTensor3::biaxial(alpha, beta, gamma, gamma_axis);

        let alpha_axis = tensor.axes.x_axis;
        let beta_axis = tensor.axes.y_axis;

        assert!(
            (tensor.quadratic_form(alpha_axis) - alpha).abs() < 1e-4,
            "E along the alpha axis should give alpha ({alpha}), got {}",
            tensor.quadratic_form(alpha_axis)
        );
        assert!(
            (tensor.quadratic_form(beta_axis) - beta).abs() < 1e-4,
            "E along the beta axis should give beta ({beta}), got {}",
            tensor.quadratic_form(beta_axis)
        );
        assert!(
            (tensor.quadratic_form(gamma_axis) - gamma).abs() < 1e-4,
            "E along the gamma axis should give gamma ({gamma}), got {}",
            tensor.quadratic_form(gamma_axis)
        );
    }

    /// Degeneracy test: `AbsorptionTensor3::biaxial(a, a, b, axis)` (alpha == beta) must
    /// reduce to `AbsorptionTensor3::uniaxial(a, b, axis)` BIT-IDENTICALLY -- not just
    /// numerically close -- since both share the exact same `Vec3::new`/`Mat3::from_cols`
    /// construction over the exact same `stable_orthonormal_basis(axis)` call. Checked
    /// via `to_bits()` on every component of both `alpha` and `axes`.
    #[test]
    fn biaxial_tensor_alpha_beta_degenerate_matches_uniaxial_bit_exact() {
        let axis = Vec3::new(0.35, 0.82, -0.45).normalize();
        let (a, b) = (2.5f32, 7.25f32);

        let biaxial = AbsorptionTensor3::biaxial(a, a, b, axis);
        let uniaxial = AbsorptionTensor3::uniaxial(a, b, axis);

        assert_eq!(biaxial.alpha.x.to_bits(), uniaxial.alpha.x.to_bits());
        assert_eq!(biaxial.alpha.y.to_bits(), uniaxial.alpha.y.to_bits());
        assert_eq!(biaxial.alpha.z.to_bits(), uniaxial.alpha.z.to_bits());
        let axis_pairs = [
            ("x_axis", biaxial.axes.x_axis, uniaxial.axes.x_axis),
            ("y_axis", biaxial.axes.y_axis, uniaxial.axes.y_axis),
            ("z_axis", biaxial.axes.z_axis, uniaxial.axes.z_axis),
        ];
        for (label, b_col, u_col) in axis_pairs {
            assert_eq!(b_col.x.to_bits(), u_col.x.to_bits(), "{label} x");
            assert_eq!(b_col.y.to_bits(), u_col.y.to_bits(), "{label} y");
            assert_eq!(b_col.z.to_bits(), u_col.z.to_bits(), "{label} z");
        }

        // And, as a corollary, quadratic_form itself must agree bit-for-bit for any
        // direction (not just special ones), since it's computed purely from `alpha`
        // and `axes`, which the checks above show are identical.
        for d in [
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            Vec3::new(0.4, -0.5, 0.77).normalize(),
        ] {
            assert_eq!(
                biaxial.quadratic_form(d).to_bits(),
                uniaxial.quadratic_form(d).to_bits(),
                "quadratic_form must agree bit-exactly at d={d:?}"
            );
        }
    }

    /// The framed twin of `absorption_frame_is_bit_identical_to_index_frame`: with the
    /// second direction stated, `AbsorptionTensor3::biaxial_framed` and
    /// `BiaxialIndicatrix::from_frame` still build bit-identical frames, for a turn of
    /// zero (which also equals the unframed completion) and for several other turns.
    #[test]
    fn framed_absorption_frame_is_bit_identical_to_framed_index_frame() {
        use crate::optics::birefringence::alpha_axis_from_turn;

        let gamma_axes = [
            Vec3::Y,
            Vec3::new(0.35, 0.82, -0.45).normalize(),
            Vec3::new(-0.6, 0.1, 0.79).normalize(),
        ];
        for gamma_axis in gamma_axes {
            for turn_deg in [0.0f32, 30.0, 90.0, -45.0, 180.0] {
                let alpha_axis = alpha_axis_from_turn(gamma_axis, turn_deg);
                let tensor =
                    AbsorptionTensor3::biaxial_framed(1.0, 2.0, 3.0, gamma_axis, alpha_axis);
                let indicatrix =
                    BiaxialIndicatrix::from_frame(1.6, 1.65, 1.75, gamma_axis, alpha_axis);
                for (label, t_col, i_col) in [
                    ("x_axis", tensor.axes.x_axis, indicatrix.axes.x_axis),
                    ("y_axis", tensor.axes.y_axis, indicatrix.axes.y_axis),
                    ("z_axis", tensor.axes.z_axis, indicatrix.axes.z_axis),
                ] {
                    assert_eq!(
                        t_col.to_array().map(f32::to_bits),
                        i_col.to_array().map(f32::to_bits),
                        "gamma={gamma_axis:?} turn={turn_deg} {label}"
                    );
                }
                // The frame is orthonormal and right-handed (alpha x beta = gamma).
                let m = tensor.axes;
                assert!((m.x_axis.length() - 1.0).abs() < 1e-5);
                assert!((m.y_axis.length() - 1.0).abs() < 1e-5);
                assert!(m.x_axis.dot(m.y_axis).abs() < 1e-5);
                assert!(m.x_axis.dot(m.z_axis).abs() < 1e-5);
                assert!((m.x_axis.cross(m.y_axis) - m.z_axis).length() < 1e-5);
            }
        }
    }

    /// Biaxial indicatrices (real gem entries and a strongly birefringent one) with two
    /// gamma axes each: the cases the wave-index tests share.
    fn wave_index_test_indicatrices() -> Vec<BiaxialIndicatrix> {
        let tilted = Vec3::new(0.35, 0.82, -0.45).normalize();
        let mut out = Vec::new();
        for (n_alpha, n_beta, n_gamma) in [
            (1.740_778_7_f32, 1.742_729_4_f32, 1.748_359_4_f32),
            (1.610, 1.613, 1.620),
            (1.654, 1.672, 1.690),
            (1.629, 1.633, 1.639),
            (1.90, 1.95, 2.05),
        ] {
            for gamma_axis in [Vec3::Y, tilted] {
                out.push(BiaxialIndicatrix::from_gamma_axis(
                    n_alpha, n_beta, n_gamma, gamma_axis,
                ));
            }
        }
        out
    }

    /// The two indices of Fresnel's equation solved in `f64` with the classic quadratic
    /// formula, from the squared direction cosines `local` (renormalised to sum 1) and the
    /// principal indices. Returns `(n_slow, n_fast)`.
    fn fresnel_indices_f64(n: [f32; 3], local: Vec3) -> (f64, f64) {
        let (lx, ly, lz) = (f64::from(local.x), f64::from(local.y), f64::from(local.z));
        let (mut s1, mut s2, mut s3) = (lx * lx, ly * ly, lz * lz);
        let sum = s1 + s2 + s3;
        s1 /= sum;
        s2 /= sum;
        s3 /= sum;
        let b1 = 1.0 / (f64::from(n[0]) * f64::from(n[0]));
        let b2 = 1.0 / (f64::from(n[1]) * f64::from(n[1]));
        let b3 = 1.0 / (f64::from(n[2]) * f64::from(n[2]));
        let big_b = s1.mul_add(b2 + b3, s2.mul_add(b1 + b3, s3 * (b1 + b2)));
        let big_c = (s1 * b2).mul_add(b3, (s2 * b1).mul_add(b3, s3 * b1 * b2));
        let disc = big_b.mul_add(big_b, -4.0 * big_c).max(0.0).sqrt();
        let x_lo = 0.5 * (big_b - disc);
        let x_hi = f64::midpoint(big_b, disc);
        (1.0 / x_lo.sqrt(), 1.0 / x_hi.sqrt())
    }

    /// Both indices of `wave_indices` agree with an `f64` solve of Fresnel's equation on the
    /// same `f32` direction cosines, over a deterministic spread of directions (a hand-rolled
    /// LCG, uniform on the sphere), including directions next to the optic axes.
    #[test]
    fn the_biaxial_wave_indices_match_an_f64_solve_of_fresnels_equation() {
        const DIRECTIONS_PER_INDICATRIX: usize = 2_500;
        const TOLERANCE: f64 = 1e-6;

        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next_unit = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            // The top 16 bits as a fraction in [0, 1).
            f32::from(u16::try_from(state >> 48).expect("sixteen bits fit u16")) / 65_536.0
        };

        let mut worst = 0.0f64;
        for indicatrix in wave_index_test_indicatrices() {
            let n = [indicatrix.n_alpha, indicatrix.n_beta, indicatrix.n_gamma];
            for _ in 0..DIRECTIONS_PER_INDICATRIX {
                let z = 2.0f32.mul_add(next_unit(), -1.0);
                let phi = std::f32::consts::TAU * next_unit();
                let r = z.mul_add(-z, 1.0).max(0.0).sqrt();
                let direction = Vec3::new(r * phi.cos(), r * phi.sin(), z);
                let k = direction.normalize_or_zero();
                let local = indicatrix.axes.transpose() * k;
                let (slow64, fast64) = fresnel_indices_f64(n, local);
                let (slow, fast) = indicatrix.wave_indices(direction);
                let err_slow = (f64::from(slow) - slow64).abs();
                let err_fast = (f64::from(fast) - fast64).abs();
                worst = worst.max(err_slow).max(err_fast);
                assert!(
                    err_slow <= TOLERANCE && err_fast <= TOLERANCE,
                    "indices {n:?} direction {direction:?}: f32 ({slow}, {fast}) against \
                     f64 ({slow64}, {fast64})"
                );
            }
        }
        println!("worst wave-index difference against the f64 solve: {worst:e}");
    }

    /// Along each principal axis the two indices are the other two principal indices, and in
    /// the alpha-gamma plane one index is `n_beta` (the plane's ordinary-like mode).
    #[test]
    fn the_biaxial_wave_indices_are_exact_in_the_principal_planes() {
        // A few `f32` steps of an index up to 2.05 (one step there is 2.4e-7).
        const TOLERANCE: f32 = 1e-6;

        for indicatrix in wave_index_test_indicatrices() {
            let BiaxialIndicatrix {
                n_alpha,
                n_beta,
                n_gamma,
                axes,
            } = indicatrix;
            let sorted = |a: f32, b: f32| if a >= b { (a, b) } else { (b, a) };

            for (axis, other_a, other_b) in [
                (axes.x_axis, n_beta, n_gamma),
                (axes.y_axis, n_alpha, n_gamma),
                (axes.z_axis, n_alpha, n_beta),
            ] {
                let (slow, fast) = indicatrix.wave_indices(axis);
                let (want_slow, want_fast) = sorted(other_a, other_b);
                assert!(
                    (slow - want_slow).abs() <= TOLERANCE && (fast - want_fast).abs() <= TOLERANCE,
                    "indices ({n_alpha}, {n_beta}, {n_gamma}) along {axis:?}: got \
                     ({slow}, {fast}), expected ({want_slow}, {want_fast})"
                );
            }

            for step in 1..16 {
                let t = std::f32::consts::FRAC_PI_2 * (step as f32) / 16.0;
                let direction = axes.x_axis * t.sin() + axes.z_axis * t.cos();
                let (slow, fast) = indicatrix.wave_indices(direction);
                let nearest = (slow - n_beta).abs().min((fast - n_beta).abs());
                assert!(
                    nearest <= TOLERANCE,
                    "indices ({n_alpha}, {n_beta}, {n_gamma}) in the alpha-gamma plane at \
                     t={t}: ({slow}, {fast}) holds no index within {TOLERANCE} of {n_beta}"
                );
            }
        }
    }

    /// On an optic axis (`s2 = 0`, `s1 = p / (p + q)` with `p = b_alpha - b_beta` and
    /// `q = b_beta - b_gamma`) both indices equal `n_beta`.
    #[test]
    fn the_biaxial_wave_indices_meet_on_an_optic_axis() {
        const TOLERANCE: f32 = 1e-6;

        for indicatrix in wave_index_test_indicatrices() {
            let BiaxialIndicatrix {
                n_alpha,
                n_beta,
                n_gamma,
                axes,
            } = indicatrix;
            let b_alpha = 1.0 / (f64::from(n_alpha) * f64::from(n_alpha));
            let b_beta = 1.0 / (f64::from(n_beta) * f64::from(n_beta));
            let b_gamma = 1.0 / (f64::from(n_gamma) * f64::from(n_gamma));
            let p = b_alpha - b_beta;
            let q = b_beta - b_gamma;
            let s1 = p / (p + q);
            let s3 = 1.0 - s1;
            for sign in [1.0f64, -1.0] {
                #[expect(clippy::cast_possible_truncation, reason = "direction rounded to f32")]
                let local = Vec3::new(s1.sqrt() as f32, 0.0, (sign * s3.sqrt()) as f32);
                let direction = axes * local;
                let (slow, fast) = indicatrix.wave_indices(direction);
                assert!(
                    (slow - n_beta).abs() <= TOLERANCE && (fast - n_beta).abs() <= TOLERANCE,
                    "indices ({n_alpha}, {n_beta}, {n_gamma}) on the optic axis {direction:?}: \
                     ({slow}, {fast}) against n_beta {n_beta}"
                );
            }
        }
    }

    /// The `1/n_i^2` coefficients computed directly from the three indices.
    fn reference_b_coeffs(n: [f32; 3]) -> [f32; 3] {
        [
            1.0 / (n[0] * n[0]),
            1.0 / (n[1] * n[1]),
            1.0 / (n[2] * n[2]),
        ]
    }

    /// The two-root test the closed forms are selected by.
    fn reference_degenerate(a: f32, b: f32) -> bool {
        let scale = a.abs().max(b.abs()).max(1.0);
        (a - b).abs() <= f32::EPSILON.sqrt() * scale
    }

    /// The uniaxial closed form, `(n_slow, n_fast)`.
    fn reference_uniaxial(k: Vec3, c_axis: Vec3, n_o: f32, n_e: f32) -> (f32, f32) {
        let theta = k.dot(c_axis).clamp(-1.0, 1.0).abs().acos();
        let n_eff = BirefringenceParams::effective_extraordinary_index(n_o, n_e, theta);
        (n_o.max(n_eff), n_o.min(n_eff))
    }

    /// `wave_indices` with every constant recomputed from the three indices on the call.
    fn reference_wave_indices(n: [f32; 3], axes: Mat3, wave_normal: Vec3) -> (f32, f32) {
        let k = wave_normal.normalize_or_zero();
        let alpha_beta = reference_degenerate(n[0], n[1]);
        let beta_gamma = reference_degenerate(n[1], n[2]);
        if alpha_beta && beta_gamma {
            let mean = (n[0] + n[1] + n[2]) / 3.0;
            return (mean, mean);
        }
        if alpha_beta {
            return reference_uniaxial(k, axes.z_axis, f32::midpoint(n[0], n[1]), n[2]);
        }
        if beta_gamma {
            return reference_uniaxial(k, axes.x_axis, f32::midpoint(n[1], n[2]), n[0]);
        }

        let local = axes.transpose() * k;
        let (a2, b2, g2) = (local.x * local.x, local.y * local.y, local.z * local.z);
        let [n_alpha, n_beta, n_gamma] = n;
        let nb2 = n_beta * n_beta;
        let b_mid = 1.0 / nb2;
        let p = (n_beta - n_alpha) * (n_beta + n_alpha) / ((n_alpha * n_alpha) * nb2);
        let q = (n_gamma - n_beta) * (n_gamma + n_beta) / (nb2 * (n_gamma * n_gamma));
        let lin = q.mul_add(a2 + b2, -(p * (b2 + g2)));
        let prod = b2 * p * q;
        let disc = lin.mul_add(lin, 4.0 * prod).max(0.0).sqrt();
        let (y_lo, y_hi) = if lin >= 0.0 {
            let y_lo = -0.5 * (lin + disc);
            (y_lo, if y_lo == 0.0 { 0.0 } else { -prod / y_lo })
        } else {
            let y_hi = 0.5 * (disc - lin);
            (if y_hi == 0.0 { 0.0 } else { -prod / y_hi }, y_hi)
        };
        let x_lo = b_mid + y_lo;
        let x_hi = b_mid + y_hi;
        (1.0 / x_lo.max(1e-12).sqrt(), 1.0 / x_hi.max(1e-12).sqrt())
    }

    /// A hashed unit direction for the sample `i` of the stream `seed`.
    fn hashed_unit_direction(seed: u32, i: u32) -> Vec3 {
        let mut state = seed.wrapping_mul(0x9E37_79B9) ^ i.wrapping_mul(0x85EB_CA6B);
        let mut component = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let top = u16::try_from(state >> 16).expect("16 bits");
            f32::from(top) / 32_768.0 - 1.0
        };
        let v = Vec3::new(component(), component(), component());
        if v.length_squared() > 1e-4 {
            v.normalize()
        } else {
            Vec3::X
        }
    }

    /// The components of a vector as bit patterns.
    fn vec_bits(v: Vec3) -> [u32; 3] {
        v.to_array().map(f32::to_bits)
    }

    /// Every index, eigenvector and Poynting direction equals, bit for bit, the reference forms
    /// kept beside this test: a guard for any later change of where the constants are computed.
    #[test]
    fn the_modes_equal_their_reference_forms() {
        let tilted = Vec3::new(0.35, 0.82, -0.45).normalize();
        let indicatrices = [
            BiaxialIndicatrix::from_gamma_axis(1.619, 1.620, 1.627, Vec3::Y),
            BiaxialIndicatrix::from_gamma_axis(1.65, 1.70, 1.76, Vec3::Z),
            BiaxialIndicatrix::from_gamma_axis(1.65, 1.70, 1.76, tilted),
        ];

        for (seed, indicatrix) in (1u32..).zip(indicatrices) {
            let n = [indicatrix.n_alpha, indicatrix.n_beta, indicatrix.n_gamma];
            let want_b = reference_b_coeffs(n);
            assert_eq!(
                indicatrix.b_coeffs().map(f32::to_bits),
                want_b.map(f32::to_bits),
                "b_coeffs for indices {n:?}"
            );

            for i in 0..2_000 {
                let k = hashed_unit_direction(seed, i);

                let (slow, fast) = indicatrix.wave_indices(k);
                let (want_slow, want_fast) = reference_wave_indices(n, indicatrix.axes, k);
                assert_eq!(
                    (slow.to_bits(), fast.to_bits()),
                    (want_slow.to_bits(), want_fast.to_bits()),
                    "wave_indices for indices {n:?} along {k:?}"
                );

                let (d_slow, d_fast) = indicatrix.eigen_polarizations(k);
                for want_slow_mode in [true, false] {
                    let (index, d_hat) = if want_slow_mode {
                        (slow, d_slow)
                    } else {
                        (fast, d_fast)
                    };
                    let e_hat = indicatrix.d_to_e_direction(d_hat);
                    let poynting = poynting_direction(k, e_hat);

                    let state = indicatrix.mode_state(k, want_slow_mode);
                    assert_eq!(
                        state.index.to_bits(),
                        index.to_bits(),
                        "mode index for indices {n:?} along {k:?}"
                    );
                    assert_eq!(vec_bits(state.d_hat), vec_bits(d_hat), "d_hat along {k:?}");
                    assert_eq!(vec_bits(state.e_hat), vec_bits(e_hat), "e_hat along {k:?}");
                    assert_eq!(
                        vec_bits(state.poynting),
                        vec_bits(poynting),
                        "poynting along {k:?}"
                    );
                }
            }
        }
    }

    /// `mode_state_memo` answers every request with the bits `mode_state` gives for the same
    /// input, whatever the order of indicatrices, directions and modes: repeats, a change of
    /// mode, a change of indicatrix and a change of direction all included.
    #[test]
    fn the_mode_memo_returns_the_direct_solve() {
        let tilted = Vec3::new(0.35, 0.82, -0.45).normalize();
        let strong = BiaxialIndicatrix::from_gamma_axis(1.90, 1.95, 2.05, Vec3::Y);
        let tilted_axes = BiaxialIndicatrix::from_gamma_axis(1.65, 1.70, 1.76, tilted);

        for i in 0..200 {
            let k1 = hashed_unit_direction(7, i);
            let k2 = hashed_unit_direction(11, i);
            let requests = [
                (strong, k1, true),
                (strong, k1, true),
                (strong, k1, false),
                (tilted_axes, k1, true),
                (strong, k1, true),
                (strong, k2, true),
                (strong, k2, true),
                (tilted_axes, k2, false),
                (tilted_axes, k2, false),
                (strong, k1, false),
            ];
            for (indicatrix, k, slow) in requests {
                let memo = indicatrix.mode_state_memo(k, slow);
                let direct = indicatrix.mode_state(k, slow);
                assert_eq!(
                    memo.index.to_bits(),
                    direct.index.to_bits(),
                    "index along {k:?} slow={slow}"
                );
                assert_eq!(
                    vec_bits(memo.d_hat),
                    vec_bits(direct.d_hat),
                    "d_hat along {k:?}"
                );
                assert_eq!(
                    vec_bits(memo.e_hat),
                    vec_bits(direct.e_hat),
                    "e_hat along {k:?}"
                );
                assert_eq!(
                    vec_bits(memo.poynting),
                    vec_bits(direct.poynting),
                    "poynting along {k:?}"
                );
            }
        }
    }
}
