//! Phase 2 (isotropic spectral estimator transport physics): struct-layout echoes,
//! the furnace anchor tying every ported function together against analytically
//! computable truth, statistical image comparison, and spectral-space debug
//! self-consistency.

use pleochroma::renderer::{
    buffers::GpuTransportParams,
    gpu::{
        GpuContext, estimator_check, layout_check, self_check_error::SelfCheck, transport_check,
    },
};

use crate::{
    common::{
        LayoutCheckFn, furnace_has_samples, report_furnace_components,
        report_image_comparison_material, report_transport_ulp_check,
    },
    summary::{Recorder, record_check},
};

// ---------------------------------------------------------------------------------
// Transport physics.
// ---------------------------------------------------------------------------------

/// Tier 1: the struct-layout GPU echo test for `GpuTransportParams`.
fn report_transport_params_layout_check(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!(
        "[Tier 1] Phase 2 struct-layout echo test (GpuTransportParams, {} bytes) ... ",
        std::mem::size_of::<GpuTransportParams>()
    );
    let result = layout_check::run_transport_params(ctx)?;
    let recorded = record_check(
        rec,
        "layout echo: GpuTransportParams",
        result.output_bytes.len(),
        result.passed(),
    );
    if recorded {
        println!("PASS");
        return Ok(true);
    }
    println!(
        "FAIL ({} byte(s) mismatched, showing up to 32)",
        result.mismatches.len()
    );
    for m in &result.mismatches {
        println!(
            "  byte offset {:>3}: expected 0x{:02x}, got 0x{:02x}",
            m.offset, m.expected, m.actual
        );
    }
    Ok(false)
}

/// Byte-exact struct-layout echo tests for four 16-byte scalar structs
/// (`GpuReduceParams`, `GpuWavefrontParams`, `GpuHdrEnvDims`, `GpuDistDims`); see
/// [`layout_check::run_reduce_params`]. Returns whether all four passed.
fn report_phase2_layout_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    let checks: [(&str, LayoutCheckFn); 4] = [
        ("GpuReduceParams, 16 bytes", layout_check::run_reduce_params),
        (
            "GpuWavefrontParams, 16 bytes",
            layout_check::run_wavefront_params,
        ),
        ("GpuHdrEnvDims, 16 bytes", layout_check::run_hdr_env_dims),
        ("GpuDistDims, 16 bytes", layout_check::run_dist_dims),
    ];
    let mut all_passed = true;
    for (label, check_fn) in checks {
        print!("[Tier 1] Phase 2 struct-layout echo test ({label}) ... ");
        let result = check_fn(ctx)?;
        let recorded = record_check(
            rec,
            &format!("layout echo: {label}"),
            result.output_bytes.len(),
            result.passed(),
        );
        if recorded {
            println!("PASS");
        } else {
            all_passed = false;
            println!(
                "FAIL ({} byte(s) mismatched, showing up to 32)",
                result.mismatches.len()
            );
            for m in &result.mismatches {
                println!(
                    "  byte offset {:>3}: expected 0x{:02x}, got 0x{:02x}",
                    m.offset, m.expected, m.actual
                );
            }
        }
    }
    Ok(all_passed)
}

/// The energy-conservation furnace anchor (real gem geometry, colorless
/// non-dispersive material, uniform environment) -- see [`estimator_check::run_furnace`]'s
/// doc comment.
fn report_furnace_anchor_v2(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!("[Furnace v2] Phase 2 furnace anchor (real gem geometry, Fresnel/TIR/RR/MIS) ... ");
    let result = estimator_check::run_furnace(ctx)?;
    let passed = result.passed() && furnace_has_samples(&result);
    println!("{}", if passed { "PASS" } else { "FAIL" });
    println!(
        "  analytic target XYZ = {:?}",
        (
            result.analytic_target.x,
            result.analytic_target.y,
            result.analytic_target.z
        )
    );
    println!(
        "  CPU mean XYZ = {:?} ({} samples, relative error {:.6})",
        (result.cpu_mean.x, result.cpu_mean.y, result.cpu_mean.z),
        result.total_cpu_samples,
        result.cpu_relative_error
    );
    println!(
        "  GPU mean XYZ = {:?} ({} samples, relative error {:.6})",
        (result.gpu_mean.x, result.gpu_mean.y, result.gpu_mean.z),
        result.total_gpu_samples,
        result.gpu_relative_error
    );
    println!(
        "  CPU-vs-GPU pooled z-score (X,Y,Z) = ({:.3}, {:.3}, {:.3})",
        result.cpu_gpu_z[0], result.cpu_gpu_z[1], result.cpu_gpu_z[2]
    );
    report_furnace_components(rec, "furnace anchor v2", &result, passed);
    Ok(passed)
}

