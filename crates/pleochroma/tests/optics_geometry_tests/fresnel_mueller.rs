//! Tests for the Fresnel Mueller matrices.
//!
//! At normal incidence `MuellerMatrix::fresnel_transmission` has no polarization effect, so
//! its (1,1) and (3,3) elements must be equal. At oblique incidence reflection plus
//! transmission conserves flux per polarization.

use pleochroma::optics::polarization::MuellerMatrix;

// ---------------------------------------------------------------------------
// fresnel_transmission must not apply a sqrt() to the (3,3) element. At normal incidence
// m11 and m33 of the Mueller matrix must be equal.
// ---------------------------------------------------------------------------
#[test]
fn fresnel_transmission_normal_incidence_m11_equals_m33() {
    let n1 = 1.0f32;
    let n2 = 2.4178f32;
    let cos_i = 1.0f32;
    let cos_t = 1.0f32;

    // Standard Fresnel amplitude transmission coefficients.
    let t_s = (2.0 * n1 * cos_i) / n2.mul_add(cos_t, n1 * cos_i);
    let t_p = (2.0 * n1 * cos_i) / n1.mul_add(cos_t, n2 * cos_i);

    let m = MuellerMatrix::fresnel_transmission(n1, n2, cos_i, cos_t, t_s, t_p);

    // glam::Mat4 is column-major and MuellerMatrix::fresnel_transmission is built via
    // Mat4::from_cols_array(&[a, b, 0, 0,  b, a, 0, 0,  0, 0, c, 0,  0, 0, 0, c]).
    // Column 0 is [a, b, 0, 0] and column 2 is [0, 0, c, 0], so:
    //   m11 (row0, col0) = m.x_axis.x
    //   m33 (row2, col2) = m.z_axis.z
    let m11 = m.x_axis.x;
    let m33 = m.z_axis.z;

    // Reference value for this index pair: the normal-incidence transmittance
    // 4 * n1 * n2 / (n1 + n2)^2 = 9.6712 / 11.6814 = 0.8279. The bound of 1e-3 is far
    // above the f32 arithmetic error.
    assert!(
        (m11 - 0.8279).abs() < 1e-3,
        "expected m11 ~= 0.8279, got {m11}"
    );

    assert!(
        (m11 - m33).abs() < 1e-5,
        "at normal incidence m11 and m33 must agree (no polarization effect): m11={m11}, m33={m33}"
    );

    // Guard against an extra sqrt() on m33, which would give about 0.9099.
    assert!(
        (m33 - 0.9099).abs() > 0.01,
        "m33 looks like the old, buggy sqrt() value: {m33}"
    );
}

// ---------------------------------------------------------------------------
// At oblique incidence the reflection and transmission Mueller matrices of one dielectric
// interface must conserve flux, per polarization: R_s + T_s = 1 and R_p + T_p = 1.
// ---------------------------------------------------------------------------
/// The Fresnel amplitude coefficients of one dielectric interface at `angle_rad` incidence:
/// `(cos_i, cos_t, r_s, r_p, t_s, t_p)`. Requires an angle below the critical angle.
fn amplitudes(n1: f32, n2: f32, angle_rad: f32) -> (f32, f32, f32, f32, f32, f32) {
    let (sin_i, cos_i) = angle_rad.sin_cos();
    let sin_t = (n1 / n2) * sin_i;
    let cos_t = sin_t.mul_add(-sin_t, 1.0).sqrt();
    let r_s = n2.mul_add(-cos_t, n1 * cos_i) / n2.mul_add(cos_t, n1 * cos_i);
    let r_p = n1.mul_add(-cos_t, n2 * cos_i) / n1.mul_add(cos_t, n2 * cos_i);
    let t_s = (2.0 * n1 * cos_i) / n2.mul_add(cos_t, n1 * cos_i);
    let t_p = (2.0 * n1 * cos_i) / n1.mul_add(cos_t, n2 * cos_i);
    (cos_i, cos_t, r_s, r_p, t_s, t_p)
}

