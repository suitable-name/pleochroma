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
#[test]
fn fresnel_reflection_plus_transmission_conserves_flux_at_oblique_incidence() {
    let n1 = 1.0f32;
    let n2 = 2.4178f32;
    for angle_deg in [20.0f32, 50.0, 70.0, 85.0] {
        let (sin_i, cos_i) = angle_deg.to_radians().sin_cos();
        let sin_t = (n1 / n2) * sin_i;
        let cos_t = sin_t.mul_add(-sin_t, 1.0).sqrt();

        let r_s = n2.mul_add(-cos_t, n1 * cos_i) / n2.mul_add(cos_t, n1 * cos_i);
        let r_p = n1.mul_add(-cos_t, n2 * cos_i) / n1.mul_add(cos_t, n2 * cos_i);
        let t_s = (2.0 * n1 * cos_i) / n2.mul_add(cos_t, n1 * cos_i);
        let t_p = (2.0 * n1 * cos_i) / n1.mul_add(cos_t, n2 * cos_i);

        let refl = MuellerMatrix::fresnel_reflection(r_s, r_p);
        let trans = MuellerMatrix::fresnel_transmission(n1, n2, cos_i, cos_t, t_s, t_p);

        // Column 0 of each is [a, b, 0, 0] with a = (s + p) / 2 and b = (s - p) / 2, so
        // a + b is the s power and a - b the p power.
        let s_total = (refl.x_axis.x + refl.x_axis.y) + (trans.x_axis.x + trans.x_axis.y);
        let p_total = (refl.x_axis.x - refl.x_axis.y) + (trans.x_axis.x - trans.x_axis.y);
        assert!(
            (s_total - 1.0).abs() < 1e-4,
            "{angle_deg} deg: R_s + T_s = {s_total}, want 1"
        );
        assert!(
            (p_total - 1.0).abs() < 1e-4,
            "{angle_deg} deg: R_p + T_p = {p_total}, want 1"
        );
        // Unpolarized flux, the (0,0) elements.
        let total = refl.x_axis.x + trans.x_axis.x;
        assert!(
            (total - 1.0).abs() < 1e-4,
            "{angle_deg} deg: R + T = {total}, want 1"
        );
    }
}
