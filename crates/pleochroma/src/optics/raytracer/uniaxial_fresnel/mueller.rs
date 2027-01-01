//! Stokes/Mueller integration.
//!
//! Projecting a real direction onto the Stokes azimuth frame, converting a complex
//! Jones matrix to this crate's real Mueller-matrix convention, and the transmitted
//! power fraction a single output mode receives from a 2-component Stokes input.

use super::complex::Cplx;
use crate::optics::polarization::StokesVector;
use glam::{Mat4, Vec3};

/// Doubled-angle azimuth `(cos(2*psi), sin(2*psi))` of a real world-space direction
/// `dir` (assumed already `perp` to the propagation direction implicit in `s_axis`/
/// `p_axis`) within the `(s_axis, p_axis)` Stokes frame -- the same construction
/// `entry_eigenmode_selection` already uses for `ordinary_eigen_polarization`'s output.
///
/// A `dir` with no component in the frame gives `(0, 0)`, which the callers turn into an
/// unpolarized deposit.
#[must_use]
pub(crate) fn azimuth2_in_frame(dir: Vec3, s_axis: Vec3, p_axis: Vec3) -> (f32, f32) {
    let s_comp = dir.dot(s_axis);
    let p_comp = dir.dot(p_axis);
    let norm = p_comp.mul_add(p_comp, s_comp * s_comp).max(1e-12);
    let cos_2psi = p_comp.mul_add(-p_comp, s_comp * s_comp) / norm;
    let sin_2psi = 2.0 * s_comp * p_comp / norm;
    (cos_2psi, sin_2psi)
}

/// Complex Jones matrix to real Mueller matrix, in this crate's `(I, Q, U, V)` convention
/// (`Q = |Es|^2 - |Ep|^2`, `U = 2*Re(Es*Ep_conj)`, `V = -2*Im(Es*Ep_conj)`). For a real
/// diagonal Jones matrix `diag(r_s, r_p)` it matches `MuellerMatrix::fresnel_reflection`.
/// `j = [[j_ss, j_sp], [j_ps, j_pp]]` maps incident `(E_s, E_p)` to outgoing `(E_s',
/// E_p')`.
#[must_use]
pub(crate) fn jones_to_mueller(j_ss: Cplx, j_cross_sp: Cplx, j_cross_ps: Cplx, j_pp: Cplx) -> Mat4 {
    let m_ss = j_ss.norm_sqr();
    let pow_sp = j_cross_sp.norm_sqr();
    let pow_ps = j_cross_ps.norm_sqr();
    let m_pp = j_pp.norm_sqr();

    let a_ssp = j_ss.mul(j_cross_sp.conj());
    let a_pep = j_cross_ps.mul(j_pp.conj());
    let a_ssp_plus = a_ssp.add(a_pep);
    let a_ssp_minus = a_ssp.sub(a_pep);

    let b_ss_ps = j_ss.mul(j_cross_ps.conj());
    let b_sp_pp = j_cross_sp.mul(j_pp.conj());

    let c_sspp = j_ss.mul(j_pp.conj());
    let c_spps = j_cross_sp.mul(j_cross_ps.conj());

    // glam::Mat4::from_cols_array reads COLUMN-major: column `c` holds the contributions of
    // input Stokes component `c` to the output rows I, Q, U, V.
    Mat4::from_cols_array(&[
        // column 0 (input I)
        0.5 * (m_ss + pow_ps + pow_sp + m_pp),
        0.5 * (m_ss - pow_ps + pow_sp - m_pp),
        b_ss_ps.re + b_sp_pp.re,
        -(b_ss_ps.im + b_sp_pp.im),
        // column 1 (input Q)
        0.5 * (m_ss + pow_ps - pow_sp - m_pp),
        f32::midpoint(m_ss - pow_ps - pow_sp, m_pp),
        b_ss_ps.re - b_sp_pp.re,
        -(b_ss_ps.im) + b_sp_pp.im,
        // column 2 (input U)
        a_ssp_plus.re,
        a_ssp_minus.re,
        c_sspp.re + c_spps.re,
        -(c_sspp.im + c_spps.im),
        // column 3 (input V)
        a_ssp_plus.im,
        a_ssp_minus.im,
        c_sspp.im - c_spps.im,
        c_sspp.re - c_spps.re,
    ])
}

/// The transmitted power fraction, in `[0, 1]` for a physical state, that a single output
/// mode receives from a 2-component `(s, p)` input: `T_mode(stokes) = (mode_flux /
/// inc_flux) * [|t_s|^2*(I+Q)/2 + |t_p|^2*(I-Q)/2 + Re(t_s*conj(t_p))*U +
/// Im(t_s*conj(t_p))*V]`. The division by the incident mode's own flux is what makes the
/// result a true power fraction. It drives the mode-selection probability in
/// `apply_partial_fresnel_bounce`.
#[must_use]
pub(crate) fn mode_power(
    t_s: Cplx,
    t_p: Cplx,
    mode_flux: f32,
    inc_flux: f32,
    stokes: StokesVector,
) -> f32 {
    let m_s = t_s.norm_sqr();
    let m_p = t_p.norm_sqr();
    let cross = t_s.mul(t_p.conj());
    let raw = cross.im.mul_add(
        stokes.v,
        cross.re.mul_add(
            stokes.u,
            0.5 * m_s.mul_add(stokes.i + stokes.q, m_p * (stokes.i - stokes.q)),
        ),
    );
    (mode_flux / inc_flux.max(1e-12)) * raw
}
