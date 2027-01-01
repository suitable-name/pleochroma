//! `optics::birefringence::BiaxialIndicatrix` GPU port -- the genuinely biaxial
//! (three-distinct-principal-index) generalization of the uniaxial machinery
//! `eigenmodes_uniaxial` checks. Every case bank here is compared against the REAL CPU
//! `BiaxialIndicatrix` methods, built via `BiaxialIndicatrix::from_gamma_axis` (the gamma-only
//! completion) or `BiaxialIndicatrix::from_oriented_frame` (the turned alpha frames), never a
//! hand-written parallel reimplementation -- see `shaders/transport_physics.wgsl`'s own
//! biaxial section for the WGSL port these exercise.
//!
//! Split into one file per case bank: [`wave_indices`], [`eigen_polarization`],
//! [`mode_poynting`], [`resolve_entry_mode`], [`assigned_mode_alpha`]
//! (the assigned-mode absorption branch), [`uniaxial_absorption`] (a biaxial stone without a beta
//! band set, through the megakernel's own hoist), and [`curves`] (the per-wavelength principal
//! indices of a material with per-axis curves). This file keeps only the fixtures every
//! bank shares: [`biaxial_test_indicatrices`] and the
//! [`biaxial_test_directions_in_frame`] direction sweep.

use glam::Vec3;

use crate::optics::{
    birefringence::{BiaxialIndicatrix, alpha_axis_from_turn},
    materials::GemMaterial,
};

mod assigned_mode_alpha;
mod curves;
mod eigen_polarization;
mod mode_poynting;
#[cfg(test)]
mod required_cases;
mod resolve_entry_mode;
mod uniaxial_absorption;
mod wave_indices;

pub use assigned_mode_alpha::{AssignedModeAlphaBiaxialCase, run_assigned_mode_alpha_biaxial};
pub use curves::{BiaxialCurvesCase, run_biaxial_curves};
pub use eigen_polarization::{BiaxialEigenPolarizationCase, run_biaxial_eigen_polarization};
pub use mode_poynting::{BiaxialModePoyntingCase, run_biaxial_mode_poynting};
pub use resolve_entry_mode::{BiaxialResolveEntryModeCase, run_biaxial_resolve_entry_mode};
pub use uniaxial_absorption::{UniaxialAbsorptionBiaxialCase, run_uniaxial_absorption_biaxial};
pub use wave_indices::{BiaxialWaveIndicesCase, run_biaxial_wave_indices};

/// The three principal indices and gamma axis of every real biaxial built-in (Alexandrite,
/// Topaz, Tanzanite) at the D line, plus one synthetic, deliberately off-axis case.
///
/// # Panics
///
/// Panics if any of "Alexandrite"/"Topaz"/"Tanzanite" is ever removed from
/// `GemMaterial::all_materials()`, or if `biaxial_indicatrix` ever returns `None` for
/// one of them (it always returns `Some` for a material with `biaxial_delta_beta_alpha
/// = Some(_)`, which all three built-ins have) -- both would be a change to this
/// crate's own material catalogue this self-test scaffolding needs to know about, not a
/// condition worth handling gracefully.
fn biaxial_test_indicatrices() -> Vec<(&'static str, f32, f32, f32, Vec3)> {
    const D_LINE_NM: f32 = 589.3;
    let materials = GemMaterial::all_materials();
    let mut out = Vec::new();
    for name in ["Alexandrite", "Topaz", "Tanzanite"] {
        let material = materials
            .iter()
            .find(|m| m.name == name)
            .unwrap_or_else(|| panic!("\"{name}\" must be a built-in biaxial material"));
        let ind = material
            .biaxial_indicatrix(D_LINE_NM)
            .unwrap_or_else(|| panic!("\"{name}\" must expose a BiaxialIndicatrix"));
        out.push((name, ind.n_alpha, ind.n_beta, ind.n_gamma, ind.axes.z_axis));
    }
    out.push((
        "synthetic",
        1.60,
        1.65,
        1.75,
        Vec3::new(0.35, 0.82, -0.45).normalize(),
    ));
    out.push(("cancelled row cross", 1.5, 1.6, 1.7, Vec3::X));
    out.push(("repeated alpha and beta", 1.5, 1.5, 1.7, Vec3::Z));
    out
}

