//! Independent Maxwell residuals and polarization projectors at repeated roots.

use crate::optics::birefringence::{AbsorptionTensor3, BiaxialIndicatrix};
use glam::{DMat3, DVec3, Mat3, Vec3};

fn outer(v: DVec3) -> DMat3 {
    DMat3::from_cols(v * v.x, v * v.y, v * v.z)
}

fn max_matrix(m: DMat3) -> f64 {
    m.to_cols_array()
        .into_iter()
        .map(f64::abs)
        .fold(0.0, f64::max)
}

fn optical_tensor(ind: &BiaxialIndicatrix) -> DMat3 {
    let a = ind.axes.x_axis.as_dvec3();
    let b = ind.axes.y_axis.as_dvec3();
    let g = ind.axes.z_axis.as_dvec3();
    outer(a) * f64::from(ind.n_alpha).powi(-2)
        + outer(b) * f64::from(ind.n_beta).powi(-2)
        + outer(g) * f64::from(ind.n_gamma).powi(-2)
}

fn reference(tensor: DMat3, k: DVec3) -> (f64, f64, DMat3) {
    let projection = DMat3::IDENTITY - outer(k);
    let restricted = projection * tensor * projection;
    let trace = restricted.x_axis.x + restricted.y_axis.y + restricted.z_axis.z;
    // Use a wider independent transverse frame to evaluate the root split,
    // avoiding a nearly cancelling trace/discriminant calculation.
    let axis = if k.z.abs() < 0.8 { DVec3::Z } else { DVec3::X };
    let t = k.cross(axis).normalize();
    let s = k.cross(t);
    let gap = (t.dot(tensor * t) - s.dot(tensor * s)).hypot(2.0 * t.dot(tensor * s));
    (
        f64::midpoint(trace, -gap),
        f64::midpoint(trace, gap),
        restricted,
    )
}

fn assert_pair(ind: &BiaxialIndicatrix, wave_normal: Vec3) {
    let wave_dir = wave_normal.as_dvec3().normalize();
    let proj = DMat3::IDENTITY - outer(wave_dir);
    let tensor = optical_tensor(ind);
    let (lo, hi, restricted) = reference(tensor, wave_dir);
    let slow = ind.mode_state(wave_normal, true);
    let fast = ind.mode_state(wave_normal, false);
    let (ds, df) = (slow.d_hat.as_dvec3(), fast.d_hat.as_dvec3());
    assert!(max_matrix(outer(ds) + outer(df) - proj) < 2e-6);
    if hi - lo > 1e-5 {
        let expected = (proj * hi - restricted) * (hi - lo).recip();
        assert!(max_matrix(outer(ds) - expected) < 2e-5);
    }
    for (mode, root) in [(slow, lo), (fast, hi)] {
        let disp = mode.d_hat.as_dvec3();
        assert!(disp.dot(wave_dir).abs() < 2e-6);
        assert!((disp.length() - 1.0).abs() < 2e-6);
        let inv_sq = f64::from(mode.index).powi(-2);
        assert!((inv_sq - root).abs() < 4e-7);
        assert!((proj * (tensor * disp) - disp * root).length() < 6e-7);
        let field = (tensor * disp).normalize();
        let energy = field.cross(wave_dir.cross(field)).normalize();
        assert!((mode.poynting.as_dvec3() - energy).length() < 2e-6);
    }
}

#[test]
fn biaxial_modes_survive_zero_row_crosses_and_principal_permutations() {
    let source_axes = [Vec3::Y, Vec3::Z, Vec3::X];
    let original_indices = [1.5f32, 1.6, 1.7];
    let direction = (Vec3::Y - Vec3::Z).normalize();
    // The projector pair a repeated-root fallback would return for every direction.
    let old_repeated = outer(DVec3::X) * 2.0;
    let gap_ab = f64::from(original_indices[0]).powi(-2) - f64::from(original_indices[1]).powi(-2);
    let gap_bg = f64::from(original_indices[1]).powi(-2) - f64::from(original_indices[2]).powi(-2);
    let optic = (source_axes[0].as_dvec3() * (gap_ab / (gap_ab + gap_bg)).sqrt()
        + source_axes[2].as_dvec3() * (gap_bg / (gap_ab + gap_bg)).sqrt())
    .as_vec3();
    for perm in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let [n_a, n_b, n_g] = perm.map(|i| original_indices[i]);
        for sign in [1.0, -1.0] {
            let [col_x, col_y, col_z] = perm.map(|i| source_axes[i] * sign);
            let ind = BiaxialIndicatrix::new(n_a, n_b, n_g, Mat3::from_cols(col_x, col_y, col_z));
            for k in [direction, Vec3::X, Vec3::Y, Vec3::Z, optic, -optic] {
                assert_pair(&ind, k);
            }
            // The production modes at a distinct-root direction are not the
            // repeated-root pair (a comparison of that matrix with itself proves nothing).
            let pair = outer(ind.mode_state(direction, true).d_hat.as_dvec3())
                + outer(ind.mode_state(direction, false).d_hat.as_dvec3());
            assert!(
                max_matrix(pair - old_repeated) > 0.5,
                "perm {perm:?}, sign {sign}"
            );
            // The repeated-root basis follows the physical middle index, even
            // when that principal axis occupies a different matrix column.
            let (slow, fast) = ind.eigen_polarizations(optic);
            assert!(slow.dot(Vec3::Z).abs() > 1.0 - 2e-6);
            assert!(fast.dot(Vec3::Z).abs() < 2e-6);
        }
    }
}

#[test]
fn repeated_principal_index_preserves_both_absorption_axes() {
    let ind = BiaxialIndicatrix::new(1.5, 1.5, 1.7, Mat3::IDENTITY);
    let tensor = AbsorptionTensor3::biaxial(0.2, 3.0, 8.0, Vec3::Z);
    let swapped =
        BiaxialIndicatrix::new(1.5, 1.5, 1.7, Mat3::from_cols(Vec3::Y, -Vec3::X, Vec3::Z));
    for indicatrix in [ind, swapped] {
        assert_pair(&indicatrix, Vec3::Z);
        let (slow, fast) = indicatrix.eigen_polarizations(Vec3::Z);
        let alpha = tensor.quadratic_form(slow);
        let beta = tensor.quadratic_form(fast);
        let a = tensor.quadratic_form(tensor.axes.x_axis);
        let b = tensor.quadratic_form(tensor.axes.y_axis);
        let reference = f32::midpoint((-a).exp(), (-b).exp());
        assert!((f32::midpoint((-alpha).exp(), (-beta).exp()) - reference).abs() < 2e-6);
        assert!(((-a).exp() - reference).abs() > 0.3); // duplicated-mode fault
    }
    let near = BiaxialIndicatrix::new(1.5, 1.500_01, 1.7, Mat3::IDENTITY);
    let (slow, fast) = near.wave_indices(Vec3::Z);
    assert!(slow - fast > 8e-6);
    assert_pair(&near, Vec3::Z);
}