/// Determinism: two `transport_main` dispatches against identical input.
fn report_transport_determinism(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!("[Determinism] Phase 2 transport_main, two runs ... ");
    let result = estimator_check::run_determinism(ctx)?;
    let recorded = record_check(
        rec,
        "transport_main determinism, two runs",
        result.total_values,
        result.passed(),
    );
    if recorded {
        println!(
            "PASS (two runs byte-identical across {} XYZ float values)",
            result.total_values
        );
        return Ok(true);
    }
    println!(
        "FAIL ({} of {} float values differed between runs)",
        result.mismatches, result.total_values
    );
    Ok(false)
}

/// Tier 3: statistical image equivalence (Welford per-pixel mean/M2, z-score,
/// connected-component clustering) -- see [`estimator_check::run_image_comparison`]'s
/// doc comment.
fn report_image_comparison(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    Ok(report_image_comparison_material(
        rec,
        "Spinel",
        &estimator_check::run_image_comparison(ctx)?,
    ))
}

/// Spectral-space debug self-consistency (GPU per-channel radiance/lambdas/
/// `path_pdf` re-integrated through the REAL CPU `integrate_channels_to_xyz` and
/// compared to the GPU's own final XYZ) -- see
/// [`estimator_check::run_spectral_debug`]'s doc comment for the honest scope limit on
/// what this does and does not prove.
fn report_spectral_debug(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!("[Spectral debug] GPU per-channel radiance re-integration self-consistency ... ");
    let result = estimator_check::run_spectral_debug(ctx)?;
    let recorded = record_check(
        rec,
        "spectral debug re-integration",
        result.total_cases,
        result.passed(),
    );
    if recorded {
        println!("PASS ({} cases)", result.total_cases);
        return Ok(true);
    }
    println!(
        "FAIL (max ULP = {}, {} of {} cases over budget)",
        result.max_self_consistency_ulp, result.over_budget_count, result.total_cases
    );
    Ok(false)
}

/// Isotropic spectral estimator checks (cubic materials only). Returns whether every check
/// passed.
pub fn run_phase2_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    println!();
    println!("== Phase 2: isotropic spectral estimator (cubic materials only) ==");
    let transport_layout_passed = report_transport_params_layout_check(rec, ctx)?;
    let phase2_layout_passed = report_phase2_layout_checks(rec, ctx)?;
    let frame_rotation_passed = report_transport_ulp_check(
        rec,
        "frame_rotation + apply_matrix",
        &transport_check::run_frame_rotation(ctx)?,
    );
    let fresnel_reflection_passed = report_transport_ulp_check(
        rec,
        "fresnel_reflection + apply_matrix",
        &transport_check::run_fresnel_reflection(ctx)?,
    );
    let fresnel_transmission_passed = report_transport_ulp_check(
        rec,
        "fresnel_transmission + apply_matrix",
        &transport_check::run_fresnel_transmission(ctx)?,
    );
    let tir_retardation_passed = report_transport_ulp_check(
        rec,
        "tir_retardation + apply_matrix",
        &transport_check::run_tir_retardation(ctx)?,
    );
    let signed_psi_passed = report_transport_ulp_check(
        rec,
        "signed_frame_rotation_psi",
        &transport_check::run_signed_psi(ctx)?,
    );
    let tir_phase_delta_passed = report_transport_ulp_check(
        rec,
        "tir_phase_delta",
        &transport_check::run_tir_phase_delta(ctx)?,
    );
    let dispersion_passed = report_transport_ulp_check(
        rec,
        "DispersionModel::evaluate",
        &transport_check::run_dispersion(ctx)?,
    );
    // Covers both `BandShape` variants (wavelength- and energy-domain Gaussian absorption
    // bands) in one case bank against the one production struct/kernel --
    // see `transport_check::absorption_pleochroism::build_absorption_cases`'s own doc
    // comment.
    let absorption_passed = report_transport_ulp_check(
        rec,
        "spectral_absorption",
        &transport_check::run_absorption(ctx)?,
    );
    let eigen_polarization_passed = report_transport_ulp_check(
        rec,
        "ordinary/extraordinary_eigen_polarization",
        &transport_check::run_eigen_polarization(ctx)?,
    );
    let isotropic_alpha_passed = report_transport_ulp_check(
        rec,
        "isotropic_channel_alpha",
        &transport_check::run_isotropic_alpha(ctx)?,
    );

    let transport_determinism_passed = report_transport_determinism(rec, ctx)?;
    let furnace_v2_passed = report_furnace_anchor_v2(rec, ctx)?;
    let image_comparison_passed = report_image_comparison(rec, ctx)?;
    let spectral_debug_passed = report_spectral_debug(rec, ctx)?;

    Ok(transport_layout_passed
        && phase2_layout_passed
        && frame_rotation_passed
        && fresnel_reflection_passed
        && fresnel_transmission_passed
        && tir_retardation_passed
        && signed_psi_passed
        && tir_phase_delta_passed
        && dispersion_passed
        && absorption_passed
        && eigen_polarization_passed
        && isotropic_alpha_passed
        && transport_determinism_passed
        && furnace_v2_passed
        && image_comparison_passed
        && spectral_debug_passed)
}
