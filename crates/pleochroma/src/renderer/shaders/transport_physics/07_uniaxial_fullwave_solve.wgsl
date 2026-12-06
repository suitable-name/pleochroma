// optics::raytracer::uniaxial_fresnel::EntryIncidenceFrame / entry_incidence_frame. Built once
// per bounce (`n1 == 1.0` at an air->crystal entry, the same for every channel) and shared by
// each channel's `entry_solve_pair_with_incidence` call.
// `k_tan`, `q1` and `q1_over_n2` are the incidence-side numbers of the 2x2 entry system.
struct EntryIncidenceFrameW {
    k_tan: f32,
    q1: f32,
    q1_over_n2: f32,
}

fn entry_incidence_frame(n1: f32, frame: UniaxialFrameW) -> EntryIncidenceFrameW {
    var result = EntryIncidenceFrameW();
    let q1 = n1 * frame.cos_i;
    result.k_tan = n1 * frame.sin_i;
    result.q1 = q1;
    result.q1_over_n2 = q1 / (n1 * n1);
    return result;
}

// optics::raytracer::uniaxial_fresnel::entry::entry_rows: the two continuity rows of one
// crystal mode against the incidence side.
fn entry_rows(m: FrameModeW, q1: f32, q1_over_n2: f32) -> Cplx2W {
    return Cplx2W(
        cplx_sub(m.ht, cplx_scale(m.es, q1)),
        cplx_add(m.et, cplx_scale(m.hs, q1_over_n2)),
    );
}

// optics::raytracer::uniaxial_fresnel::EntryPolarizationSolution /
// entry_solve_pair_with_incidence
struct EntrySolW {
    r_s: Cplx,
    r_p: Cplx,
    t_o: Cplx,
    t_e: Cplx,
    flux_o: f32,
    flux_e: f32,
    o_hat: vec3<f32>,
    e_hat: vec3<f32>,
}

struct EntryPairResultW {
    s_sol: EntrySolW,
    p_sol: EntrySolW,
}

fn entry_solve_pair_with_incidence(
    inc: EntryIncidenceFrameW,
    n1: f32,
    n_o: f32,
    n_e: f32,
    c_axis: vec3<f32>,
    frame: UniaxialFrameW,
) -> EntryPairResultW {
    let k_tan = inc.k_tan;
    let roots = uniaxial_q_roots(n_o, n_e, frame, k_tan);
    let ord_mode = ordinary_frame_mode(n_o, frame, k_tan, roots.qo_plus);
    let ext_mode = extraordinary_frame_mode(n_o, n_e, frame, k_tan, roots.qe_plus);

    let rows_ord = entry_rows(ord_mode, inc.q1, inc.q1_over_n2);
    let rows_ext = entry_rows(ext_mode, inc.q1, inc.q1_over_n2);
    let rhs_s = Cplx2W(cplx_re(-2.0 * inc.q1), cplx_zero());
    let rhs_p = Cplx2W(cplx_zero(), cplx_re(2.0 * inc.q1_over_n2));
    let amp = solve2_two_rhs(rows_ord.x, rows_ext.x, rows_ord.y, rows_ext.y, rhs_s, rhs_p);

    let flux_o = abs(frame_mode_flux(ord_mode));
    let flux_e = abs(frame_mode_flux(ext_mode));
    let o_hat = normalize_or_zero(frame_mode_e_world(ord_mode, frame));
    let e_hat = normalize_or_zero(frame_mode_e_world(ext_mode, frame));

    // Reflected amplitudes: `G_Es - I_Es` and `G_Hs - I_Hs`, with `(I_Es, I_Hs)` equal to
    // `(1, 0)` for incident s and `(0, 1)` for incident p.
    var s_sol = EntrySolW();
    s_sol.r_s = cplx_sub(
        cplx_add(cplx_mul(amp.first.x, ord_mode.es), cplx_mul(amp.first.y, ext_mode.es)),
        cplx_re(1.0),
    );
    s_sol.r_p = cplx_add(cplx_mul(amp.first.x, ord_mode.hs), cplx_mul(amp.first.y, ext_mode.hs));
    s_sol.t_o = amp.first.x;
    s_sol.t_e = amp.first.y;
    s_sol.flux_o = flux_o;
    s_sol.flux_e = flux_e;
    s_sol.o_hat = o_hat;
    s_sol.e_hat = e_hat;

    var p_sol = EntrySolW();
    p_sol.r_s = cplx_add(cplx_mul(amp.second.x, ord_mode.es), cplx_mul(amp.second.y, ext_mode.es));
    p_sol.r_p = cplx_sub(
        cplx_add(cplx_mul(amp.second.x, ord_mode.hs), cplx_mul(amp.second.y, ext_mode.hs)),
        cplx_re(1.0),
    );
    p_sol.t_o = amp.second.x;
    p_sol.t_e = amp.second.y;
    p_sol.flux_o = flux_o;
    p_sol.flux_e = flux_e;
    p_sol.o_hat = o_hat;
    p_sol.e_hat = e_hat;

    var result = EntryPairResultW();
    result.s_sol = s_sol;
    result.p_sol = p_sol;
    return result;
}

