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
    frame::{UniaxialFrame, extraordinary_frame_mode, ordinary_frame_mode, uniaxial_q_roots},
    internal::internal_solve,
    linalg::{solve2, solve2_two_rhs, solve4, solve4_two_rhs},
    mueller::{jones_to_mueller, mode_power},
    reference::{
        reference_entry_solve_pair, reference_extraordinary_mode_fields, reference_internal_solve,
        reference_ordinary_mode_fields, reference_poynting_z, reference_poynting_z_unit,
        reference_tangential_components,
    },
};
use crate::optics::polarization::StokesVector;
use glam::{Vec3, Vec4};

fn frame_for(ang_deg: f32, c_axis: Vec3) -> UniaxialFrame {
    let theta = ang_deg.to_radians();
    let cos_i = theta.cos();
    let sin_i = theta.sin();
    let k_hat = Vec3::new(sin_i, 0.0, cos_i);
    let normal = Vec3::new(0.0, 0.0, -1.0); // (-k_hat).dot(normal) == cos_i
    UniaxialFrame::build(k_hat, normal, c_axis, cos_i, sin_i)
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
#[expect(
    clippy::similar_names,
    reason = "ro_pow/re_pow are the ordinary/extraordinary reflected powers, named as in apply_tir_bounce"
)]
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
            let ro_pow = sol.r_o.norm_sqr() * sol.flux_ro;
            let re_pow = sol.r_e.norm_sqr() * sol.flux_re;
            let r_total = (ro_pow + re_pow) / sol.flux_inc.max(1e-12);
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
    let cos_t_old = (frame.sin_i / n_eff)
        .mul_add(-(frame.sin_i / n_eff), 1.0)
        .max(0.0)
        .sqrt();
    let r_p_old = n_eff.mul_add(frame.cos_i, -cos_t_old) / n_eff.mul_add(frame.cos_i, cos_t_old);
    let r_pp_old_sq = r_p_old * r_p_old;

    // Closed form: the true p-incident, p-reflected power `|r_pp|^2`.
    let sol_p = entry_solve(1.0, n_o, n_e, c_axis, &frame, false);
    let r_pp_new_sq = sol_p.r_p.norm_sqr();

    let relative_deviation = (r_pp_new_sq - r_pp_old_sq).abs() / r_pp_old_sq;
    assert!(
        (0.08..=0.25).contains(&relative_deviation),
        "Rutile's new closed-form |r_pp|^2 (={r_pp_new_sq}) should diverge from the \
         old effective-index approximation r_p^2 (={r_pp_old_sq}) by roughly the \
         ~15% expected -- got {:.2}%",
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

/// A complex 4x4 system with a dominant diagonal, drawn from a seed hashed from `index`.
fn seeded_system(index: u64) -> ([[Cplx; 4]; 4], [Cplx; 4]) {
    let mut state = (index + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut draw = || Cplx {
        re: lcg(&mut state),
        im: lcg(&mut state),
    };
    let mut a = [[Cplx::ZERO; 4]; 4];
    for (row, row_data) in a.iter_mut().enumerate() {
        for (col, entry) in row_data.iter_mut().enumerate() {
            *entry = draw();
            if row == col {
                entry.re += 6.0;
            }
        }
    }
    let b = [draw(), draw(), draw(), draw()];
    (a, b)
}

/// The reciprocal-pivot elimination solves `A x = b`, and the two-right-hand-side form equals
/// two single solves exactly.
#[test]
fn the_reciprocal_solve_solves_the_system() {
    for index in 0..10u64 {
        let (a, b1) = seeded_system(index);
        let (_, b2) = seeded_system(index + 100);
        let x = solve4(a, b1);
        for (row, row_data) in a.iter().enumerate() {
            let ax = row_data
                .iter()
                .zip(&x)
                .fold(Cplx::ZERO, |acc, (&coeff, &xj)| acc.add(coeff.mul(xj)));
            assert!(
                (ax.re - b1[row].re).abs() < 1e-5 && (ax.im - b1[row].im).abs() < 1e-5,
                "system {index} row {row}: A*x = {ax:?}, b = {:?}",
                b1[row]
            );
        }
        let (two_1, two_2) = solve4_two_rhs(a, b1, b2);
        assert_eq!(
            two_1,
            solve4(a, b1),
            "system {index}: first right-hand side"
        );
        assert_eq!(
            two_2,
            solve4(a, b2),
            "system {index}: second right-hand side"
        );
    }
}

/// The unit-amplitude flux equals the general flux at amplitude one.
#[test]
fn the_unit_flux_is_the_flux_of_amplitude_one() {
    let (n_o, n_e) = (1.925f32, 1.984f32);
    let cases = [
        (30.0f32, Vec3::Y),
        (50.0, Vec3::Z),
        (65.0, Vec3::new(0.4, 0.5, 0.767_2).normalize()),
    ];
    for (ang, c_axis) in cases {
        let frame = frame_for(ang, c_axis);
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
        for fields in [&fo, &fe] {
            let general = reference_poynting_z(fields, Cplx::re(1.0), frame.zhat);
            let unit = reference_poynting_z_unit(fields, frame.zhat);
            assert!(
                (unit - general).abs() <= 1e-6 * general.abs().max(1e-6),
                "ang={ang}: unit flux {unit}, general flux {general}"
            );
        }
    }
}

/// Index pairs `(n_o, n_e)` of the comparison banks: quartz, sapphire, calcite, zircon and a
/// zero birefringence.
const INDEX_PAIRS: [(f32, f32); 5] = [
    (1.544, 1.553),
    (1.768, 1.760),
    (1.658, 1.486),
    (1.925, 1.984),
    (1.7, 1.7),
];

/// One hashed case of the comparison banks: indices, optic axis and the interface frame.
struct BankCase {
    n_o: f32,
    n_e: f32,
    c_axis: Vec3,
    frame: UniaxialFrame,
    /// Sine of the angle between the optic axis and the wave normal.
    axis_sin: f32,
}

impl BankCase {
    /// The optic axis lies within 1e-3 of the wave normal, where the two crystal modes
    /// coincide and both solvers are ill-conditioned.
    fn near_axis(&self) -> bool {
        self.axis_sin < 1e-3
    }
}

/// The case for `index`: the index pair and the axis kind cycle with the index, the incidence
/// cosine runs from 1 down to 0.02, so internal cases run past the critical angle. The axis is
/// uniform on the sphere in five of eight cases, and along the wave normal, along the interface
/// normal or in the interface in one each.
fn bank_case(index: u64) -> BankCase {
    let mut state = (index + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let (n_o, n_e) = INDEX_PAIRS[usize::try_from(index % 5).unwrap_or(0)];
    let cos_i = if index.is_multiple_of(13) {
        1.0
    } else {
        0.98f32.mul_add(-lcg(&mut state).abs(), 1.0)
    };
    let sin_i = cos_i.mul_add(-cos_i, 1.0).max(0.0).sqrt();
    let k_hat = Vec3::new(sin_i, 0.0, cos_i);
    let angle = std::f32::consts::PI * lcg(&mut state);
    let height = lcg(&mut state);
    let ring = height.mul_add(-height, 1.0).max(0.0).sqrt();
    let c_axis = match (index / 5) % 8 {
        5 => k_hat,
        6 => Vec3::Z,
        7 => Vec3::new(angle.cos(), angle.sin(), 0.0),
        _ => Vec3::new(ring * angle.cos(), ring * angle.sin(), height),
    };
    let frame = UniaxialFrame::build(k_hat, Vec3::new(0.0, 0.0, -1.0), c_axis, cos_i, sin_i);
    BankCase {
        n_o,
        n_e,
        c_axis,
        frame,
        axis_sin: k_hat.cross(c_axis).length(),
    }
}

/// The incident mode's own index of the internal event: `n_o`, or the direction-dependent
/// extraordinary index.
fn incident_index(case: &BankCase, incident_is_ordinary: bool) -> f32 {
    if incident_is_ordinary {
        return case.n_o;
    }
    let frame = &case.frame;
    let cos_kc = frame.gamma.mul_add(frame.cos_i, frame.alpha * frame.sin_i);
    let sin2 = cos_kc.mul_add(-cos_kc, 1.0).max(0.0);
    1.0 / (cos_kc * cos_kc / (case.n_o * case.n_o) + sin2 / (case.n_e * case.n_e)).sqrt()
}

/// `|new - old| / (1 + |old|)` of two complex numbers; a NaN gives infinity.
fn scaled_gap(new: Cplx, old: Cplx) -> f32 {
    let gap = new.sub(old).norm_sqr().sqrt() / (1.0 + old.norm_sqr().sqrt());
    if gap.is_nan() { f32::INFINITY } else { gap }
}

/// `|new - old| / (1 + |old|)` of two reals; a NaN gives infinity.
fn scaled_gap_real(new: f32, old: f32) -> f32 {
    let gap = (new - old).abs() / (1.0 + old.abs());
    if gap.is_nan() { f32::INFINITY } else { gap }
}

/// The largest of `gaps`.
fn largest_gap(gaps: &[f32]) -> f32 {
    gaps.iter().fold(0.0f32, |acc, &gap| acc.max(gap))
}

/// The largest scaled difference of every amplitude and flux of the 2x2 solves against the 4x4
/// reference, over both incident modes of the internal event and both polarizations of the
/// entry event.
fn amplitude_gap(case: &BankCase) -> f32 {
    let BankCase {
        n_o,
        n_e,
        c_axis,
        frame,
        ..
    } = case;
    let mut worst = 0.0f32;
    for incident_is_ordinary in [true, false] {
        let n_inc = incident_index(case, incident_is_ordinary);
        let new = internal_solve(n_inc, *n_o, *n_e, *c_axis, frame, incident_is_ordinary);
        let old = reference_internal_solve(n_inc, *n_o, *n_e, *c_axis, frame, incident_is_ordinary);
        worst = worst.max(largest_gap(&[
            scaled_gap(new.r_o, old.r_o),
            scaled_gap(new.r_e, old.r_e),
            scaled_gap(new.t_s, old.t_s),
            scaled_gap(new.t_p, old.t_p),
            scaled_gap_real(new.flux_ro, old.flux_ro),
            scaled_gap_real(new.flux_re, old.flux_re),
            scaled_gap_real(new.flux_ts, old.flux_ts),
            scaled_gap_real(new.flux_tp, old.flux_tp),
            scaled_gap_real(new.flux_inc, old.flux_inc),
        ]));
    }
    let (new_s, new_p) = entry_solve_pair(1.0, *n_o, *n_e, *c_axis, frame);
    let (old_s, old_p) = reference_entry_solve_pair(1.0, *n_o, *n_e, *c_axis, frame);
    for (new, old) in [(new_s, old_s), (new_p, old_p)] {
        worst = worst.max(largest_gap(&[
            scaled_gap(new.r_s, old.r_s),
            scaled_gap(new.r_p, old.r_p),
            scaled_gap(new.t_o, old.t_o),
            scaled_gap(new.t_e, old.t_e),
            scaled_gap_real(new.flux_o, old.flux_o),
            scaled_gap_real(new.flux_e, old.flux_e),
        ]));
    }
    worst
}

/// The largest distance between the transmitted field directions of the entry event and the
/// reference's, for cases whose optic axis is clearly off the wave normal (the direction of a
/// vanishing field is not defined); zero for the other cases.
fn direction_gap(case: &BankCase) -> f32 {
    if case.axis_sin < 0.05 {
        return 0.0;
    }
    let (new_s, _) = entry_solve_pair(1.0, case.n_o, case.n_e, case.c_axis, &case.frame);
    let (old_s, _) = reference_entry_solve_pair(1.0, case.n_o, case.n_e, case.c_axis, &case.frame);
    (new_s.o_hat - old_s.o_hat)
        .length()
        .max((new_s.e_hat - old_s.e_hat).length())
}

/// The frame-coordinate mode components and flux equal the world-space fields projected on the
/// frame, for real and evanescent normal components of the ordinary and extraordinary modes.
#[test]
fn the_frame_modes_match_the_world_space_fields() {
    let mut worst = (0.0f32, 0u64);
    for index in 0..2000u64 {
        let case = bank_case(index);
        // Along the optic axis the world-space fields vanish and the frame modes use another
        // basis (`ordinary_displacement`): nothing to compare.
        if case.near_axis() {
            continue;
        }
        let frame = &case.frame;
        for tangential in [frame.sin_i, 2.0 * frame.sin_i] {
            let roots = uniaxial_q_roots(case.n_o, case.n_e, frame, tangential);
            for (q, extraordinary) in [
                (roots.qo_plus, false),
                (roots.qo_minus, false),
                (roots.qe_plus, true),
                (roots.qe_minus, true),
            ] {
                let (mode, world) = if extraordinary {
                    (
                        extraordinary_frame_mode(case.n_o, case.n_e, frame, tangential, q),
                        reference_extraordinary_mode_fields(
                            case.n_o,
                            case.n_e,
                            case.c_axis,
                            frame.that,
                            frame.zhat,
                            tangential,
                            q,
                        ),
                    )
                } else {
                    (
                        ordinary_frame_mode(case.n_o, frame, tangential, q),
                        reference_ordinary_mode_fields(
                            case.n_o,
                            case.c_axis,
                            frame.that,
                            frame.zhat,
                            tangential,
                            q,
                        ),
                    )
                };
                let projected = reference_tangential_components(&world, frame.that, frame.s_axis);
                let mut gaps = [0.0f32; 5];
                for (slot, (new, old)) in gaps.iter_mut().zip(mode.comps.iter().zip(&projected)) {
                    *slot = scaled_gap(*new, *old);
                }
                gaps[4] =
                    scaled_gap_real(mode.flux(), reference_poynting_z_unit(&world, frame.zhat));
                let gap = largest_gap(&gaps);
                if gap > worst.0 {
                    worst = (gap, index);
                }
            }
        }
    }
    assert!(
        worst.0 <= 2e-5,
        "frame mode differs from the world-space field by {} (case {})",
        worst.0,
        worst.1
    );
}

/// The internal event's `|R + T - 1|` of the 2x2 solve, the worse of the two incident modes.
fn internal_energy_error(case: &BankCase) -> f32 {
    let mut worst = 0.0f32;
    for incident_is_ordinary in [true, false] {
        let n_inc = incident_index(case, incident_is_ordinary);
        let sol = internal_solve(
            n_inc,
            case.n_o,
            case.n_e,
            case.c_axis,
            &case.frame,
            incident_is_ordinary,
        );
        let reflected = sol
            .r_e
            .norm_sqr()
            .mul_add(sol.flux_re, sol.r_o.norm_sqr() * sol.flux_ro);
        let transmitted = sol
            .t_p
            .norm_sqr()
            .mul_add(sol.flux_tp, sol.t_s.norm_sqr() * sol.flux_ts);
        let error = ((reflected + transmitted) / sol.flux_inc - 1.0).abs();
        worst = worst.max(if error.is_nan() { f32::INFINITY } else { error });
    }
    worst
}

/// The 2x2 boundary solves reproduce every amplitude and flux of the pivoted 4x4 solves.
///
/// For a wave normal within 1e-3 of the optic axis the 4x4 solver is no reference: its mode
/// fields vanish there and its amplitudes are arbitrary. Those cases must conserve energy
/// instead (the frame mode fields fall back to a basis that does not vanish).
#[test]
fn the_two_by_two_solves_match_the_four_by_four_solves() {
    let mut worst_far = (0.0f32, 0u64);
    let mut worst_near = (0.0f32, 0u64);
    let mut worst_direction = (0.0f32, 0u64);
    let mut near_cases = 0u32;
    for index in 0..20_000u64 {
        let case = bank_case(index);
        let (gap, slot) = if case.near_axis() {
            near_cases += 1;
            (internal_energy_error(&case), &mut worst_near)
        } else {
            (amplitude_gap(&case), &mut worst_far)
        };
        if gap > slot.0 {
            *slot = (gap, index);
        }
        let direction = direction_gap(&case);
        if direction > worst_direction.0 {
            worst_direction = (direction, index);
        }
    }
    println!(
        "2x2 against 4x4: worst gap {:e} (case {}); optic axis within 1e-3 of the wave normal: \
         {near_cases} cases, worst energy error {:e} (case {}); worst field direction gap {:e} \
         (case {})",
        worst_far.0, worst_far.1, worst_near.0, worst_near.1, worst_direction.0, worst_direction.1
    );
    assert!(
        worst_far.0 <= 2e-5,
        "2x2 solve differs from the 4x4 solve by {} (case {})",
        worst_far.0,
        worst_far.1
    );
    assert!(
        worst_near.0 <= 1e-3,
        "near the optic axis the internal event loses or gains energy: |R + T - 1| = {} (case {})",
        worst_near.0,
        worst_near.1
    );
    assert!(
        worst_direction.0 <= 1e-3,
        "transmitted field direction differs by {} (case {})",
        worst_direction.0,
        worst_direction.1
    );
}

/// A complex 2x2 system with a dominant diagonal, drawn from a seed hashed from `index`.
fn seeded_system_2x2(index: u64) -> ([[Cplx; 2]; 2], [Cplx; 2]) {
    let mut state = (index + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut draw = || Cplx {
        re: lcg(&mut state),
        im: lcg(&mut state),
    };
    let mut a = [[Cplx::ZERO; 2]; 2];
    for (row, row_data) in a.iter_mut().enumerate() {
        for (col, entry) in row_data.iter_mut().enumerate() {
            *entry = draw();
            if row == col {
                entry.re += 6.0;
            }
        }
    }
    let b = [draw(), draw()];
    (a, b)
}

/// The Cramer solve solves `A x = b`, and the two-right-hand-side form equals two single
/// solves exactly.
#[test]
fn solve2_solves_its_system() {
    for index in 0..10u64 {
        let (a, b1) = seeded_system_2x2(index);
        let (_, b2) = seeded_system_2x2(index + 100);
        let x = solve2(a, b1);
        for (row, row_data) in a.iter().enumerate() {
            let ax = row_data[0].mul(x[0]).add(row_data[1].mul(x[1]));
            assert!(
                (ax.re - b1[row].re).abs() < 1e-5 && (ax.im - b1[row].im).abs() < 1e-5,
                "system {index} row {row}: A*x = {ax:?}, b = {:?}",
                b1[row]
            );
        }
        let (two_1, two_2) = solve2_two_rhs(a, b1, b2);
        assert_eq!(
            two_1,
            solve2(a, b1),
            "system {index}: first right-hand side"
        );
        assert_eq!(
            two_2,
            solve2(a, b2),
            "system {index}: second right-hand side"
        );
    }
}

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

/// The frame switches its in-plane axis at `sin_i = 1e-5` (`UniaxialFrame::build`): the entry
/// solve must conserve energy on both sides of the switch and not jump across it.
#[test]
fn the_entry_solve_is_continuous_across_the_normal_incidence_frame_switch() {
    let c_axis = Vec3::new(0.3, 0.8, 0.5).normalize();
    // sin_i is about 0.98e-5 (fallback axis) and 1.03e-5 (computed axis).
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

/// Stokes `(I, Q, U, V)` of the Jones state `(e_s, e_p)` in this crate's convention.
fn stokes_of(e_s: Cplx, e_p: Cplx) -> Vec4 {
    let cross = e_s.mul(e_p.conj());
    Vec4::new(
        e_s.norm_sqr() + e_p.norm_sqr(),
        e_s.norm_sqr() - e_p.norm_sqr(),
        2.0 * cross.re,
        -2.0 * cross.im,
    )
}

/// A complex non-diagonal Jones matrix acts on a Stokes vector exactly as its Mueller matrix.
#[test]
#[expect(
    clippy::similar_names,
    reason = "j_ss/j_sp/j_ps/j_pp are the established Jones element names"
)]
fn the_mueller_matrix_of_a_complex_jones_matrix_maps_stokes_like_the_jones_matrix() {
    let c = |re: f32, im: f32| Cplx { re, im };
    let j_ss = c(0.7, -0.2);
    let j_sp = c(-0.3, 0.45);
    let j_ps = c(0.25, 0.6);
    let j_pp = c(-0.55, -0.35);
    let m = jones_to_mueller(j_ss, j_sp, j_ps, j_pp);
    for (e_s, e_p) in [
        (c(1.0, 0.0), c(0.0, 0.0)),
        (c(0.0, 0.0), c(1.0, 0.0)),
        (c(0.6, 0.3), c(-0.4, 0.8)),
        (c(-0.2, 0.9), c(0.5, -0.7)),
    ] {
        let out_s = j_ss.mul(e_s).add(j_sp.mul(e_p));
        let out_p = j_ps.mul(e_s).add(j_pp.mul(e_p));
        let want = stokes_of(out_s, out_p);
        let got = m * stokes_of(e_s, e_p);
        for (component, (g, w)) in got.to_array().iter().zip(want.to_array()).enumerate() {
            assert!(
                (g - w).abs() < 1e-5,
                "state ({e_s:?}, {e_p:?}) component {component}: got {g}, expected {w}"
            );
        }
    }
}

/// The power fraction of one mode: half the flux ratio for an unpolarized input, the s or p
/// share for a linear one, and finite for a zero incident flux.
#[test]
fn mode_power_weights_the_amplitudes_by_the_stokes_state() {
    let t_s = Cplx { re: 0.6, im: 0.3 };
    let t_p = Cplx { re: -0.2, im: 0.5 };
    let (mode_flux, inc_flux) = (0.8f32, 1.3f32);
    let ratio = mode_flux / inc_flux;
    let close = |got: f32, want: f32| (got - want).abs() <= 1e-6 * want.abs().max(1.0);
    let unpolarized = mode_power(
        t_s,
        t_p,
        mode_flux,
        inc_flux,
        StokesVector::new(1.0, 0.0, 0.0, 0.0),
    );
    assert!(close(
        unpolarized,
        ratio * 0.5 * (t_s.norm_sqr() + t_p.norm_sqr())
    ));
    let s_only = mode_power(
        t_s,
        t_p,
        mode_flux,
        inc_flux,
        StokesVector::new(1.0, 1.0, 0.0, 0.0),
    );
    assert!(close(s_only, ratio * t_s.norm_sqr()));
    let p_only = mode_power(
        t_s,
        t_p,
        mode_flux,
        inc_flux,
        StokesVector::new(1.0, -1.0, 0.0, 0.0),
    );
    assert!(close(p_only, ratio * t_p.norm_sqr()));
    let no_flux = mode_power(
        t_s,
        t_p,
        mode_flux,
        0.0,
        StokesVector::new(1.0, 0.0, 0.0, 0.0),
    );
    assert!(no_flux.is_finite());
}
