//! Tests of the small linear solves, the unit-amplitude flux and the Jones-to-Mueller
//! conversion of the uniaxial Fresnel closed form. A child of `tests`, which keeps the
//! boundary-solve tests and the shared helpers.

use super::{
    super::{
        complex::Cplx,
        frame::{extraordinary_frame_mode, ordinary_frame_mode, uniaxial_q_roots},
        linalg::{solve2, solve2_two_rhs, solve4, solve4_two_rhs},
        mueller::{jones_to_mueller, mode_power},
        reference::{
            reference_extraordinary_mode_fields, reference_ordinary_mode_fields,
            reference_poynting_z, reference_poynting_z_unit,
        },
    },
    frame_for, lcg,
};
use crate::optics::polarization::StokesVector;
use glam::{Vec3, Vec4};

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

/// The production `FrameMode::flux` and the reference unit flux both equal the
/// reference general flux at amplitude one, so a production error in `flux` is caught.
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
        let mode_o = ordinary_frame_mode(n_o, &frame, frame.sin_i, roots.qo_plus);
        let mode_e = extraordinary_frame_mode(n_o, n_e, &frame, frame.sin_i, roots.qe_plus);
        for (fields, mode) in [(&fo, &mode_o), (&fe, &mode_e)] {
            let general = reference_poynting_z(fields, Cplx::re(1.0), frame.zhat);
            let unit = reference_poynting_z_unit(fields, frame.zhat);
            assert!(
                (unit - general).abs() <= 1e-6 * general.abs().max(1e-6),
                "ang={ang}: unit flux {unit}, general flux {general}"
            );
            let production = mode.flux();
            assert!(
                (production - general).abs() <= 1e-5 * general.abs().max(1e-3),
                "ang={ang}: FrameMode::flux {production}, reference flux {general}"
            );
        }
    }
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
fn the_mueller_matrix_of_a_complex_jones_matrix_maps_stokes_like_the_jones_matrix() {
    let c = |re: f32, im: f32| Cplx { re, im };
    let diag_s = c(0.7, -0.2);
    let cross_sp = c(-0.3, 0.45);
    let cross_ps = c(0.25, 0.6);
    let diag_p = c(-0.55, -0.35);
    let m = jones_to_mueller(diag_s, cross_sp, cross_ps, diag_p);
    for (e_s, e_p) in [
        (c(1.0, 0.0), c(0.0, 0.0)),
        (c(0.0, 0.0), c(1.0, 0.0)),
        (c(0.6, 0.3), c(-0.4, 0.8)),
        (c(-0.2, 0.9), c(0.5, -0.7)),
    ] {
        let out_s = diag_s.mul(e_s).add(cross_sp.mul(e_p));
        let out_p = cross_ps.mul(e_s).add(diag_p.mul(e_p));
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
