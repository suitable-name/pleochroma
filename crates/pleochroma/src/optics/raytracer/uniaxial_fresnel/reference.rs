//! Test-only reference: the world-space boundary solves with the 4x4 elimination.
//!
//! The render path builds the mode fields in interface-frame coordinates and solves a 2x2
//! system (see [`super::frame`], [`super::internal`], [`super::entry`]). This module keeps the
//! complex world-space mode fields and the pivoted 4x4 solves, so the tests can compare the two
//! forms case by case.

use super::{
    complex::{CVec3, Cplx},
    frame::{UniaxialFrame, uniaxial_q_roots},
    linalg::{solve4, solve4_two_rhs},
};
use glam::Vec3;

/// The world-space complex fields `(E, H)` of one uniaxial eigenmode at unit amplitude.
pub(super) struct ReferenceModeFields {
    e: CVec3,
    h: CVec3,
}

/// Ordinary mode fields at normal-component `q`: `D = k x c`, `E = D / n_o^2`, `H = k x E`.
#[must_use]
pub(super) fn reference_ordinary_mode_fields(
    n_o: f32,
    c_axis: Vec3,
    that: Vec3,
    zhat: Vec3,
    tangential: f32,
    q: Cplx,
) -> ReferenceModeFields {
    let k = CVec3::wavevector(that, zhat, tangential, q);
    let d_o = k.cross_real(c_axis);
    let e = d_o.scale_real(1.0 / (n_o * n_o));
    let h = k.cross(e);
    ReferenceModeFields { e, h }
}

/// Extraordinary mode fields at normal-component `q`: `D = k x (k x c)`, `E = eps^-1 D`,
/// `H = k x E`.
#[must_use]
pub(super) fn reference_extraordinary_mode_fields(
    n_ord: f32,
    n_ext: f32,
    c_axis: Vec3,
    that: Vec3,
    zhat: Vec3,
    tangential: f32,
    q: Cplx,
) -> ReferenceModeFields {
    let n_ord2 = n_ord * n_ord;
    let n_ext2 = n_ext * n_ext;
    let deleps = n_ext2 - n_ord2;
    let k = CVec3::wavevector(that, zhat, tangential, q);
    let disp_ord = k.cross_real(c_axis);
    let disp_ext = k.cross(disp_ord);
    let c_dot_de = disp_ext.dot_real(c_axis);
    let e = disp_ext
        .scale_real(1.0 / n_ord2)
        .add(CVec3::from_real(c_axis).scale_complex(c_dot_de.scale(-(deleps / (n_ord2 * n_ext2)))));
    let h = k.cross(e);
    ReferenceModeFields { e, h }
}

/// `0.5 * Re(E x H*) . zhat` for the mode scaled by the complex amplitude `amp`.
#[must_use]
pub(super) fn reference_poynting_z(fields: &ReferenceModeFields, amp: Cplx, zhat: Vec3) -> f32 {
    let e = fields.e.scale_complex(amp);
    let h = fields.h.scale_complex(amp);
    let hc = h.conj();
    // (E x H*).zhat, complex; the physical flux is 0.5*Re(...).
    let s = e.cross(hc);
    0.5 * s.dot_real(zhat).re
}

/// `reference_poynting_z` for amplitude one, from the real part of the cross product only.
#[must_use]
pub(super) fn reference_poynting_z_unit(fields: &ReferenceModeFields, zhat: Vec3) -> f32 {
    let hc = fields.h.conj();
    let s_re = fields.e.re.cross(hc.re) - fields.e.im.cross(hc.im);
    0.5 * s_re.dot(zhat)
}

/// `[E_that, E_s, H_that, H_s]` of a world-space mode.
#[must_use]
pub(super) fn reference_tangential_components(
    fields: &ReferenceModeFields,
    that: Vec3,
    s_axis: Vec3,
) -> [Cplx; 4] {
    [
        fields.e.dot_real(that),
        fields.e.dot_real(s_axis),
        fields.h.dot_real(that),
        fields.h.dot_real(s_axis),
    ]
}

/// The reference internal-event solution: amplitudes and intrinsic fluxes.
pub(super) struct ReferenceInternal {
    /// Reflected ordinary amplitude.
    pub r_o: Cplx,
    /// Reflected extraordinary amplitude.
    pub r_e: Cplx,
    /// Transmitted s amplitude.
    pub t_s: Cplx,
    /// Transmitted p amplitude.
    pub t_p: Cplx,
    /// Flux of the reflected ordinary mode.
    pub flux_ro: f32,
    /// Flux of the reflected extraordinary mode.
    pub flux_re: f32,
    /// Flux of the transmitted s mode.
    pub flux_ts: f32,
    /// Flux of the transmitted p mode.
    pub flux_tp: f32,
    /// Flux of the incident mode.
    pub flux_inc: f32,
}

