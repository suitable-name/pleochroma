//! GPU port checks for inclusion/subsurface scattering (homogeneous
//! Henyey-Greenstein phase/sampling) and the `absorption_path_scale` field.

use pleochroma::renderer::gpu::{
    GpuContext, estimator_check, self_check_error::SelfCheck, transport_check,
};

use crate::{
    common::{
        furnace_has_samples, report_furnace_components, report_image_comparison_material,
        report_transport_ulp_check,
    },
    summary::{Recorder, record_check},
};

// ---------------------------------------------------------------------------------
// GPU port: inclusion/subsurface scattering (homogeneous
// Henyey-Greenstein).
// ---------------------------------------------------------------------------------

/// Tier 2: the SAME energy-conservation furnace anchor as
/// [`report_furnace_anchor_v2`], but with a LOSSLESS scattering medium active -- see
/// [`estimator_check::run_furnace_scattering`]'s doc comment. This is the decisive
/// correctness check: scattering must redistribute energy, never create or
/// destroy it, on either engine.
fn report_furnace_scattering(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!(
        "[Furnace, scattering] furnace anchor (lossless Henyey-Greenstein medium, \
         still energy-conserving) ... "
    );
    let result = estimator_check::run_furnace_scattering(ctx)?;
    let passed = result.passed_scattering() && furnace_has_samples(&result);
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
    report_furnace_components(rec, "scattering", &result, passed);
    Ok(passed)
}

/// The Tier 3 image comparisons of the stones with oriented inclusions, which keep the oriented
/// estimator compiled in (`ORIENTED_INCLUSIONS`): a uniaxial and an isotropic stone with the
/// same silk, the zoned and Bragg variants, and the non-uniform HDR map cases.
fn report_oriented_image_comparisons(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    Ok([
        report_image_comparison_material(
            rec,
            "Ruby, Star Silk (uniaxial, oriented inclusions)",
            &estimator_check::run_image_comparison_star_ruby(ctx)?,
        ),
        report_image_comparison_material(
            rec,
            "Diamond, Star Silk (isotropic, oriented inclusions)",
            &estimator_check::run_image_comparison_star_diamond(ctx)?,
        ),
        report_image_comparison_material(
            rec,
            "zoned dichroic rim, Star Silk (uniaxial, zoned oriented estimator)",
            &estimator_check::run_image_comparison_star_zoned_rim(ctx)?,
        ),
        // Under the non-uniform HDR map: the oriented scattering-point NEE, and the phase-MIS
        // partner carried to the escape.
        report_image_comparison_material(
            rec,
            "Ruby, Star Silk (oriented NEE + MIS, HDR map)",
            &estimator_check::run_image_comparison_star_ruby_hdr(ctx)?,
        ),
        report_image_comparison_material(
            rec,
            "Precious Opal (White) (Bragg domains, HDR map)",
            &estimator_check::run_image_comparison_opal_hdr(ctx)?,
        ),
        report_image_comparison_material(
            rec,
            "Labradorite (Bragg lamellae, HDR map)",
            &estimator_check::run_image_comparison_labradorite_hdr(ctx)?,
        ),
        // A zoned host that also holds a Bragg domain structure: the zoned Bragg estimator.
        report_image_comparison_material(
            rec,
            "zoned bicolor opal (zoned host + Bragg domains)",
            &estimator_check::run_image_comparison_zoned_opal(ctx)?,
        ),
        report_image_comparison_material(
            rec,
            "zoned bicolor opal (zoned host + Bragg domains, HDR map)",
            &estimator_check::run_image_comparison_zoned_opal_hdr(ctx)?,
        ),
    ]
    .iter()
    .all(|passed| *passed))
}

