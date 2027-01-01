//! Phase 4 (biaxial birefringence) checks: `BiaxialIndicatrix::{wave_indices,
//! eigen_polarizations, mode_poynting_dir, resolve_entry_mode}` ULP budgets, the biaxial
//! assigned-mode absorption ULP budget, the uniaxial absorption tensor on a biaxial stone, and
//! Tier 3 statistical image comparison on Alexandrite, Topaz and Tanzanite.

use pleochroma::renderer::gpu::{
    GpuContext, estimator_check, self_check_error::SelfCheck, transport_check,
};

use crate::{
    common::{report_image_comparison_material, report_transport_ulp_check},
    summary::Recorder,
};

// ---------------------------------------------------------------------------------
// Biaxial birefringence.
// ---------------------------------------------------------------------------------

/// Genuinely biaxial birefringence checks. Pulled out of `main` for the same
/// function-length reason as [`run_phase2_checks`]/[`run_phase3_checks`] -- returns
/// whether every check here passed.
///
/// Whether a real render uses this port is decided by
/// [`pleochroma::optics::materials::GemMaterial::gpu_supported`], not by these checks; see
/// its doc comment.
pub fn run_phase4_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    println!();
    println!("== Phase 4: biaxial birefringence (live path -- gpu_supported() is true) ==");
    let wave_indices_passed = report_transport_ulp_check(
        rec,
        "BiaxialIndicatrix::wave_indices",
        &transport_check::run_biaxial_wave_indices(ctx)?,
    );
    let curves_passed = report_transport_ulp_check(
        rec,
        "GemMaterial::biaxial_indicatrix (per-axis curves)",
        &transport_check::run_biaxial_curves(ctx)?,
    );
    let eigen_polarization_passed = report_transport_ulp_check(
        rec,
        "BiaxialIndicatrix::eigen_polarizations",
        &transport_check::run_biaxial_eigen_polarization(ctx)?,
    );
    let mode_poynting_passed = report_transport_ulp_check(
        rec,
        "BiaxialIndicatrix::mode_poynting_dir",
        &transport_check::run_biaxial_mode_poynting(ctx)?,
    );
    let resolve_entry_mode_passed = report_transport_ulp_check(
        rec,
        "BiaxialIndicatrix::resolve_entry_mode",
        &transport_check::run_biaxial_resolve_entry_mode(ctx)?,
    );
    // Assigned-mode absorption, biaxial branch: the interior path's anisotropic branch uses
    // it. See `transport_check::eigenmodes_biaxial::run_assigned_mode_alpha_biaxial`.
    let assigned_mode_alpha_biaxial_passed = report_transport_ulp_check(
        rec,
        "assigned_mode_alpha (biaxial, P1)",
        &transport_check::run_assigned_mode_alpha_biaxial(ctx)?,
    );
    // Uniaxial absorption tensor on a biaxial host: the biaxial mode field against the tensor of
    // each channel. See `transport_check::eigenmodes_biaxial::run_uniaxial_absorption_biaxial`.
    let uniaxial_absorption_biaxial_passed = report_transport_ulp_check(
        rec,
        "assigned_mode_alpha (uniaxial tensor, biaxial host)",
        &transport_check::run_uniaxial_absorption_biaxial(ctx)?,
    );
    let alexandrite_image_comparison_passed = report_image_comparison_material(
        rec,
        "Alexandrite, biaxial trichroic",
        &estimator_check::run_image_comparison_alexandrite(ctx)?,
    );
    let topaz_image_comparison_passed = report_image_comparison_material(
        rec,
        "Topaz, biaxial two-band absorption",
        &estimator_check::run_image_comparison_topaz(ctx)?,
    );
    let tanzanite_image_comparison_passed = report_image_comparison_material(
        rec,
        "Tanzanite, biaxial trichroic",
        &estimator_check::run_image_comparison_tanzanite(ctx)?,
    );

    Ok(wave_indices_passed
        && curves_passed
        && eigen_polarization_passed
        && mode_poynting_passed
        && resolve_entry_mode_passed
        && assigned_mode_alpha_biaxial_passed
        && uniaxial_absorption_biaxial_passed
        && alexandrite_image_comparison_passed
        && topaz_image_comparison_passed
        && tanzanite_image_comparison_passed)
}
