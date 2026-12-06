//! The isotropic (air, `n1`) -> uniaxial crystal entry interface's closed-form solve.
//!
//! Batched to share the incidence-side isotropic mode data across every hero channel
//! of one bounce.

use super::{
    complex::Cplx,
    frame::{
        FrameMode, UniaxialFrame, extraordinary_frame_mode, ordinary_frame_mode, uniaxial_q_roots,
    },
    linalg::solve2_two_rhs,
};
use glam::Vec3;

/// The full closed-form solution at an isotropic (air, `n1`) -> uniaxial entry
/// interface, for ONE incident polarization (`s` or `p`, amplitude 1). Returns the
/// reflected amplitudes in the iso (s, p) basis and the transmitted amplitudes in the
/// crystal (o, e) basis -- Lekner's `r_ss/r_ps` (or `r_sp/r_pp`) and `t_so/t_eo` (or
/// `t_sp/t_ep`) for this incident polarization, plus each mode's own intrinsic Poynting
/// flux (amplitude-1 [`FrameMode::flux`], needed to turn a transmitted AMPLITUDE into a
/// transmitted POWER).
#[derive(Clone, Copy)]
pub(crate) struct EntryPolarizationSolution {
    pub r_s: Cplx,
    pub r_p: Cplx,
    pub t_o: Cplx,
    pub t_e: Cplx,
    /// Intrinsic (amplitude-1) Poynting flux of the transmitted o and e modes. It does not
    /// depend on the incident polarization.
    pub flux_o: f32,
    pub flux_e: f32,
    /// World-space real E-field directions of the transmitted o/e modes -- always
    /// real (an entry interface's transmitted side never evanescesces: `n1 == 1.0` is
    /// less than every built-in `n_o`/`n_e`), for a caller's own Stokes-azimuth
    /// projection via [`azimuth2_in_frame`](super::azimuth2_in_frame).
    pub o_hat: Vec3,
    pub e_hat: Vec3,
}

/// Single-polarization form of [`entry_solve_pair`]: returns the solution for `incident_s`
/// and discards the other. Production code needs both polarizations, so it calls
/// [`entry_solve_pair_with_incidence`].
#[must_use]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "kept for tests/possible future single-polarization callers -- see doc comment above"
    )
)]
pub(crate) fn entry_solve(
    n1: f32,
    n_o: f32,
    n_e: f32,
    c_axis: Vec3,
    frame: &UniaxialFrame,
    incident_s: bool,
) -> EntryPolarizationSolution {
    let (s_sol, p_sol) = entry_solve_pair(n1, n_o, n_e, c_axis, frame);
    if incident_s { s_sol } else { p_sol }
}

/// The incidence-side tangential wave number `k_tan = n1 sin_i`, normal wave number
/// `q1 = n1 cos_i` and `q1 / n1^2`, which depend only on `n1` and `frame`, not on the crystal
/// indices. Built once per bounce and shared by all hero channels; the result is bit-identical
/// to building it per channel.
///
/// The isotropic modes have the tangential components `(0, 1, -q, 0)` (s) and
/// `(q / n1^2, 0, 0, 1)` (p), with `q = q1` for the incident and `q = -q1` for the reflected
/// wave, so these numbers are all the incidence side contributes to the boundary system.
#[derive(Clone, Copy)]
pub(crate) struct EntryIncidenceFrame {
    k_tan: f32,
    q1: f32,
    q1_over_n2: f32,
}

#[must_use]
pub(crate) fn entry_incidence_frame(n1: f32, frame: &UniaxialFrame) -> EntryIncidenceFrame {
    let q1 = n1 * frame.cos_i;
    EntryIncidenceFrame {
        k_tan: n1 * frame.sin_i,
        q1,
        q1_over_n2: q1 / (n1 * n1),
    }
}

/// The two continuity rows of one crystal mode against the incidence side: the reflected
/// `s` and `p` amplitudes are eliminated.
fn entry_rows(mode: &FrameMode, q1: f32, q1_over_n2: f32) -> [Cplx; 2] {
    let comps = mode.comps;
    [
        comps[2] - comps[1].scale(q1),
        comps[0] + comps[3].scale(q1_over_n2),
    ]
}

