//! Tests of the uniaxial Fresnel closed form.
//!
//! They cover the isotropic limit against the scalar Fresnel
//! formulas, energy conservation (including TIR) at both interfaces, the normal-incidence
//! special case, the divergence from the scalar effective-index approximation for Rutile,
//! the Mueller-matrix conversion, and the batched entry solve, which must match the
//! unbatched one bit for bit.

use super::{
    complex::Cplx,
    entry::entry_solve,
    entry_incidence_frame, entry_solve_pair, entry_solve_pair_with_incidence,
    frame::{UniaxialFrame, uniaxial_q_roots},
    internal::internal_solve,
    mueller::jones_to_mueller,
    reference::{
        reference_extraordinary_mode_fields, reference_ordinary_mode_fields, reference_poynting_z,
    },
};
use glam::Vec3;

fn frame_for(ang_deg: f32, c_axis: Vec3) -> UniaxialFrame {
    let theta = ang_deg.to_radians();
    let cos_i = theta.cos();
    let sin_i = theta.sin();
    let k_hat = Vec3::new(sin_i, 0.0, cos_i);
    let normal = Vec3::new(0.0, 0.0, -1.0); // (-k_hat).dot(normal) == cos_i
    UniaxialFrame::build(k_hat, normal, c_axis, cos_i)
}

/// With `n_o == n_e` the boundary solve must reproduce the scalar `r_s`/`r_p` Fresnel
/// formulas, including their sign convention, and leave no cross-polarized reflection.
#[test]
fn entry_solve_matches_existing_scalar_fresnel_at_zero_birefringence() {
    let n = 1.7f32;
    for ang in [0.0f32, 15.0, 30.0, 45.0, 60.0, 75.0] {
        let frame = frame_for(ang, Vec3::Y);
        for incident_s in [true, false] {
            let sol = entry_solve(1.0, n, n, Vec3::Y, &frame, incident_s);
            let cos_t = (1.0 - frame.sin_i * frame.sin_i / (n * n)).max(0.0).sqrt();
            let r_s_expected = n.mul_add(-cos_t, frame.cos_i) / n.mul_add(cos_t, frame.cos_i);
            let expected_r_p = n.mul_add(frame.cos_i, -cos_t) / n.mul_add(frame.cos_i, cos_t);
            let (got, expected) = if incident_s {
                (sol.r_s.re, r_s_expected)
            } else {
                (sol.r_p.re, expected_r_p)
            };
            assert!(
                (got - expected).abs() < 1e-4,
                "ang={ang} incident_s={incident_s}: got {got}, expected {expected}"
            );
            let (cross, cross_im) = if incident_s {
                (sol.r_p, sol.r_s.im)
            } else {
                (sol.r_s, sol.r_p.im)
            };
            assert!(
                cross.norm_sqr().sqrt() < 1e-4 && cross_im.abs() < 1e-4,
                "cross-polarization reflection must vanish at zero birefringence: {cross:?}"
            );
        }
    }
}

/// R + T == 1 (Poynting-projected) at an entry interface, across materials, optic-axis
/// orientations and angles.
#[test]
fn entry_energy_conservation_holds_across_materials_axes_and_angles() {
    let materials = [(1.925f32, 1.984f32), (2.65, 2.67), (2.616, 2.903)];
    let axes = [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::new(0.4, 0.5, 0.767_2).normalize(),
        Vec3::new(-0.3, 0.8, 0.514_8).normalize(),
    ];
    let mut worst = 0.0f32;
    for (n_o, n_e) in materials {
        for &c_axis in &axes {
            for ang in [0.0f32, 15.0, 30.0, 45.0, 60.0, 75.0] {
                let frame = frame_for(ang, c_axis);
                let k_hat = Vec3::new(frame.sin_i, 0.0, frame.cos_i);
                if k_hat.dot(c_axis).abs() > 0.999_999 {
                    continue; // wave normal parallel to the optic axis: degenerate
                }
                for incident_s in [true, false] {
                    let sol = entry_solve(1.0, n_o, n_e, c_axis, &frame, incident_s);
                    let roots = uniaxial_q_roots(n_o, n_e, &frame, frame.sin_i);
                    let fo = reference_ordinary_mode_fields(
                        n_o,
                        c_axis,
                        frame.that,
                        frame.zhat,
                        frame.sin_i,
                        roots.qo_plus,
                    );
                    let fe = reference_extraordinary_mode_fields(
                        n_o,
                        n_e,
                        c_axis,
                        frame.that,
                        frame.zhat,
                        frame.sin_i,
                        roots.qe_plus,
                    );
                    // Incident flux with `reference_poynting_z`'s 0.5 time-average factor,
                    // matching sz_o and sz_e, which come from the same function.
                    let inc_flux = 0.5 * frame.cos_i;
                    let sz_o = reference_poynting_z(&fo, sol.t_o, frame.zhat);
                    let sz_e = reference_poynting_z(&fe, sol.t_e, frame.zhat);
                    let r_total = sol.r_s.norm_sqr() + sol.r_p.norm_sqr();
                    let t_total = (sz_o + sz_e) / inc_flux;
                    let err = (r_total + t_total - 1.0).abs();
                    worst = worst.max(err);
                }
            }
        }
    }
    assert!(
        worst < 1e-4,
        "entry R+T should equal 1 (Poynting-projected) to numerical precision, worst_err={worst}"
    );
}

