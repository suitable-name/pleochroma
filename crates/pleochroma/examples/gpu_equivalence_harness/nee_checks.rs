//! Next-event estimation checks: the balance heuristic, `Dist1D`
//! bucket lookup, `Dist2D` sampling/pdf, NEE through a frosted exterior facet, NEE
//! HG-scatter sampling, and the scattering/frosted furnace-anchor NEE-equality
//! checks.

use pleochroma::renderer::gpu::{
    GpuContext, estimator_check, self_check_error::SelfCheck, transport_check,
};

use crate::{
    common::{
        furnace_has_samples, report_furnace_components, report_image_comparison_material,
        report_transport_ulp_check,
    },
    summary::Recorder,
};

fn report_furnace_nee_equality_scattering(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!("[Furnace, NEE scattering] furnace anchor (HdrMap NEE + MIS on scattering medium) ... ");
    let result = estimator_check::run_furnace_nee_equality_scattering(ctx)?;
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
    report_furnace_components(rec, "NEE scattering", &result, passed);
    Ok(passed)
}

fn report_furnace_nee_equality_frosted(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!("[Furnace, NEE frosted] furnace anchor (HdrMap NEE + MIS on frosted girdle) ... ");
    let result = estimator_check::run_furnace_nee_equality_frosted(ctx)?;
    let passed = result.passed_frosted_girdle() && furnace_has_samples(&result);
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
    report_furnace_components(rec, "NEE frosted", &result, passed);
    Ok(passed)
}

/// The lossless-scattering furnace at the default bounce cap: both sides run NEE, so the two means
/// agree though both read low against the target. Judged by the CPU-vs-GPU gate alone.
fn report_furnace_scattering_same_estimator(
    rec: &mut Recorder,
    ctx: &GpuContext,
) -> SelfCheck<bool> {
    print!("[Furnace, cap 12 NEE scattering] same estimator on both sides at the default cap ... ");
    let result = estimator_check::run_furnace_scattering_same_estimator_at_the_default_cap(ctx)?;
    let passed = result.passed_same_estimator() && furnace_has_samples(&result);
    println!("{}", if passed { "PASS" } else { "FAIL" });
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
    report_furnace_components(
        rec,
        "NEE scattering, same estimator at cap 12",
        &result,
        passed,
    );
    Ok(passed)
}

/// Next-event estimation (NEE) with multiple importance sampling (MIS, balance heuristic)
/// and 1D/2D environment map distribution importance sampling.
pub fn run_frosted_nee_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    println!();
    println!("== Next-event estimation (NEE) & MIS for HDR environment maps ==");
    let balance_heuristic_passed = report_transport_ulp_check(
        rec,
        "balance_heuristic",
        &transport_check::run_balance_heuristic(ctx)?,
    );
    let dist1d_find_bucket_passed = report_transport_ulp_check(
        rec,
        "dist1d_find_bucket",
        &transport_check::run_dist1d_find_bucket(ctx)?,
    );
    let dist2d_sample_plain = report_transport_ulp_check(
        rec,
        "dist2d_sample",
        &transport_check::run_dist2d_sample(ctx)?,
    );
    let dist2d_sample_zero_width = report_transport_ulp_check(
        rec,
        "dist2d_sample (hdr width 0)",
        &transport_check::run_dist2d_sample_zero_width(ctx)?,
    );
    let dist2d_sample_zero_height = report_transport_ulp_check(
        rec,
        "dist2d_sample (hdr height 0)",
        &transport_check::run_dist2d_sample_zero_height(ctx)?,
    );
    let dist2d_sample_passed =
        dist2d_sample_plain && dist2d_sample_zero_width && dist2d_sample_zero_height;
    let dist2d_pdf_passed =
        report_transport_ulp_check(rec, "dist2d_pdf", &transport_check::run_dist2d_pdf(ctx)?);
    let nee_hg_passed = report_transport_ulp_check(
        rec,
        "nee_hg_scatter",
        &transport_check::run_nee_hg_scatter(ctx)?,
    );
    let nee_ground_passed =
        report_transport_ulp_check(rec, "nee_ground", &transport_check::run_nee_ground(ctx)?);
    let furnace_nee_scattering_passed = report_furnace_nee_equality_scattering(rec, ctx)?;
    let furnace_nee_frosted_passed = report_furnace_nee_equality_frosted(rec, ctx)?;
    let furnace_same_estimator_passed = report_furnace_scattering_same_estimator(rec, ctx)?;
    let image_comparison_hdr_nee_passed = report_image_comparison_material(
        rec,
        "Ruby, scattering, HDR NEE",
        &estimator_check::run_image_comparison_hdr_nee(ctx)?,
    );

    Ok(balance_heuristic_passed
        && dist1d_find_bucket_passed
        && dist2d_sample_passed
        && dist2d_pdf_passed
        && nee_hg_passed
        && nee_ground_passed
        && furnace_nee_scattering_passed
        && furnace_nee_frosted_passed
        && furnace_same_estimator_passed
        && image_comparison_hdr_nee_passed)
}
