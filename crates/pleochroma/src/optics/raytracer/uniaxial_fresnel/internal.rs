//! The uniaxial internal-reflection/exit-transmission interface's closed-form solve.
//!
//! Reflection (with o<->e coupling) and exit transmission from ONE boundary-value
//! solve, including genuine total-internal-reflection (evanescent) cases.

use super::{
    complex::Cplx,
    frame::{
        FrameMode, UniaxialFrame, extraordinary_frame_mode, ordinary_frame_mode, uniaxial_q_roots,
    },
    linalg::solve2,
};
use glam::Vec3;

/// The full closed-form solution at a uniaxial (incident mode `o` or `e`, from inside
/// the crystal) -> isotropic (air, `n2 = 1`) interface: internal reflection
/// (o<->e coupling included) AND exit transmission from ONE boundary-value solve.
/// `n_mode_inc` is the incident mode's OWN effective index at this direction/channel
/// (`n_o` for an ordinary incidence, the direction-dependent effective extraordinary
/// index for an extraordinary incidence).
///
/// `Copy` so that `refraction::apply_uniaxial_internal_bounce` can reuse the hero channel's
/// solution, which it already computes to choose reflect or transmit, instead of solving the
/// same boundary system again.
#[derive(Clone, Copy)]
pub(crate) struct InternalPolarizationSolution {
    /// Reflected amplitude into the SAME uniaxial medium's ordinary mode (backward root).
    pub r_o: Cplx,
    /// Reflected amplitude into the extraordinary mode (backward root).
    pub r_e: Cplx,
    /// Transmitted amplitude into the isotropic exit medium's s-polarization. Read by
    /// `refraction::apply_uniaxial_internal_transmit_channels` (the exit-transmission
    /// half of `apply_uniaxial_internal_bounce`, reached from
    /// `apply_partial_fresnel_bounce` whenever `inside_gem &&
    /// geo.uniaxial_frame.is_some()`) -- see that function's own doc comment for the
    /// flux-normalized-amplitude-to-Stokes derivation. Also exercised directly by this
    /// module tree's own `internal_exit_energy_conservation_holds_including_tir` test.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub t_s: Cplx,
    /// See `t_s`'s doc comment.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub t_p: Cplx,
    /// Intrinsic (amplitude-1) Poynting flux of the ordinary BACKWARD mode -- turns
    /// `r_o` into a reflected power fraction.
    pub flux_ro: f32,
    pub flux_re: f32,
    /// The exit flux of the s transmission; read with `t_s`.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub flux_ts: f32,
    /// The exit flux of the p transmission; read with `t_p`.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub flux_tp: f32,
    /// The incident mode's own intrinsic Poynting flux. The extraordinary flux is not
    /// `n_mode_inc * cos_i` (its Poynting vector walks off the wave normal), so callers
    /// must use this value to turn `r_o`, `r_e`, `t_s` and `t_p` into power fractions.
    pub flux_inc: f32,
    /// World-space real E-field directions of the reflected o and e modes. The bounce
    /// wirings take the next mode label from `apply_internal_mode_coupling`'s
    /// Poynting-weighted split instead, so bounce dispatch does not read these. The GPU
    /// parity check `renderer::gpu::transport_check::uniaxial_fresnel` does.
    #[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
    pub o_hat: Vec3,
    #[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
    pub e_hat: Vec3,
}

/// The two continuity rows of one crystal mode against the isotropic exit side with normal
/// component `q_t` (`inv_n2_sq` is `1 / n2^2`): the `s` and `p` isotropic amplitudes are
/// eliminated.
fn exit_rows(mode: &FrameMode, q_t: Cplx, inv_n2_sq: f32) -> [Cplx; 2] {
    let comps = mode.comps;
    [
        comps[2] + q_t * comps[1],
        comps[0] - (q_t * comps[3]).scale(inv_n2_sq),
    ]
}

/// Solves the crystal-to-air event as a 2x2 system for the two reflected crystal modes.
///
/// The isotropic exit modes have the tangential components `(0, 1, -q_t, 0)` (s) and
/// `(q_t / n2^2, 0, 0, 1)` (p); eliminating their amplitudes from the four continuity equations
/// leaves two equations for `r_o` and `r_e`, and the transmitted amplitudes are then the `E_s`
/// and `H_s` components of the crystal-side field.
#[must_use]
pub(crate) fn internal_solve(
    n_mode_inc: f32,
    n_o: f32,
    n_e: f32,
    _c_axis: Vec3,
    frame: &UniaxialFrame,
    incident_is_ordinary: bool,
) -> InternalPolarizationSolution {
    let k_tan = n_mode_inc * frame.sin_i;
    let roots = uniaxial_q_roots(n_o, n_e, frame, k_tan);

    let inc = if incident_is_ordinary {
        ordinary_frame_mode(n_o, frame, k_tan, roots.qo_plus)
    } else {
        extraordinary_frame_mode(n_o, n_e, frame, k_tan, roots.qe_plus)
    };
    let ord_bwd = ordinary_frame_mode(n_o, frame, k_tan, roots.qo_minus);
    let ext_bwd = extraordinary_frame_mode(n_o, n_e, frame, k_tan, roots.qe_minus);

    // Isotropic exit side (n2 = 1), forward (away from interface, into air).
    let n2 = 1.0f32;
    let zeta = k_tan / n2;
    let cos_t = if zeta.abs() <= 1.0 {
        Cplx::re(zeta.mul_add(-zeta, 1.0).max(0.0).sqrt())
    } else {
        Cplx {
            re: 0.0,
            im: zeta.mul_add(zeta, -1.0).sqrt(),
        }
    };
    let q_t = cos_t.scale(n2);
    let inv_n2_sq = 1.0 / (n2 * n2);

    let rows_ord = exit_rows(&ord_bwd, q_t, inv_n2_sq);
    let rows_ext = exit_rows(&ext_bwd, q_t, inv_n2_sq);
    let rows_inc = exit_rows(&inc, q_t, inv_n2_sq);
    let refl = solve2(
        [[rows_ord[0], rows_ext[0]], [rows_ord[1], rows_ext[1]]],
        [Cplx::ZERO.sub(rows_inc[0]), Cplx::ZERO.sub(rows_inc[1])],
    );
    #[cfg(any(test, feature = "gpu-self-test"))]
    let flux_exit = 0.5 * q_t.re.abs();

    InternalPolarizationSolution {
        r_o: refl[0],
        r_e: refl[1],
        #[cfg(any(test, feature = "gpu-self-test"))]
        t_s: inc.comps[1] + refl[0] * ord_bwd.comps[1] + refl[1] * ext_bwd.comps[1],
        #[cfg(any(test, feature = "gpu-self-test"))]
        t_p: inc.comps[3] + refl[0] * ord_bwd.comps[3] + refl[1] * ext_bwd.comps[3],
        flux_ro: ord_bwd.flux().abs(),
        flux_re: ext_bwd.flux().abs(),
        #[cfg(any(test, feature = "gpu-self-test"))]
        flux_ts: flux_exit,
        #[cfg(any(test, feature = "gpu-self-test"))]
        flux_tp: flux_exit * inv_n2_sq,
        flux_inc: inc.flux().abs(),
        #[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
        o_hat: ord_bwd.e_world(frame).normalize_or_zero(),
        #[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
        e_hat: ext_bwd.e_world(frame).normalize_or_zero(),
    }
}