#[test]
fn fresnel_reflection_plus_transmission_conserves_flux_at_oblique_incidence() {
    // External incidence at four angles, plus an exiting case (glass to air, below the 24.4 deg
    // critical angle).
    let n_glass = 2.4178f32;
    let cases = [
        (1.0f32, n_glass, 20.0f32),
        (1.0, n_glass, 50.0),
        (1.0, n_glass, 70.0),
        (1.0, n_glass, 85.0),
        (n_glass, 1.0, 20.0),
    ];
    for (n1, n2, angle_deg) in cases {
        let (cos_i, cos_t, r_s, r_p, t_s, t_p) = amplitudes(n1, n2, angle_deg.to_radians());

        let refl = MuellerMatrix::fresnel_reflection(r_s, r_p);
        let trans = MuellerMatrix::fresnel_transmission(n1, n2, cos_i, cos_t, t_s, t_p);

        // Column 0 of each is [a, b, 0, 0] with a = (s + p) / 2 and b = (s - p) / 2, so
        // a + b is the s power and a - b the p power.
        let s_total = (refl.x_axis.x + refl.x_axis.y) + (trans.x_axis.x + trans.x_axis.y);
        let p_total = (refl.x_axis.x - refl.x_axis.y) + (trans.x_axis.x - trans.x_axis.y);
        assert!(
            (s_total - 1.0).abs() < 1e-4,
            "{n1} -> {n2} at {angle_deg} deg: R_s + T_s = {s_total}, want 1"
        );
        assert!(
            (p_total - 1.0).abs() < 1e-4,
            "{n1} -> {n2} at {angle_deg} deg: R_p + T_p = {p_total}, want 1"
        );
        // Unpolarized flux, the (0,0) elements.
        let total = refl.x_axis.x + trans.x_axis.x;
        assert!(
            (total - 1.0).abs() < 1e-4,
            "{n1} -> {n2} at {angle_deg} deg: R + T = {total}, want 1"
        );
    }
}

// ---------------------------------------------------------------------------
// The off-diagonal b and the third/fourth-diagonal c are pinned individually: a flipped b still
// conserves flux, because both a + b and a - b sum to one with their partner.
// ---------------------------------------------------------------------------
#[test]
fn fresnel_mueller_b_and_c_elements_carry_the_documented_signs_and_values() {
    let (n1, n2) = (1.0f32, 2.4178f32);
    let (cos_i, cos_t, r_s, r_p, t_s, t_p) = amplitudes(n1, n2, 50.0f32.to_radians());
    let refl = MuellerMatrix::fresnel_reflection(r_s, r_p);
    let trans = MuellerMatrix::fresnel_transmission(n1, n2, cos_i, cos_t, t_s, t_p);
    let f = (n2 * cos_t) / (n1 * cos_i);
    let tol = 1e-6;

    // Reflection: below Brewster r_s^2 > r_p^2, so b is positive.
    let b_refl = 0.5 * r_p.mul_add(-r_p, r_s * r_s);
    assert!(
        (refl.x_axis.y - b_refl).abs() < tol,
        "reflection b = {}, want {b_refl}",
        refl.x_axis.y
    );
    assert!(refl.x_axis.y > 0.0, "reflection b = {}", refl.x_axis.y);
    assert!(
        r_s.mul_add(-r_p, refl.z_axis.z).abs() < tol,
        "reflection c (2,2) = {}, want {}",
        refl.z_axis.z,
        r_s * r_p
    );
    assert!(
        r_s.mul_add(-r_p, refl.w_axis.w).abs() < tol,
        "reflection c (3,3) = {}, want {}",
        refl.w_axis.w,
        r_s * r_p
    );

    // Transmission: t_s^2 < t_p^2, so b is negative.
    let b_trans = 0.5 * t_p.mul_add(-t_p, t_s * t_s) * f;
    assert!(
        (trans.x_axis.y - b_trans).abs() < tol,
        "transmission b = {}, want {b_trans}",
        trans.x_axis.y
    );
    assert!(trans.x_axis.y < 0.0, "transmission b = {}", trans.x_axis.y);
    assert!(
        (t_s * t_p).mul_add(-f, trans.z_axis.z).abs() < tol,
        "transmission c (2,2) = {}, want {}",
        trans.z_axis.z,
        t_s * t_p * f
    );
    assert!(
        (t_s * t_p).mul_add(-f, trans.w_axis.w).abs() < tol,
        "transmission c (3,3) = {}, want {}",
        trans.w_axis.w,
        t_s * t_p * f
    );
}

/// At Brewster's angle `r_p` vanishes: the reflected light is purely s-polarized, so `a == b`
/// and the cross term `c = r_s * r_p` is zero.
#[test]
fn fresnel_reflection_at_brewster_is_purely_s_polarized() {
    let (n1, n2) = (1.0f32, 2.4178f32);
    let brewster = (n2 / n1).atan();
    let (_, _, r_s, r_p, _, _) = amplitudes(n1, n2, brewster);
    assert!(r_p.abs() < 1e-5, "r_p at Brewster = {r_p}");
    let refl = MuellerMatrix::fresnel_reflection(r_s, r_p);
    assert!(refl.z_axis.z.abs() < 1e-5, "c = {}", refl.z_axis.z);
    assert!(
        (refl.x_axis.x - refl.x_axis.y).abs() < 1e-5,
        "a = {}, b = {}",
        refl.x_axis.x,
        refl.x_axis.y
    );
}