// optics::raytracer::uniaxial_fresnel::entry_solve_pair. A single-call wrapper for the Tier 2
// check, bit-identical to `entry_incidence_frame` plus `entry_solve_pair_with_incidence`. The
// production call sites use those two directly and share one frame across the 8 channels.
fn entry_solve_pair(n1: f32, n_o: f32, n_e: f32, c_axis: vec3<f32>, frame: UniaxialFrameW) -> EntryPairResultW {
    let inc = entry_incidence_frame(n1, frame);
    return entry_solve_pair_with_incidence(inc, n1, n_o, n_e, c_axis, frame);
}

// optics::raytracer::uniaxial_fresnel::InternalPolarizationSolution / internal_solve
struct InternalSolW {
    r_o: Cplx,
    r_e: Cplx,
    t_s: Cplx,
    t_p: Cplx,
    flux_ro: f32,
    flux_re: f32,
    flux_ts: f32,
    flux_tp: f32,
    flux_inc: f32,
    o_hat: vec3<f32>,
    e_hat: vec3<f32>,
}

// optics::raytracer::uniaxial_fresnel::internal::exit_rows: the two continuity rows of one
// crystal mode against the isotropic exit side (`inv_n2_sq` is `1 / n2^2`).
fn internal_exit_rows(m: FrameModeW, q_t: Cplx, inv_n2_sq: f32) -> Cplx2W {
    return Cplx2W(
        cplx_add(m.ht, cplx_mul(q_t, m.es)),
        cplx_sub(m.et, cplx_scale(cplx_mul(q_t, m.hs), inv_n2_sq)),
    );
}

fn internal_solve(
    n_mode_inc: f32,
    n_o: f32,
    n_e: f32,
    c_axis: vec3<f32>,
    frame: UniaxialFrameW,
    incident_is_ordinary: bool,
) -> InternalSolW {
    let k_tan = n_mode_inc * frame.sin_i;
    let roots = uniaxial_q_roots(n_o, n_e, frame, k_tan);

    var inc = FrameModeW();
    if (incident_is_ordinary) {
        inc = ordinary_frame_mode(n_o, frame, k_tan, roots.qo_plus);
    } else {
        inc = extraordinary_frame_mode(n_o, n_e, frame, k_tan, roots.qe_plus);
    }
    let ord_bwd = ordinary_frame_mode(n_o, frame, k_tan, roots.qo_minus);
    let ext_bwd = extraordinary_frame_mode(n_o, n_e, frame, k_tan, roots.qe_minus);

    let n2 = 1.0;
    let zeta = k_tan / n2;
    var cos_t = Cplx();
    if (abs(zeta) <= 1.0) {
        cos_t = cplx_re(sqrt(max(fma(zeta, -zeta, 1.0), 0.0)));
    } else {
        var ct = Cplx();
        ct.re = 0.0;
        ct.im = sqrt(fma(zeta, zeta, -1.0));
        cos_t = ct;
    }
    let q_t = cplx_scale(cos_t, n2);
    let inv_n2_sq = 1.0 / (n2 * n2);

    let rows_ord = internal_exit_rows(ord_bwd, q_t, inv_n2_sq);
    let rows_ext = internal_exit_rows(ext_bwd, q_t, inv_n2_sq);
    let rows_inc = internal_exit_rows(inc, q_t, inv_n2_sq);
    let rhs = Cplx2W(cplx_sub(cplx_zero(), rows_inc.x), cplx_sub(cplx_zero(), rows_inc.y));
    let refl = solve2(rows_ord.x, rows_ext.x, rows_ord.y, rows_ext.y, rhs);
    let flux_exit = 0.5 * abs(q_t.re);

    var result = InternalSolW();
    result.r_o = refl.x;
    result.r_e = refl.y;
    result.t_s = cplx_add(cplx_add(inc.es, cplx_mul(refl.x, ord_bwd.es)), cplx_mul(refl.y, ext_bwd.es));
    result.t_p = cplx_add(cplx_add(inc.hs, cplx_mul(refl.x, ord_bwd.hs)), cplx_mul(refl.y, ext_bwd.hs));
    result.flux_ro = abs(frame_mode_flux(ord_bwd));
    result.flux_re = abs(frame_mode_flux(ext_bwd));
    result.flux_ts = flux_exit;
    result.flux_tp = flux_exit * inv_n2_sq;
    result.flux_inc = abs(frame_mode_flux(inc));
    result.o_hat = normalize_or_zero(frame_mode_e_world(ord_bwd, frame));
    result.e_hat = normalize_or_zero(frame_mode_e_world(ext_bwd, frame));
    return result;
}