/// Solves the entry interface for both incident polarizations, returning
/// `(s_incident, p_incident)`. Equivalent to [`entry_incidence_frame`] followed by
/// [`entry_solve_pair_with_incidence`].
#[must_use]
pub(crate) fn entry_solve_pair(
    n1: f32,
    n_o: f32,
    n_e: f32,
    c_axis: Vec3,
    frame: &UniaxialFrame,
) -> (EntryPolarizationSolution, EntryPolarizationSolution) {
    let inc = entry_incidence_frame(n1, frame);
    entry_solve_pair_with_incidence(&inc, n1, n_o, n_e, c_axis, frame)
}

/// The per-channel part of [`entry_solve_pair`]: the q-roots, the crystal-side modes and the
/// 2x2 boundary solve, which depend on this channel's `n_o` and `n_e`. Takes an
/// [`EntryIncidenceFrame`] already built for the bounce.
///
/// With `G = t_o O + t_e E` the crystal-side field, continuity against the incident and
/// reflected isotropic modes reduces to `G_Hthat - q1 G_Es = I_Hthat - q1 I_Es` and
/// `G_Ethat + (q1 / n1^2) G_Hs = I_Ethat + (q1 / n1^2) I_Hs`: one 2x2 matrix for both incident
/// polarizations. The reflected amplitudes are `r_s = G_Es - I_Es` and `r_p = G_Hs - I_Hs`.
///
/// `_n1` and `_c_axis` are unused; they keep the signature of the WGSL twin
/// `entry_solve_pair_with_incidence` in
/// `renderer/shaders/transport_physics/07_uniaxial_fullwave_solve.wgsl`.
#[must_use]
pub(crate) fn entry_solve_pair_with_incidence(
    inc: &EntryIncidenceFrame,
    _n1: f32,
    n_o: f32,
    n_e: f32,
    _c_axis: Vec3,
    frame: &UniaxialFrame,
) -> (EntryPolarizationSolution, EntryPolarizationSolution) {
    let k_tan = inc.k_tan;
    let roots = uniaxial_q_roots(n_o, n_e, frame, k_tan);
    let ord_mode = ordinary_frame_mode(n_o, frame, k_tan, roots.qo_plus);
    let ext_mode = extraordinary_frame_mode(n_o, n_e, frame, k_tan, roots.qe_plus);

    let rows_ord = entry_rows(&ord_mode, inc.q1, inc.q1_over_n2);
    let rows_ext = entry_rows(&ext_mode, inc.q1, inc.q1_over_n2);
    let (amp_s, amp_p) = solve2_two_rhs(
        [[rows_ord[0], rows_ext[0]], [rows_ord[1], rows_ext[1]]],
        [Cplx::re(-2.0 * inc.q1), Cplx::ZERO],
        [Cplx::ZERO, Cplx::re(2.0 * inc.q1_over_n2)],
    );
    let flux_o = ord_mode.flux().abs();
    let flux_e = ext_mode.flux().abs();
    let o_hat = ord_mode.e_world(frame).normalize_or_zero();
    let e_hat = ext_mode.e_world(frame).normalize_or_zero();
    // Reflected amplitudes: `G_Es - I_Es` and `G_Hs - I_Hs`, with `(I_Es, I_Hs)` equal to
    // `(1, 0)` for incident s and `(0, 1)` for incident p.
    let s_sol = EntryPolarizationSolution {
        r_s: amp_s[0] * ord_mode.comps[1] + amp_s[1] * ext_mode.comps[1] - Cplx::re(1.0),
        r_p: amp_s[0] * ord_mode.comps[3] + amp_s[1] * ext_mode.comps[3],
        t_o: amp_s[0],
        t_e: amp_s[1],
        flux_o,
        flux_e,
        o_hat,
        e_hat,
    };
    let p_sol = EntryPolarizationSolution {
        r_s: amp_p[0] * ord_mode.comps[1] + amp_p[1] * ext_mode.comps[1],
        r_p: amp_p[0] * ord_mode.comps[3] + amp_p[1] * ext_mode.comps[3] - Cplx::re(1.0),
        t_o: amp_p[0],
        t_e: amp_p[1],
        flux_o,
        flux_e,
        o_hat,
        e_hat,
    };
    (s_sol, p_sol)
}