/// The pivoted 4x4 solve of the crystal-to-air event, with world-space mode fields.
#[must_use]
pub(super) fn reference_internal_solve(
    n_mode_inc: f32,
    n_ord: f32,
    n_ext: f32,
    c_axis: Vec3,
    frame: &UniaxialFrame,
    incident_is_ordinary: bool,
) -> ReferenceInternal {
    let k_tan = n_mode_inc * frame.sin_i;
    let roots = uniaxial_q_roots(n_ord, n_ext, frame, k_tan);

    let f_inc = if incident_is_ordinary {
        reference_ordinary_mode_fields(n_ord, c_axis, frame.that, frame.zhat, k_tan, roots.qo_plus)
    } else {
        reference_extraordinary_mode_fields(
            n_ord,
            n_ext,
            c_axis,
            frame.that,
            frame.zhat,
            k_tan,
            roots.qe_plus,
        )
    };
    let f_ord_bwd = reference_ordinary_mode_fields(
        n_ord,
        c_axis,
        frame.that,
        frame.zhat,
        k_tan,
        roots.qo_minus,
    );
    let f_ext_bwd = reference_extraordinary_mode_fields(
        n_ord,
        n_ext,
        c_axis,
        frame.that,
        frame.zhat,
        k_tan,
        roots.qe_minus,
    );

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
    let k_iso = CVec3::wavevector(frame.that, frame.zhat, k_tan, cos_t.scale(n2));
    let s_axis_c = CVec3::from_real(frame.s_axis);
    let e_perp_t = s_axis_c;
    let h_perp_t = k_iso.cross(e_perp_t);
    let e_par_t = k_iso.cross(s_axis_c).scale_real(-1.0 / (n2 * n2));
    let h_par_t = k_iso.cross(e_par_t);
    let f_perp_t = ReferenceModeFields {
        e: e_perp_t,
        h: h_perp_t,
    };
    let f_par_t = ReferenceModeFields {
        e: e_par_t,
        h: h_par_t,
    };

    let inc_c = reference_tangential_components(&f_inc, frame.that, frame.s_axis);
    let ord_comp = reference_tangential_components(&f_ord_bwd, frame.that, frame.s_axis);
    let ext_comp = reference_tangential_components(&f_ext_bwd, frame.that, frame.s_axis);
    let perp_comp = reference_tangential_components(&f_perp_t, frame.that, frame.s_axis);
    let par_comp = reference_tangential_components(&f_par_t, frame.that, frame.s_axis);

    let mut a = [[Cplx::ZERO; 4]; 4];
    let mut b = [Cplx::ZERO; 4];
    for i in 0..4 {
        a[i] = [
            ord_comp[i],
            ext_comp[i],
            Cplx::ZERO.sub(perp_comp[i]),
            Cplx::ZERO.sub(par_comp[i]),
        ];
        b[i] = Cplx::ZERO.sub(inc_c[i]);
    }
    let sol = solve4(a, b);
    let [r_ord, r_ext, t_perp, t_par] = sol;

    let flux_ord = reference_poynting_z_unit(&f_ord_bwd, frame.zhat).abs();
    let flux_ext = reference_poynting_z_unit(&f_ext_bwd, frame.zhat).abs();
    let flux_perp = reference_poynting_z_unit(&f_perp_t, frame.zhat).abs();
    let flux_par = reference_poynting_z_unit(&f_par_t, frame.zhat).abs();
    let flux_inc = reference_poynting_z_unit(&f_inc, frame.zhat).abs();

    ReferenceInternal {
        r_o: r_ord,
        r_e: r_ext,
        t_s: t_perp,
        t_p: t_par,
        flux_ro: flux_ord,
        flux_re: flux_ext,
        flux_ts: flux_perp,
        flux_tp: flux_par,
        flux_inc,
    }
}

/// The reference entry-event solution for one incident polarization.
pub(super) struct ReferenceEntry {
    /// Reflected s amplitude.
    pub r_s: Cplx,
    /// Reflected p amplitude.
    pub r_p: Cplx,
    /// Transmitted ordinary amplitude.
    pub t_o: Cplx,
    /// Transmitted extraordinary amplitude.
    pub t_e: Cplx,
    /// Flux of the transmitted ordinary mode.
    pub flux_o: f32,
    /// Flux of the transmitted extraordinary mode.
    pub flux_e: f32,
    /// World direction of the transmitted ordinary field.
    pub o_hat: Vec3,
    /// World direction of the transmitted extraordinary field.
    pub e_hat: Vec3,
}