/// R + T == 1 (Poynting-projected) at the internal-reflection/exit interface, including
/// TIR cases with an evanescent transmitted wave.
#[test]
fn internal_exit_energy_conservation_holds_including_tir() {
    let materials = [(1.925f32, 1.984f32), (2.65, 2.67), (2.616, 2.903)];
    let axes = [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::new(0.4, 0.5, 0.767_2).normalize(),
    ];
    let mut worst = 0.0f32;
    let mut tir_cases = 0u32;
    for (n_o, n_e) in materials {
        for &c_axis in &axes {
            for ang in [0.0f32, 20.0, 35.0, 50.0, 65.0, 80.0] {
                let frame = frame_for(ang, c_axis);
                let k_hat = Vec3::new(frame.sin_i, 0.0, frame.cos_i);
                if k_hat.dot(c_axis).abs() > 0.999_999 {
                    continue;
                }
                for incident_is_ordinary in [true, false] {
                    let n_inc = if incident_is_ordinary {
                        n_o
                    } else {
                        let cos_kc = frame.gamma.mul_add(frame.cos_i, frame.alpha * frame.sin_i);
                        let sin2 = cos_kc.mul_add(-cos_kc, 1.0).max(0.0);
                        1.0 / (cos_kc * cos_kc / (n_o * n_o) + sin2 / (n_e * n_e)).sqrt()
                    };
                    let sol = internal_solve(n_inc, n_o, n_e, c_axis, &frame, incident_is_ordinary);
                    let big_k = n_inc * frame.sin_i;
                    if big_k > 1.0 {
                        tir_cases += 1;
                    }
                    // `sol.flux_inc` is the incident mode's own Poynting flux. It is not
                    // `n_inc * cos_i` in general: the extraordinary Poynting vector walks
                    // off the wave normal (see `flux_inc`).
                    let inc_flux = sol.flux_inc;
                    let sz_ro = sol.r_o.norm_sqr() * sol.flux_ro;
                    let sz_ext = sol.r_e.norm_sqr() * sol.flux_re;
                    let r_total = (sz_ro + sz_ext) / inc_flux;
                    let t_total = sol
                        .t_p
                        .norm_sqr()
                        .mul_add(sol.flux_tp, sol.t_s.norm_sqr() * sol.flux_ts)
                        / inc_flux;
                    let err = (r_total + t_total - 1.0).abs();
                    worst = worst.max(err);
                }
            }
        }
    }
    assert!(
        tir_cases > 20,
        "test setup should exercise real TIR cases, got {tir_cases}"
    );
    assert!(
        worst < 1e-3,
        "internal R+T should equal 1 (Poynting-projected) including TIR, worst_err={worst}"
    );
}

