//! The local incidence frame and the closed-form mode fields built from it.
//!
//! The ordinary/extraordinary wavevector normal-component roots, the per-mode field
//! components in interface-frame coordinates built from them, and the Poynting flux those
//! fields carry through the interface.

use super::complex::Cplx;
use glam::Vec3;

/// The local orthonormal frame and optic-axis direction cosines shared by every channel at
/// one bounce. Purely geometric, so built once per bounce and reused for each channel's
/// own `n_o`/`n_e` solve.
#[derive(Clone, Copy)]
pub(crate) struct UniaxialFrame {
    /// The in-plane propagation axis; read by the reference solves and the GPU twin checks.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub that: Vec3,
    /// The interface normal pointing into the medium; read by the same checks.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub zhat: Vec3,
    /// The incidence-plane normal; read by the same checks.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub s_axis: Vec3,
    /// The incidence cosine; read by the entry solve and the same checks.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub cos_i: f32,
    pub sin_i: f32,
    pub alpha: f32,
    pub beta: f32,
    pub gamma: f32,
}

impl UniaxialFrame {
    /// Builds the frame from the wave normal, interface normal and incidence cosine.
    /// `normal` faces the incident ray (`(-k_hat).dot(normal) == cos_i`, as in
    /// `compute_bounce_refraction_geometry`). At normal incidence (`sin_i ~ 0`) the
    /// in-plane axes are only defined up to a rotation about `normal`, so a fixed fallback
    /// axis is used there.
    #[must_use]
    pub(crate) fn build(k_hat: Vec3, normal: Vec3, c_axis: Vec3, cos_i: f32) -> Self {
        let zhat = -normal;
        let s_cross = incidence_cross(k_hat, normal);
        let sin_i = s_cross.length();
        let s_axis = incidence_s_axis(normal, s_cross, sin_i);
        let that = s_axis.cross(zhat).normalize_or_zero();
        // Only the entry solve and the checks read the incidence cosine back.
        #[cfg(not(any(test, feature = "gpu-self-test")))]
        let _ = cos_i;
        Self {
            #[cfg(any(test, feature = "gpu-self-test"))]
            that,
            #[cfg(any(test, feature = "gpu-self-test"))]
            zhat,
            #[cfg(any(test, feature = "gpu-self-test"))]
            s_axis,
            #[cfg(any(test, feature = "gpu-self-test"))]
            cos_i,
            sin_i,
            alpha: c_axis.dot(that),
            beta: c_axis.dot(s_axis),
            gamma: c_axis.dot(zhat),
        }
    }
}

/// Cross the small transverse difference with the normal to avoid cancellation
/// between nearly equal products at normal incidence.
pub(crate) fn incidence_cross(k_hat: Vec3, normal: Vec3) -> Vec3 {
    let aligned = if k_hat.dot(normal) > 0.0 {
        normal
    } else {
        -normal
    };
    (k_hat - aligned).cross(normal)
}

/// Unit S axis from the raw incidence cross product, with a deterministic pole basis.
pub(crate) fn incidence_s_axis(normal: Vec3, s_cross: Vec3, sin_i: f32) -> Vec3 {
    if sin_i > 0.0 {
        let that = (s_cross / sin_i).cross(-normal);
        return (-normal).cross(that).normalize_or_zero();
    }
    let zhat = -normal;
    let fallback = if zhat.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    zhat.cross(fallback).normalize_or_zero()
}

/// Closed-form normal-component (`q`, along `zhat`) roots of the ordinary and
/// extraordinary waves, after Lekner (1991). `_plus` is the root that propagates or
/// decays along `+zhat`, into the medium. `_minus` is the other root. For the extraordinary
/// wave it is not simply `-qe_plus`, because of the walk-off term `alpha * gamma`.
///
/// `tangential` is the shared tangential wavevector magnitude `K = n1 * sin_i`, where `n1`
/// is the current medium's index (`1.0` for air, or the incident mode's index at an
/// internal or exit interface).
#[derive(Clone, Copy)]
pub(crate) struct QRoots {
    pub qo_plus: Cplx,
    pub qo_minus: Cplx,
    pub qe_plus: Cplx,
    pub qe_minus: Cplx,
}