/// The tangential components of the incidence-side isotropic modes.
struct ReferenceIncidence {
    incident_s: [Cplx; 4],
    incident_p: [Cplx; 4],
    reflected_s: [Cplx; 4],
    reflected_p: [Cplx; 4],
}

/// The incident and reflected isotropic (s, p) modes, built as world-space fields.
fn reference_incidence_frame(n1: f32, frame: &UniaxialFrame) -> ReferenceIncidence {
    let k_tan = n1 * frame.sin_i;
    let k_fwd = CVec3::wavevector(frame.that, frame.zhat, k_tan, Cplx::re(n1 * frame.cos_i));
    let k_back = CVec3::wavevector(frame.that, frame.zhat, k_tan, Cplx::re(-n1 * frame.cos_i));
    let s_axis_c = CVec3::from_real(frame.s_axis);
    let e_perp_fwd = s_axis_c;
    let h_perp_fwd = k_fwd.cross(e_perp_fwd);
    let e_par_back = k_back.cross(s_axis_c).scale_real(-1.0 / (n1 * n1));
    let e_par_fwd = k_fwd.cross(s_axis_c).scale_real(-1.0 / (n1 * n1));

    let inc_s = ReferenceModeFields {
        e: e_perp_fwd,
        h: h_perp_fwd,
    };
    let inc_p = ReferenceModeFields {
        e: e_par_fwd,
        h: k_fwd.cross(e_par_fwd),
    };
    let refl_s = ReferenceModeFields {
        e: s_axis_c,
        h: k_back.cross(s_axis_c),
    };
    let refl_p = ReferenceModeFields {
        e: e_par_back,
        h: k_back.cross(e_par_back),
    };

    ReferenceIncidence {
        incident_s: reference_tangential_components(&inc_s, frame.that, frame.s_axis),
        incident_p: reference_tangential_components(&inc_p, frame.that, frame.s_axis),
        reflected_s: reference_tangential_components(&refl_s, frame.that, frame.s_axis),
        reflected_p: reference_tangential_components(&refl_p, frame.that, frame.s_axis),
    }
}

/// The pivoted 4x4 solve of the air-to-crystal event for both incident polarizations,
/// returned as `(s_incident, p_incident)`.
#[must_use]
pub(super) fn reference_entry_solve_pair(
    n1: f32,
    n_o: f32,
    n_e: f32,
    c_axis: Vec3,
    frame: &UniaxialFrame,
) -> (ReferenceEntry, ReferenceEntry) {
    let inc = reference_incidence_frame(n1, frame);
    let k_tan = n1 * frame.sin_i;
    let roots = uniaxial_q_roots(n_o, n_e, frame, k_tan);
    let fo =
        reference_ordinary_mode_fields(n_o, c_axis, frame.that, frame.zhat, k_tan, roots.qo_plus);
    let fe = reference_extraordinary_mode_fields(
        n_o,
        n_e,
        c_axis,
        frame.that,
        frame.zhat,
        k_tan,
        roots.qe_plus,
    );

    let ord_c = reference_tangential_components(&fo, frame.that, frame.s_axis);
    let ext_c = reference_tangential_components(&fe, frame.that, frame.s_axis);

    let mut a = [[Cplx::ZERO; 4]; 4];
    let mut b_s = [Cplx::ZERO; 4];
    let mut b_p = [Cplx::ZERO; 4];
    for i in 0..4 {
        a[i] = [
            inc.reflected_s[i],
            inc.reflected_p[i],
            Cplx::ZERO.sub(ord_c[i]),
            Cplx::ZERO.sub(ext_c[i]),
        ];
        b_s[i] = Cplx::ZERO.sub(inc.incident_s[i]);
        b_p[i] = Cplx::ZERO.sub(inc.incident_p[i]);
    }
    let (sol_s, sol_p) = solve4_two_rhs(a, b_s, b_p);
    let flux_o = reference_poynting_z_unit(&fo, frame.zhat).abs();
    let flux_e = reference_poynting_z_unit(&fe, frame.zhat).abs();
    let o_hat = fo.e.re.normalize_or_zero();
    let e_hat = fe.e.re.normalize_or_zero();
    let s_sol = ReferenceEntry {
        r_s: sol_s[0],
        r_p: sol_s[1],
        t_o: sol_s[2],
        t_e: sol_s[3],
        flux_o,
        flux_e,
        o_hat,
        e_hat,
    };
    let p_sol = ReferenceEntry {
        r_s: sol_p[0],
        r_p: sol_p[1],
        t_o: sol_p[2],
        t_e: sol_p[3],
        flux_o,
        flux_e,
        o_hat,
        e_hat,
    };
    (s_sol, p_sol)
}
