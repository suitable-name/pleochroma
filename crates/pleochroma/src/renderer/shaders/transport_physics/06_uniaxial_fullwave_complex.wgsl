// ---------------------------------------------------------------------------------
// Uniaxial Fresnel (Lekner 1991): GPU mirror of `optics::raytracer::uniaxial_fresnel`, a
// direct op-for-op translation. Complex arithmetic is written out on explicit re/im pairs, as
// the CPU `Cplx` is, because no other shader code uses complex numbers. `Cplx` keeps the Rust
// field names `re`/`im` rather than `vec2` `x`/`y`.
//
// The transport units use this for the uniaxial entry and for internal-reflection and exit
// solves, with the same `k_hat` x `c_axis` degenerate-axis guard as the CPU. Checked against
// the CPU by `renderer::gpu::transport_check`'s `run_entry_solve_pair` and `run_internal_solve`
// ULP checks, which feed identical inputs to both sides.
// ---------------------------------------------------------------------------------

struct Cplx {
    re: f32,
    im: f32,
}

fn cplx_re(re: f32) -> Cplx {
    var c = Cplx();
    c.re = re;
    c.im = 0.0;
    return c;
}

fn cplx_zero() -> Cplx {
    return cplx_re(0.0);
}

fn cplx_add(a: Cplx, b: Cplx) -> Cplx {
    var c = Cplx();
    c.re = a.re + b.re;
    c.im = a.im + b.im;
    return c;
}

fn cplx_sub(a: Cplx, b: Cplx) -> Cplx {
    var c = Cplx();
    c.re = a.re - b.re;
    c.im = a.im - b.im;
    return c;
}

fn cplx_mul(a: Cplx, b: Cplx) -> Cplx {
    var c = Cplx();
    c.re = a.re * b.re - a.im * b.im;
    c.im = a.re * b.im + a.im * b.re;
    return c;
}

fn cplx_scale(a: Cplx, s: f32) -> Cplx {
    var c = Cplx();
    c.re = a.re * s;
    c.im = a.im * s;
    return c;
}

fn cplx_conj(a: Cplx) -> Cplx {
    var c = Cplx();
    c.re = a.re;
    c.im = -a.im;
    return c;
}

fn cplx_norm_sqr(a: Cplx) -> f32 {
    return fma(a.im, a.im, a.re * a.re);
}

// optics::raytracer::uniaxial_fresnel::Cplx::div
fn cplx_div(a: Cplx, b: Cplx) -> Cplx {
    let denom = max(fma(b.im, b.im, b.re * b.re), 1e-20);
    var c = Cplx();
    c.re = fma(a.im, b.im, a.re * b.re) / denom;
    c.im = fma(a.re, -b.im, a.im * b.re) / denom;
    return c;
}

// optics::raytracer::uniaxial_fresnel::Cplx::sqrt_forward_branch
fn cplx_sqrt_forward_branch(a: Cplx) -> Cplx {
    // Mirrors the CPU's `Cplx::sqrt_forward_branch`. A pure negative real input puts `theta`
    // exactly at pi/2, where the sign of `cos(theta)` is rounding noise. Returning `i * sqrt(-a)`
    // directly gives both platforms the same result, with `im > 0`.
    if (a.im == 0.0 && a.re < 0.0) {
        var out0 = Cplx();
        out0.re = 0.0;
        out0.im = sqrt(-a.re);
        return out0;
    }
    // A real, non-negative input: `atan2(0, x) = 0`, `cos 0 = 1`, `sin 0 = 0`, so the general
    // path below returns exactly `(sqrt(sqrt(x * x)), 0)`; both call sites pass a real argument,
    // and this skips an `atan2`, a `cos` and a `sin` per call.
    if (a.im == 0.0) {
        return Cplx(sqrt(sqrt(a.re * a.re)), 0.0);
    }
    let r = sqrt(sqrt(cplx_norm_sqr(a)));
    let theta = atan2(a.im, a.re) * 0.5;
    var out = Cplx();
    out.re = r * cos(theta);
    out.im = r * sin(theta);
    if (out.re < 0.0) {
        // Mirrors the CPU: `re < 0` is `cos(pi/2)` rounding noise next to the negative real
        // axis; `im` takes its magnitude (the forward branch) on either side of the axis.
        out.re = -out.re;
        out.im = abs(out.im);
    }
    if (abs(out.re) < 1e-9 && out.im < 0.0) {
        out.re = -out.re;
        out.im = -out.im;
    }
    return out;
}