/// Past the incident wave's own critical angle (`n_inc * sin_i > 1`) the transmitted wave is
/// evanescent and the two reflected modes carry all of the incident flux, so
/// `internal_solve`'s total reflectance is 1. The TIR bounce relies on this identity to skip
/// the solve for every non-hero channel, so this bounds the image change of that shortcut. The
/// bound is the f32 solve's own, as in `internal_exit_energy_conservation_holds_including_tir`
/// (the cases here reach 89 degrees and a birefringence of 0.3).
#[test]
fn internal_total_reflectance_is_one_past_the_critical_angle() {
    let mut state = 11u64;
    let mut worst = 0.0f32;
    let mut cases = 0u32;
    for _ in 0..4000 {
        let ang_deg = 89.0 * lcg(&mut state).abs();
        let c_axis = Vec3::new(lcg(&mut state), lcg(&mut state), lcg(&mut state))
            .try_normalize()
            .unwrap_or(Vec3::Y);
        let n_o = 1.2f32.mul_add(lcg(&mut state).abs(), 1.5);
        let n_e = 0.3f32.mul_add(lcg(&mut state), n_o);
        let frame = frame_for(ang_deg, c_axis);
        let k_hat = Vec3::new(frame.sin_i, 0.0, frame.cos_i);
        if k_hat.dot(c_axis).abs() > 0.999 || (n_o - n_e).abs() < 1e-3 {
            continue;
        }
        for incident_is_ordinary in [true, false] {
            let n_inc = if incident_is_ordinary {
                n_o
            } else {
                let cos_kc = frame.gamma.mul_add(frame.cos_i, frame.alpha * frame.sin_i);
                let sin2 = cos_kc.mul_add(-cos_kc, 1.0).max(0.0);
                1.0 / (cos_kc * cos_kc / (n_o * n_o) + sin2 / (n_e * n_e)).sqrt()
            };
            if n_inc * frame.sin_i <= 1.0 {
                continue;
            }
            let sol = internal_solve(n_inc, n_o, n_e, c_axis, &frame, incident_is_ordinary);
            let ord_pow = sol.r_o.norm_sqr() * sol.flux_ro;
            let ext_pow = sol.r_e.norm_sqr() * sol.flux_re;
            let r_total = (ord_pow + ext_pow) / sol.flux_inc.max(1e-12);
            worst = worst.max((r_total - 1.0).abs());
            cases += 1;
        }
    }
    assert!(
        cases > 500,
        "test setup should exercise many TIR cases, got {cases}"
    );
    assert!(
        worst < 1e-3,
        "total reflectance past the critical angle should be 1, worst deviation {worst}"
    );
}

/// Normal incidence, optic axis in the surface plane: the closed form must reduce
/// to the pure ordinary/extraordinary Fresnel identities (matching this crate's own
/// `r_s`/`r_p` sign convention -- see the zero-birefringence test above for why
/// `r_s` at normal incidence is `(n1-n)/(n1+n)`, i.e. `-(n-1)/(n+1)`, while `r_p` is
/// `+(n-1)/(n+1)`).
#[test]
fn normal_incidence_inplane_axis_gives_pure_ordinary_extraordinary_fresnel() {
    let n_o = 1.925f32;
    let n_e = 1.984f32;
    let frame = frame_for(0.0, Vec3::X); // c_axis == that, in the surface plane
    let sol_s = entry_solve(1.0, n_o, n_e, Vec3::X, &frame, true);
    let sol_p = entry_solve(1.0, n_o, n_e, Vec3::X, &frame, false);
    let r_o_expected = (1.0 - n_o) / (1.0 + n_o);
    let expected_r_e = (n_e - 1.0) / (n_e + 1.0);
    assert!((sol_s.r_s.re - r_o_expected).abs() < 1e-4);
    assert!(sol_s.r_p.norm_sqr().sqrt() < 1e-4);
    assert!((sol_p.r_p.re - expected_r_e).abs() < 1e-4);
    assert!(sol_p.r_s.norm_sqr().sqrt() < 1e-4);
}