/// Every check exercising the Henyey-Greenstein inclusion/subsurface scattering
/// port. Pulled out of `main` for the same function-length reason as
/// [`run_phase2_checks`]/[`run_phase3_checks`].
pub fn run_task1_scattering_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    println!();
    println!("== GPU port: inclusion/subsurface scattering ==");
    let hg_phase_passed = report_transport_ulp_check(
        rec,
        "henyey_greenstein_phase",
        &transport_check::run_hg_phase(ctx)?,
    );
    let hg_sample_passed = report_transport_ulp_check(
        rec,
        "sample_henyey_greenstein_direction",
        &transport_check::run_hg_sample(ctx)?,
    );
    let scatter_passed = report_transport_ulp_check(
        rec,
        "maybe_scatter_or_extinguish",
        &transport_check::run_scatter_or_extinguish(ctx)?,
    );
    let oriented_passed = report_transport_ulp_check(
        rec,
        "oriented scattering (sigma_s, phases, sampler, maybe_scatter_oriented)",
        &transport_check::run_oriented(ctx)?,
    );
    let bragg_passed = report_transport_ulp_check(
        rec,
        "bragg domains (domain map, sigma, delta tracker, mosaic mirror, maybe_scatter_oriented_bragg)",
        &transport_check::run_bragg(ctx)?,
    );
    let surface_passed = [
        report_transport_ulp_check(
            rec,
            "surface GGX lobe (d, lambda, g1, g2, visible density, VNDF sample)",
            &transport_check::run_surface_lobe(ctx)?,
        ),
        report_transport_ulp_check(
            rec,
            "surface TIS (reflection, transmission, halo alpha, Fresnel)",
            &transport_check::run_surface_tis(ctx)?,
        ),
        report_transport_ulp_check(
            rec,
            "surface packed word (decoders, floor, sweep angle, scratch direction)",
            &transport_check::run_surface_word(ctx)?,
        ),
        report_transport_ulp_check(
            rec,
            "surface ground albedo (trilinear table lookup)",
            &transport_check::run_surface_albedo(ctx)?,
        ),
        report_transport_ulp_check(
            rec,
            "surface ground event (VNDF sample, weight, pdf, eval)",
            &transport_check::run_surface_ground(ctx)?,
        ),
    ]
    .iter()
    .all(|passed| *passed);
    let furnace_scattering_passed = report_furnace_scattering(rec, ctx)?;
    let image_comparison_scattering_passed = report_image_comparison_material(
        rec,
        "Ruby, sigma_s=1.5 g=0.3",
        &estimator_check::run_image_comparison_scattering(ctx)?,
    );
    // Covers the scattering block's `is_biaxial` branching; see
    // `estimator_check::run_image_comparison_biaxial_scattering`.
    let image_comparison_biaxial_scattering_passed = report_image_comparison_material(
        rec,
        "Alexandrite, biaxial, sigma_s=1.5 g=0.3",
        &estimator_check::run_image_comparison_biaxial_scattering(ctx)?,
    );
    let image_comparison_oriented_passed = report_oriented_image_comparisons(rec, ctx)?;

    Ok(hg_phase_passed
        && hg_sample_passed
        && scatter_passed
        && oriented_passed
        && bragg_passed
        && surface_passed
        && furnace_scattering_passed
        && image_comparison_scattering_passed
        && image_comparison_biaxial_scattering_passed
        && image_comparison_oriented_passed)
}

/// Checks `GemMaterial::absorption_path_scale`.
///
/// The Tier 2 case bank of `maybe_scatter_or_extinguish` (reported by
/// [`run_task1_scattering_checks`]) and the Tier 1 layout echo (`layout_check::sample_material`)
/// already cover non-1.0 values, so this adds only the Tier 3 image comparison of a chromatically
/// absorbing stone at a non-1.0 scale.
pub fn run_p1_absorption_path_scale_checks(
    rec: &mut Recorder,
    ctx: &GpuContext,
) -> SelfCheck<bool> {
    println!();
    println!("== P1 GPU port: absorption path scale ==");
    Ok(report_image_comparison_material(
        rec,
        "Ruby, absorption_path_scale=3.0",
        &estimator_check::run_image_comparison_absorption_path_scale(ctx)?,
    ))
}

/// Zoned-absorption GPU checks: the zone-table layout echo, then one
/// Tier 3 CPU-vs-GPU image comparison per `ZonedImageCase`.
///
/// Each comparison passes or fails on `ImageComparisonResult::passed` (the same z-score and
/// cluster criteria as every other Tier 3 check); the soft cases are the ones to read before
/// lowering `renderer::buffers::GPU_SOFT_SUBDIV`.
pub fn run_zoning_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    use pleochroma::renderer::gpu::{layout_check, zoned_cases::ZonedImageCase};

    println!();
    println!("== Zoned absorption ==");
    print!("[Tier 1] zone-table struct-layout echo test (GpuZoneTable) ... ");
    let layout = layout_check::run_zone_table(ctx)?;
    let layout_passed = record_check(
        rec,
        "layout echo: GpuZoneTable",
        layout.output_bytes.len(),
        layout.passed(),
    );
    let mut all_passed = layout_passed;
    if layout_passed {
        println!("PASS");
    } else {
        println!(
            "FAIL ({} byte(s) mismatched, showing up to 32)",
            layout.mismatches.len()
        );
        for m in &layout.mismatches {
            println!(
                "  byte offset {:>4}: expected 0x{:02x}, got 0x{:02x}",
                m.offset, m.expected, m.actual
            );
        }
    }
    for case in ZonedImageCase::ALL {
        all_passed &= report_image_comparison_material(
            rec,
            case.label(),
            &estimator_check::run_image_comparison_zoned(ctx, case)?,
        );
    }
    Ok(all_passed)
}