// A pair and a triple of complex numbers: the right-hand sides and solutions of the 2x2
// boundary systems, and the frame-coordinate vectors of the mode fields.
struct Cplx2W {
    x: Cplx,
    y: Cplx,
}

struct Cplx3W {
    x: Cplx,
    y: Cplx,
    z: Cplx,
}

// optics::raytracer::uniaxial_fresnel::UniaxialFrame::build
struct UniaxialFrameW {
    that: vec3<f32>,
    zhat: vec3<f32>,
    s_axis: vec3<f32>,
    p_axis: vec3<f32>,
    cos_i: f32,
    sin_i: f32,
    alpha: f32,
    beta: f32,
    gamma: f32,
}

fn incidence_cross(k_hat: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let aligned = select(-normal, normal, dot(k_hat, normal) > 0.0);
    return cross(k_hat - aligned, normal);
}

fn incidence_s_axis(normal: vec3<f32>, s_cross: vec3<f32>, sin_i: f32) -> vec3<f32> {
    if (sin_i > 0.0) {
        let that = cross(s_cross / sin_i, -normal);
        return normalize_or_zero(cross(-normal, that));
    }
    let zhat = -normal;
    let fallback = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(zhat.x) < 0.9);
    return normalize_or_zero(cross(zhat, fallback));
}

fn uniaxial_frame_build(k_hat: vec3<f32>, normal: vec3<f32>, c_axis: vec3<f32>, cos_i: f32) -> UniaxialFrameW {
    let zhat = -normal;
    let s_cross = incidence_cross(k_hat, normal);
    let sin_i = length(s_cross);
    let s_axis = incidence_s_axis(normal, s_cross, sin_i);
    let that = normalize_or_zero(cross(s_axis, zhat));
    return UniaxialFrameW(
        that, zhat, s_axis, cross(k_hat, s_axis), cos_i, sin_i,
        dot(c_axis, that), dot(c_axis, s_axis), dot(c_axis, zhat),
    );
}

// optics::raytracer::uniaxial_fresnel::uniaxial_q_roots
struct QRootsW {
    qo_plus: Cplx,
    qo_minus: Cplx,
    qe_plus: Cplx,
    qe_minus: Cplx,
}

fn uniaxial_q_roots(n_o: f32, n_e: f32, frame: UniaxialFrameW, tangential: f32) -> QRootsW {
    let n_o2 = n_o * n_o;
    let k2 = tangential * tangential;

    let qo2 = cplx_re(n_o2 - k2);
    let qo_plus = cplx_sqrt_forward_branch(qo2);
    let qo_minus = cplx_sub(cplx_zero(), qo_plus);

    var result = QRootsW();
    result.qo_plus = qo_plus;
    result.qo_minus = qo_minus;

    // Isotropic limit: at `n_o == n_e` both extraordinary roots equal the ordinary ones
    // exactly, as on the CPU fast path.
    if (n_o == n_e) {
        result.qe_plus = qo_plus;
        result.qe_minus = qo_minus;
        return result;
    }

    let n_e2 = n_e * n_e;
    let deleps = n_e2 - n_o2;
    let denom = fma(frame.gamma * frame.gamma, deleps, n_o2);
    let a_term = fma(frame.beta * frame.beta, -deleps, n_e2);
    let b_term = n_e2 * fma(frame.gamma * frame.gamma, deleps, n_o2);
    let d_val = n_o2 * fma(a_term, -k2, b_term);
    let sqrt_d = cplx_sqrt_forward_branch(cplx_re(d_val));
    let shift = cplx_re(frame.alpha * frame.gamma * tangential * deleps);
    let denom_c = cplx_re(max(denom, 1e-12));
    result.qe_plus = cplx_div(cplx_sub(sqrt_d, shift), denom_c);
    result.qe_minus = cplx_div(cplx_sub(cplx_sub(cplx_zero(), sqrt_d), shift), denom_c);
    return result;
}