/// Rutile's birefringence is large enough that the closed-form entry reflectance differs
/// clearly from the scalar effective-index approximation (a single isotropic Fresnel
/// evaluated at `BirefringenceParams::effective_extraordinary_index`). The geometry is
/// oblique, with the optic axis out of the plane of incidence, so s/p and o/e coupling is
/// present.
///
/// The comparison uses the p-incident reflectance `|r_pp|^2`. In the unpolarized average
/// the coupling terms partly cancel, which hides the deviation. At this fixed geometry the
/// deviation depends on the indices only through `(n_e - n_o) / n_o`; the window of 8 to 25
/// percent brackets the roughly 15 percent expected for Rutile.
#[test]
fn rutile_fresnel_diverges_from_isotropic_effective_index_approximation_by_about_15_percent() {
    use crate::optics::{birefringence::BirefringenceParams, materials::GemMaterial};

    let rutile = GemMaterial::by_name("Rutile").expect("Rutile must be a built-in material");
    let n_o = rutile.dispersion.evaluate(589.3);
    let n_e = rutile.extraordinary_index_at(589.3, n_o);
    assert!(
        (n_e - n_o - rutile.birefringence_delta).abs() < 1e-3
            && (rutile.birefringence_delta - 0.2957).abs() < 1e-4,
        "test premise: Rutile's birefringence should be +0.2957, got n_o={n_o} n_e={n_e}"
    );

    let c_axis = Vec3::new(0.05, 0.95, 0.3).normalize();
    let frame = frame_for(20.0, c_axis);
    let k_hat = Vec3::new(frame.sin_i, 0.0, frame.cos_i);

    // Scalar approximation: a single "effective index"
    // (`effective_extraordinary_index`), plain isotropic p-polarized Fresnel
    // reflectance at that one index.
    let theta_c = k_hat.dot(c_axis).clamp(-1.0, 1.0).abs().acos();
    let n_eff = BirefringenceParams::effective_extraordinary_index(n_o, n_e, theta_c);
    let cos_t_scalar = (frame.sin_i / n_eff)
        .mul_add(-(frame.sin_i / n_eff), 1.0)
        .max(0.0)
        .sqrt();
    let r_p_scalar =
        n_eff.mul_add(frame.cos_i, -cos_t_scalar) / n_eff.mul_add(frame.cos_i, cos_t_scalar);
    let r_pp_scalar_sq = r_p_scalar * r_p_scalar;

    // Closed form: the true p-incident, p-reflected power `|r_pp|^2`.
    let sol_p = entry_solve(1.0, n_o, n_e, c_axis, &frame, false);
    let r_pp_closed_sq = sol_p.r_p.norm_sqr();

    let relative_deviation = (r_pp_closed_sq - r_pp_scalar_sq).abs() / r_pp_scalar_sq;
    assert!(
        (0.08..=0.25).contains(&relative_deviation),
        "Rutile's closed-form |r_pp|^2 (={r_pp_closed_sq}) should diverge from the \
         effective-index approximation r_p^2 (={r_pp_scalar_sq}) by roughly 15% -- got {:.2}%",
        relative_deviation * 100.0
    );
}

/// [`jones_to_mueller`] fed a real diagonal Jones matrix `diag(r_s, r_p)` must
/// reproduce `MuellerMatrix::fresnel_reflection(r_s, r_p)` exactly.
#[test]
fn jones_to_mueller_matches_existing_diagonal_fresnel_reflection() {
    use crate::optics::polarization::MuellerMatrix;
    let r_s = 0.42f32;
    let r_p = -0.17f32;
    let got = jones_to_mueller(Cplx::re(r_s), Cplx::ZERO, Cplx::ZERO, Cplx::re(r_p));
    let expected = MuellerMatrix::fresnel_reflection(r_s, r_p);
    for i in 0..4 {
        for j in 0..4 {
            let g = got.col(j)[i];
            let e = expected.col(j)[i];
            assert!((g - e).abs() < 1e-5, "[{i}][{j}]: got {g}, expected {e}");
        }
    }
}

/// Small deterministic LCG, so the tests need no RNG dependency.
fn lcg(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1);
    // The top 32 bits of the state: uniform over `[0, 1]`, so the result spans `[-1, 1]`.
    (((*state >> 32) as f32) / u32::MAX as f32).mul_add(2.0, -1.0)
}

/// One [`super::EntryIncidenceFrame`] shared by several `(n_o, n_e)` pairs must give results
/// bit-identical, field for field, to [`entry_solve_pair`], which builds a fresh frame for each
/// pair: the frame holds the incidence side only and carries no crystal index. The check covers
/// random angles, optic-axis orientations and index pairs of both signs of birefringence. No
/// floating-point operation is reordered, so the results must match exactly, not just
/// closely.
#[test]
fn shared_incidence_frame_matches_a_fresh_frame_bitwise() {
    let mut state = 7u64;
    for _ in 0..500 {
        let ang_deg = 80.0 * lcg(&mut state).abs();
        let c_axis = Vec3::new(lcg(&mut state), lcg(&mut state), lcg(&mut state))
            .try_normalize()
            .unwrap_or(Vec3::Y);
        let frame = frame_for(ang_deg, c_axis);
        // Built once and shared by the three index pairs below, as in
        // `apply_uniaxial_entry_bounce`.
        let inc = entry_incidence_frame(1.0, &frame);
        for _ in 0..3 {
            let n_o = 0.6f32.mul_add(lcg(&mut state).abs(), 1.4);
            let n_e = 0.3f32.mul_add(lcg(&mut state), n_o);
            shared_frame_pair_is_bit_identical(&frame, &inc, (n_o, n_e), (ang_deg, c_axis));
        }
    }
}