#[cfg(test)]
thread_local! {
    /// The calls of [`uniaxial_q_roots`] on this thread, one per closed-form boundary solve
    /// (entry or internal): the count the solve-sharing tests of the ray tracer read.
    static Q_ROOT_SOLVES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// How many boundary solves ran on this thread so far.
#[cfg(test)]
pub(crate) fn boundary_solves() -> u32 {
    Q_ROOT_SOLVES.with(std::cell::Cell::get)
}

#[must_use]
pub(crate) fn uniaxial_q_roots(
    n_o: f32,
    n_e: f32,
    frame: &UniaxialFrame,
    tangential: f32,
) -> QRoots {
    #[cfg(test)]
    Q_ROOT_SOLVES.with(|solves| solves.set(solves.get() + 1));
    let ord_index_sq = n_o * n_o;
    let k2 = tangential * tangential;

    let ord_qz_sq = Cplx::re(ord_index_sq - k2);
    let ord_plus = ord_qz_sq.sqrt_forward_branch();
    let ord_minus = Cplx::ZERO.sub(ord_plus);

    // Isotropic limit (`n_o == n_e`, e.g. a zero stored birefringence): the extraordinary
    // roots equal the ordinary ones, so the extraordinary square root is skipped. The
    // difference is exactly zero only for equal indices.
    if n_o - n_e == 0.0 {
        return QRoots {
            qo_plus: ord_plus,
            qo_minus: ord_minus,
            qe_plus: ord_plus,
            qe_minus: ord_minus,
        };
    }

    let ext_n2 = n_e * n_e;
    let deleps = ext_n2 - ord_index_sq;
    let denom = (frame.gamma * frame.gamma).mul_add(deleps, ord_index_sq);
    let d_val = ord_index_sq
        * (frame.beta * frame.beta).mul_add(-deleps, ext_n2).mul_add(
            -k2,
            ext_n2 * (frame.gamma * frame.gamma).mul_add(deleps, ord_index_sq),
        );
    let sqrt_d = Cplx::re(d_val).sqrt_forward_branch();
    let shift = Cplx::re(frame.alpha * frame.gamma * tangential * deleps);
    let denom_c = Cplx::re(denom.max(1e-12));
    let ext_plus = sqrt_d.sub(shift).div(denom_c);
    let ext_minus = Cplx::ZERO.sub(sqrt_d).sub(shift).div(denom_c);

    QRoots {
        qo_plus: ord_plus,
        qo_minus: ord_minus,
        qe_plus: ext_plus,
        qe_minus: ext_minus,
    }
}

/// One uniaxial eigenmode at unit amplitude, in the interface frame `(that, s_axis, zhat)`.
///
/// The wave vector is `k = (K, 0, q)` with the real tangential wave number `K` and the complex
/// normal component `q`; the optic axis is `c = (alpha, beta, gamma)`. The ordinary mode has
/// `D = k x c`, `E = D / n_o^2`; the extraordinary mode has `D_o = k x c`, `D_e = k x D_o`,
/// `E = eps^-1 D_e` via the uniaxial tensor inverse
/// `eps^-1 = I/n_o^2 - ((n_e^2-n_o^2)/(n_o^2*n_e^2)) * c c^T`. `H = k x E` in both cases.
#[derive(Clone, Copy)]
pub(crate) struct FrameMode {
    /// `[E_that, E_s, H_that, H_s]`, the tangential components that continuity matches.
    pub comps: [Cplx; 4],
    /// The field `E` in frame coordinates `(that, s_axis, zhat)`; read by [`FrameMode::e_world`].
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub e: [Cplx; 3],
}

impl FrameMode {
    /// The z flux of the unit-amplitude mode: `0.5 * Re(E x H*) . zhat`, the time-averaged
    /// Poynting flux (in `k0`-normalized units) through the interface.
    #[must_use]
    pub(crate) fn flux(&self) -> f32 {
        let [e_that, e_s, h_that, h_s] = self.comps;
        // `Re(E_that conj(H_s))` and `Re(E_s conj(H_that))`: the z component of `E x H*`.
        let that_with_s = e_that.im.mul_add(h_s.im, e_that.re * h_s.re);
        let s_with_that = e_s.im.mul_add(h_that.im, e_s.re * h_that.re);
        0.5 * (that_with_s - s_with_that)
    }

    /// The real part of `E` in world space, not normalised.
    #[cfg(any(test, feature = "gpu-self-test"))]
    #[must_use]
    pub(crate) fn e_world(&self, frame: &UniaxialFrame) -> Vec3 {
        frame.that * self.e[0].re + frame.s_axis * self.e[1].re + frame.zhat * self.e[2].re
    }
}

/// `k x v` for `k = (tangential, 0, q)` and a complex vector `v`, in frame coordinates.
const fn cross_wave(tangential: f32, q: Cplx, v: [Cplx; 3]) -> [Cplx; 3] {
    [
        q.mul(v[1]).scale(-1.0),
        q.mul(v[0]).sub(v[2].scale(tangential)),
        v[1].scale(tangential),
    ]
}

/// `k x c` for `k = (tangential, 0, q)` and a real vector `c`, in frame coordinates.
const fn cross_wave_real(tangential: f32, q: Cplx, c: [f32; 3]) -> [Cplx; 3] {
    [
        q.scale(-c[1]),
        q.scale(c[0]).sub(Cplx::re(tangential * c[2])),
        Cplx::re(tangential * c[1]),
    ]
}

/// Squared sine of the angle between wave normal and optic axis below which the wave counts as
/// travelling along the axis (an angle under 1e-4).
const AXIAL_SIN_SQ: f32 = 1.0e-8;

/// The displacement of the ordinary mode, `k x c`, in frame coordinates.
///
/// Along the optic axis `k x c` vanishes and with it both mode fields, although the crystal
/// still carries two polarizations there (both with the ordinary index). Any direction
/// perpendicular to the wave normal is then an eigenmode, and `k x s_axis` is used: the in-plane
/// polarization for this mode, and `s_axis` for the extraordinary mode built from it.
fn ordinary_displacement(frame: &UniaxialFrame, tangential: f32, q: Cplx) -> [Cplx; 3] {
    let disp = cross_wave_real(tangential, q, [frame.alpha, frame.beta, frame.gamma]);
    let length_sq = disp[0].norm_sqr() + disp[1].norm_sqr() + disp[2].norm_sqr();
    let wave_sq = tangential.mul_add(tangential, q.norm_sqr());
    if length_sq <= AXIAL_SIN_SQ * wave_sq {
        cross_wave_real(tangential, q, [0.0, 1.0, 0.0])
    } else {
        disp
    }
}

/// The mode with field `E = efield` at wave vector `(tangential, 0, q)`: `H = k x E`.
const fn frame_mode_from_e(tangential: f32, q: Cplx, efield: [Cplx; 3]) -> FrameMode {
    let hfield = cross_wave(tangential, q, efield);
    FrameMode {
        comps: [efield[0], efield[1], hfield[0], hfield[1]],
        #[cfg(any(test, feature = "gpu-self-test"))]
        e: efield,
    }
}

/// The ordinary mode at normal component `q`.
#[must_use]
pub(crate) fn ordinary_frame_mode(
    n_o: f32,
    frame: &UniaxialFrame,
    tangential: f32,
    q: Cplx,
) -> FrameMode {
    let disp = ordinary_displacement(frame, tangential, q);
    let inv_n_o2 = 1.0 / (n_o * n_o);
    frame_mode_from_e(tangential, q, disp.map(|comp| comp.scale(inv_n_o2)))
}

/// The extraordinary mode at normal component `q`.
#[must_use]
pub(crate) fn extraordinary_frame_mode(
    n_ord: f32,
    n_ext: f32,
    frame: &UniaxialFrame,
    tangential: f32,
    q: Cplx,
) -> FrameMode {
    let n_ord2 = n_ord * n_ord;
    let n_ext2 = n_ext * n_ext;
    let deleps = n_ext2 - n_ord2;
    let axis = [frame.alpha, frame.beta, frame.gamma];
    let disp_ord = ordinary_displacement(frame, tangential, q);
    let disp_ext = cross_wave(tangential, q, disp_ord);
    let c_dot_d = disp_ext[0]
        .scale(axis[0])
        .add(disp_ext[1].scale(axis[1]))
        .add(disp_ext[2].scale(axis[2]));
    let tilt = c_dot_d.scale(deleps / (n_ord2 * n_ext2));
    let inv_n_ord2 = 1.0 / n_ord2;
    let efield =
        std::array::from_fn(|idx| disp_ext[idx].scale(inv_n_ord2).sub(tilt.scale(axis[idx])));
    frame_mode_from_e(tangential, q, efield)
}