// optics::raytracer::uniaxial_fresnel::FrameMode. One uniaxial eigenmode at unit amplitude in
// the interface frame (`that`, `s_axis`, `zhat`): `et, es, ht, hs` are the tangential components
// `[E_that, E_s, H_that, H_s]` and `ex, ey, ez` the field `E`.
struct FrameModeW {
    et: Cplx,
    es: Cplx,
    ht: Cplx,
    hs: Cplx,
    ex: Cplx,
    ey: Cplx,
    ez: Cplx,
}

// optics::raytracer::uniaxial_fresnel::frame::cross_wave: `k x v` for `k = (tangential, 0, q)`.
fn frame_cross_wave(tangential: f32, q: Cplx, v: Cplx3W) -> Cplx3W {
    return Cplx3W(
        cplx_scale(cplx_mul(q, v.y), -1.0),
        cplx_sub(cplx_mul(q, v.x), cplx_scale(v.z, tangential)),
        cplx_scale(v.y, tangential),
    );
}

// optics::raytracer::uniaxial_fresnel::frame::cross_wave_real: `k x c` for a real vector `c`.
fn frame_cross_wave_real(tangential: f32, q: Cplx, c: vec3<f32>) -> Cplx3W {
    return Cplx3W(
        cplx_scale(q, -c.y),
        cplx_sub(cplx_scale(q, c.x), cplx_re(tangential * c.z)),
        cplx_re(tangential * c.y),
    );
}

// optics::raytracer::uniaxial_fresnel::frame::AXIAL_SIN_SQ.
const AXIAL_SIN_SQ: f32 = 1.0e-8;

// optics::raytracer::uniaxial_fresnel::frame::ordinary_displacement: `k x c`, or `k x s_axis`
// where the wave travels along the optic axis and `k x c` vanishes.
fn frame_ordinary_displacement(frame: UniaxialFrameW, tangential: f32, q: Cplx) -> Cplx3W {
    let disp = frame_cross_wave_real(tangential, q, vec3<f32>(frame.alpha, frame.beta, frame.gamma));
    let length_sq = cplx_norm_sqr(disp.x) + cplx_norm_sqr(disp.y) + cplx_norm_sqr(disp.z);
    let wave_sq = fma(tangential, tangential, cplx_norm_sqr(q));
    if (length_sq <= AXIAL_SIN_SQ * wave_sq) {
        return frame_cross_wave_real(tangential, q, vec3<f32>(0.0, 1.0, 0.0));
    }
    return disp;
}

// optics::raytracer::uniaxial_fresnel::frame::frame_mode_from_e: `H = k x E`.
fn frame_mode_from_e(tangential: f32, q: Cplx, efield: Cplx3W) -> FrameModeW {
    let hfield = frame_cross_wave(tangential, q, efield);
    return FrameModeW(efield.x, efield.y, hfield.x, hfield.y, efield.x, efield.y, efield.z);
}

// optics::raytracer::uniaxial_fresnel::ordinary_frame_mode
fn ordinary_frame_mode(n_o: f32, frame: UniaxialFrameW, tangential: f32, q: Cplx) -> FrameModeW {
    let disp = frame_ordinary_displacement(frame, tangential, q);
    let inv_n_o2 = 1.0 / (n_o * n_o);
    let efield = Cplx3W(
        cplx_scale(disp.x, inv_n_o2),
        cplx_scale(disp.y, inv_n_o2),
        cplx_scale(disp.z, inv_n_o2),
    );
    return frame_mode_from_e(tangential, q, efield);
}