// optics::raytracer::uniaxial_fresnel::azimuth2_in_frame
// A `dir` with no component in the frame gives (0, 0), which the callers turn into an
// unpolarized deposit.
fn azimuth2_in_frame(dir: vec3<f32>, s_axis: vec3<f32>, p_axis: vec3<f32>) -> vec2<f32> {
    let s_comp = dot(dir, s_axis);
    let p_comp = dot(dir, p_axis);
    let norm = max(fma(p_comp, p_comp, s_comp * s_comp), 1e-12);
    let cos_2psi = fma(p_comp, -p_comp, s_comp * s_comp) / norm;
    let sin_2psi = 2.0 * s_comp * p_comp / norm;
    return vec2<f32>(cos_2psi, sin_2psi);
}

// optics::raytracer::uniaxial_fresnel::jones_to_mueller
fn jones_to_mueller(j_ss: Cplx, j_sp: Cplx, j_ps: Cplx, j_pp: Cplx) -> mat4x4<f32> {
    let m_ss = cplx_norm_sqr(j_ss);
    let m_sp = cplx_norm_sqr(j_sp);
    let m_ps = cplx_norm_sqr(j_ps);
    let m_pp = cplx_norm_sqr(j_pp);

    let a_ssp = cplx_mul(j_ss, cplx_conj(j_sp));
    let a_pep = cplx_mul(j_ps, cplx_conj(j_pp));
    let a_ssp_plus = cplx_add(a_ssp, a_pep);
    let a_ssp_minus = cplx_sub(a_ssp, a_pep);

    let b_sp = cplx_mul(j_ss, cplx_conj(j_ps));
    let b_pp = cplx_mul(j_sp, cplx_conj(j_pp));

    let c_sspp = cplx_mul(j_ss, cplx_conj(j_pp));
    let c_spps = cplx_mul(j_sp, cplx_conj(j_ps));

    let i_i = 0.5 * (m_ss + m_ps + m_sp + m_pp);
    let i_q = 0.5 * (m_ss + m_ps - m_sp - m_pp);
    let i_u = a_ssp_plus.re;
    let i_v = a_ssp_plus.im;

    let q_i = 0.5 * (m_ss - m_ps + m_sp - m_pp);
    let q_q = 0.5 * ((m_ss - m_ps - m_sp) + m_pp);
    let q_u = a_ssp_minus.re;
    let q_v = a_ssp_minus.im;

    let u_i = b_sp.re + b_pp.re;
    let u_q = b_sp.re - b_pp.re;
    let u_u = c_sspp.re + c_spps.re;
    let u_v = c_sspp.im - c_spps.im;

    let v_i = -(b_sp.im + b_pp.im);
    let v_q = -(b_sp.im) + b_pp.im;
    let v_u = -(c_sspp.im + c_spps.im);
    let v_v = c_sspp.re - c_spps.re;

    return mat4x4<f32>(
        vec4<f32>(i_i, q_i, u_i, v_i),
        vec4<f32>(i_q, q_q, u_q, v_q),
        vec4<f32>(i_u, q_u, u_u, v_u),
        vec4<f32>(i_v, q_v, u_v, v_v),
    );
}

// optics::raytracer::uniaxial_fresnel::mode_power. `stokes` is this shader tree's usual
// `vec4<f32>(I, Q, U, V)` convention (`.x`/`.y`/`.z`/`.w`).
fn mode_power(t_s: Cplx, t_p: Cplx, mode_flux: f32, inc_flux: f32, stokes: vec4<f32>) -> f32 {
    let m_s = cplx_norm_sqr(t_s);
    let m_p = cplx_norm_sqr(t_p);
    let cross_term = cplx_mul(t_s, cplx_conj(t_p));
    let inner = 0.5 * fma(m_s, stokes.x + stokes.y, m_p * (stokes.x - stokes.y));
    let raw = fma(cross_term.im, stokes.w, fma(cross_term.re, stokes.z, inner));
    return (mode_flux / max(inc_flux, 1e-12)) * raw;
}