/// A representative spread of wave-normal directions -- axis-aligned, oblique, and
/// exactly along the gamma axis (the degenerate direction where two roots' local
/// components can coincide) -- shared by every case bank below.
fn biaxial_test_directions_unfiltered(gamma_axis: Vec3) -> Vec<Vec3> {
    vec![
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        gamma_axis,
        Vec3::new(0.2, 0.9, 0.1).normalize(),
        Vec3::new(-0.5, 0.3, 0.8).normalize(),
        Vec3::new(0.7, -0.6, 0.2).normalize(),
        Vec3::new(0.1, 0.1, 0.99).normalize(),
        Vec3::new(-0.9, -0.3, 0.2).normalize(),
    ]
}

fn biaxial_test_directions(n_alpha: f32, n_beta: f32, n_gamma: f32, gamma_axis: Vec3) -> Vec<Vec3> {
    biaxial_test_directions_in_frame((n_alpha, n_beta, n_gamma), gamma_axis, None)
}

/// The crystal frames every bank evaluates: the gamma-only completion (`None`), then
/// the alpha direction turned about gamma by 90 and by 37 degrees (the full frame of
/// `GemMaterial::alpha_axis`), which moves the optic axes and exercises `biaxial_axes` with
/// its flag set.
fn biaxial_test_frames(gamma_axis: Vec3) -> [Option<Vec3>; 3] {
    [
        None,
        Some(alpha_axis_from_turn(gamma_axis, 90.0)),
        Some(alpha_axis_from_turn(gamma_axis, 37.0)),
    ]
}

/// The `.xyzw` of the shaders' `a_axis_and_flag` for `alpha_axis`: the direction and `1.0`, or
/// all zero for the gamma-only completion.
fn alpha_axis_flag(alpha_axis: Option<Vec3>) -> [f32; 4] {
    alpha_axis.map_or([0.0; 4], |a| [a.x, a.y, a.z, 1.0])
}

/// The CPU indicatrix of a case: the framed constructor when `a_axis_and_flag.w` is set, else the
/// gamma-only completion, as the shaders' `biaxial_axes` does.
fn case_indicatrix(
    (n_alpha, n_beta, n_gamma): (f32, f32, f32),
    gamma_axis: [f32; 3],
    a_axis_and_flag: [f32; 4],
) -> BiaxialIndicatrix {
    let alpha_axis = (a_axis_and_flag[3] > 0.5)
        .then(|| Vec3::new(a_axis_and_flag[0], a_axis_and_flag[1], a_axis_and_flag[2]));
    BiaxialIndicatrix::from_oriented_frame(
        n_alpha,
        n_beta,
        n_gamma,
        Vec3::from_array(gamma_axis),
        alpha_axis,
    )
}

/// Directions in this principal frame, including both optic axes and the
/// principal-plane ray that cancels a row-cross construction.
fn biaxial_test_directions_in_frame(
    (n_alpha, n_beta, n_gamma): (f32, f32, f32),
    gamma_axis: Vec3,
    alpha_axis: Option<Vec3>,
) -> Vec<Vec3> {
    let ind =
        BiaxialIndicatrix::from_oriented_frame(n_alpha, n_beta, n_gamma, gamma_axis, alpha_axis);
    let mut dirs = biaxial_test_directions_unfiltered(gamma_axis);
    dirs.push((ind.axes.x_axis - ind.axes.y_axis).normalize());
    let [a, b, g] = [n_alpha, n_beta, n_gamma].map(|n| f64::from(n).powi(-2));
    if a > g {
        let along_alpha = ((a - b) / (a - g)).sqrt();
        let along_gamma = ((b - g) / (a - g)).sqrt();
        for sign in [-1.0, 1.0] {
            let k = ind.axes.x_axis.as_dvec3() * (sign * along_alpha)
                + ind.axes.z_axis.as_dvec3() * along_gamma;
            dirs.push(k.as_vec3().normalize());
        }
    }
    dirs
}