/// Asserts that solving with the shared `inc` equals `entry_solve_pair`'s fresh-frame result.
fn shared_frame_pair_is_bit_identical(
    frame: &UniaxialFrame,
    inc: &super::EntryIncidenceFrame,
    (n_o, n_e): (f32, f32),
    (ang_deg, c_axis): (f32, Vec3),
) {
    // Fresh frame: `entry_solve_pair` builds its own EntryIncidenceFrame on every call.
    let (scalar_s, scalar_p) = entry_solve_pair(1.0, n_o, n_e, c_axis, frame);
    let (batched_s, batched_p) = entry_solve_pair_with_incidence(inc, 1.0, n_o, n_e, c_axis, frame);

    let cplx_bits_eq =
        |a: Cplx, b: Cplx| a.re.to_bits() == b.re.to_bits() && a.im.to_bits() == b.im.to_bits();
    for (label, s, b) in [
        ("s_incident", scalar_s, batched_s),
        ("p_incident", scalar_p, batched_p),
    ] {
        assert!(
            cplx_bits_eq(s.r_s, b.r_s)
                && cplx_bits_eq(s.r_p, b.r_p)
                && cplx_bits_eq(s.t_o, b.t_o)
                && cplx_bits_eq(s.t_e, b.t_e)
                && s.flux_o.to_bits() == b.flux_o.to_bits()
                && s.flux_e.to_bits() == b.flux_e.to_bits()
                && s.o_hat == b.o_hat
                && s.e_hat == b.e_hat,
            "{label}: shared-frame result must be bit-identical to a fresh frame at \
             ang_deg={ang_deg} c_axis={c_axis:?} n_o={n_o} n_e={n_e} \
             (fresh r_s={:?}, shared r_s={:?})",
            s.r_s,
            b.r_s
        );
    }
}

// The comparison banks of the 2x2 solves against the 4x4 reference live in `tests_bank.rs`.
mod bank_tests;

/// `R + T` (Poynting-projected) and the total reflectance `|r_s|^2 + |r_p|^2` of an entry solve
/// at `ang_deg`, for one incident polarization.
fn entry_energy_and_reflectance(
    (n_o, n_e): (f32, f32),
    c_axis: Vec3,
    ang_deg: f32,
    incident_s: bool,
) -> (f32, f32) {
    let frame = frame_for(ang_deg, c_axis);
    let sol = entry_solve(1.0, n_o, n_e, c_axis, &frame, incident_s);
    let roots = uniaxial_q_roots(n_o, n_e, &frame, frame.sin_i);
    let fo = reference_ordinary_mode_fields(
        n_o,
        c_axis,
        frame.that,
        frame.zhat,
        frame.sin_i,
        roots.qo_plus,
    );
    let fe = reference_extraordinary_mode_fields(
        n_o,
        n_e,
        c_axis,
        frame.that,
        frame.zhat,
        frame.sin_i,
        roots.qe_plus,
    );
    let inc_flux = 0.5 * frame.cos_i;
    let sz_o = reference_poynting_z(&fo, sol.t_o, frame.zhat);
    let sz_e = reference_poynting_z(&fe, sol.t_e, frame.zhat);
    let r_total = sol.r_s.norm_sqr() + sol.r_p.norm_sqr();
    (r_total + (sz_o + sz_e) / inc_flux, r_total)
}

/// The incidence angles straddle the historical frame switch. Energy and reflection
/// must vary continuously for the same lab polarization across these angles.
#[test]
fn the_entry_solve_is_continuous_across_the_normal_incidence_frame_switch() {
    let c_axis = Vec3::new(0.3, 0.8, 0.5).normalize();
    // sin_i is about 0.98e-5 and 1.03e-5.
    let (below, above) = (5.6e-4f32, 5.9e-4f32);
    assert!(below.to_radians().sin() < 1e-5 && above.to_radians().sin() > 1e-5);
    for indices in [(1.925f32, 1.984f32), (2.616, 2.903)] {
        for incident_s in [true, false] {
            let (sum_below, r_below) =
                entry_energy_and_reflectance(indices, c_axis, below, incident_s);
            let (sum_above, r_above) =
                entry_energy_and_reflectance(indices, c_axis, above, incident_s);
            // The neighbouring energy test allows 1e-4.
            assert!(
                (sum_below - 1.0).abs() < 1e-4 && (sum_above - 1.0).abs() < 1e-4,
                "{indices:?} s={incident_s}: R+T {sum_below} / {sum_above}"
            );
            assert!(
                (r_below - r_above).abs() < 1e-5,
                "{indices:?} s={incident_s}: R {r_below} vs {r_above}"
            );
        }
    }
}

mod linalg_tests;