// optics::raytracer::uniaxial_fresnel::extraordinary_frame_mode
fn extraordinary_frame_mode(n_o: f32, n_e: f32, frame: UniaxialFrameW, tangential: f32, q: Cplx) -> FrameModeW {
    let n_o2 = n_o * n_o;
    let n_e2 = n_e * n_e;
    let deleps = n_e2 - n_o2;
    let axis = vec3<f32>(frame.alpha, frame.beta, frame.gamma);
    let d_o = frame_ordinary_displacement(frame, tangential, q);
    let d_e = frame_cross_wave(tangential, q, d_o);
    let c_dot_d = cplx_add(cplx_add(cplx_scale(d_e.x, axis.x), cplx_scale(d_e.y, axis.y)), cplx_scale(d_e.z, axis.z));
    let tilt = cplx_scale(c_dot_d, deleps / (n_o2 * n_e2));
    let inv_n_o2 = 1.0 / n_o2;
    let efield = Cplx3W(
        cplx_sub(cplx_scale(d_e.x, inv_n_o2), cplx_scale(tilt, axis.x)),
        cplx_sub(cplx_scale(d_e.y, inv_n_o2), cplx_scale(tilt, axis.y)),
        cplx_sub(cplx_scale(d_e.z, inv_n_o2), cplx_scale(tilt, axis.z)),
    );
    return frame_mode_from_e(tangential, q, efield);
}

// optics::raytracer::uniaxial_fresnel::FrameMode::flux: the z flux of the unit-amplitude mode,
// `0.5 * Re(E x H*) . zhat`.
fn frame_mode_flux(m: FrameModeW) -> f32 {
    let that_with_s = fma(m.et.im, m.hs.im, m.et.re * m.hs.re);
    let s_with_that = fma(m.es.im, m.ht.im, m.es.re * m.ht.re);
    return 0.5 * (that_with_s - s_with_that);
}

// optics::raytracer::uniaxial_fresnel::FrameMode::e_world: the real part of `E` in world space,
// not normalised.
fn frame_mode_e_world(m: FrameModeW, frame: UniaxialFrameW) -> vec3<f32> {
    return frame.that * m.ex.re + frame.s_axis * m.ey.re + frame.zhat * m.ez.re;
}

// optics::raytracer::uniaxial_fresnel::linalg::solve2: `a11 x + a12 y = b.x`,
// `a21 x + a22 y = b.y` by Cramer's rule with one reciprocal.
fn solve2(a11: Cplx, a12: Cplx, a21: Cplx, a22: Cplx, b: Cplx2W) -> Cplx2W {
    let det = cplx_sub(cplx_mul(a11, a22), cplx_mul(a12, a21));
    let inv = cplx_div(cplx_re(1.0), det);
    return Cplx2W(
        cplx_mul(cplx_sub(cplx_mul(b.x, a22), cplx_mul(a12, b.y)), inv),
        cplx_mul(cplx_sub(cplx_mul(a11, b.y), cplx_mul(b.x, a21)), inv),
    );
}

struct Solve2TwoRhsW {
    first: Cplx2W,
    second: Cplx2W,
}

// optics::raytracer::uniaxial_fresnel::linalg::solve2_two_rhs: `solve2` for two right-hand
// sides against one matrix, with one determinant and one reciprocal.
fn solve2_two_rhs(a11: Cplx, a12: Cplx, a21: Cplx, a22: Cplx, b1: Cplx2W, b2: Cplx2W) -> Solve2TwoRhsW {
    let det = cplx_sub(cplx_mul(a11, a22), cplx_mul(a12, a21));
    let inv = cplx_div(cplx_re(1.0), det);
    let first = Cplx2W(
        cplx_mul(cplx_sub(cplx_mul(b1.x, a22), cplx_mul(a12, b1.y)), inv),
        cplx_mul(cplx_sub(cplx_mul(a11, b1.y), cplx_mul(b1.x, a21)), inv),
    );
    let second = Cplx2W(
        cplx_mul(cplx_sub(cplx_mul(b2.x, a22), cplx_mul(a12, b2.y)), inv),
        cplx_mul(cplx_sub(cplx_mul(a11, b2.y), cplx_mul(b2.x, a21)), inv),
    );
    return Solve2TwoRhsW(first, second);
}

