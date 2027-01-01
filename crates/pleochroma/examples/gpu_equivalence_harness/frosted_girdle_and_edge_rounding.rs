//! GPU port checks for the frosted (bruted) girdle finish and facet edge rounding
//! (shading-normal perturbation).

use pleochroma::renderer::gpu::{
    GpuContext, estimator_check, self_check_error::SelfCheck, shading_normal_check,
};

use crate::{
    common::{furnace_has_samples, report_furnace_components, report_image_comparison_material},
    summary::{Recorder, UlpComparison, UlpTier, record_ulp},
};

// ---------------------------------------------------------------------------------
// GPU port: frosted (bruted) girdle finish.
// ---------------------------------------------------------------------------------

/// Tier 2: the SAME energy-conservation furnace anchor as
/// [`report_furnace_anchor_v2`], but with the girdle band bruted -- see
/// [`estimator_check::run_furnace_frosted_girdle`]'s doc comment.
fn report_furnace_frosted_girdle(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!(
        "[Furnace, frosted girdle] furnace anchor (bruted girdle band, still \
         energy-conserving) ... "
    );
    let result = estimator_check::run_furnace_frosted_girdle(ctx)?;
    // Wider relative-error tolerance than the polished furnace anchor: a frosted facet's
    // diffuse scattering makes the estimator heavier-tailed under Russian roulette, so it
    // converges more slowly. See `FurnaceResult::passed_frosted_girdle` and
    // `FROSTED_FURNACE_CONVERGENCE_TOLERANCE`. The z-score gate below stays tight.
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
    report_furnace_components(rec, "frosted girdle", &result, passed);
    Ok(passed)
}

/// Every check exercising the frosted girdle finish port. Split out of `main` to keep it
/// under clippy's function-length lint.
pub fn run_task2_frosted_girdle_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    println!();
    println!("== GPU port: frosted (bruted) girdle finish ==");
    let furnace_frosted_passed = report_furnace_frosted_girdle(rec, ctx)?;
    let image_comparison_frosted_passed = report_image_comparison_material(
        rec,
        "Diamond, frosted girdle",
        &estimator_check::run_image_comparison_frosted_girdle(ctx)?,
    );

    Ok(furnace_frosted_passed && image_comparison_frosted_passed)
}

// ---------------------------------------------------------------------------------
// GPU port: facet edge rounding (shading-normal perturbation).
// ---------------------------------------------------------------------------------

/// Edge rounding, Tier 2: the energy-conservation furnace anchor with a nonzero
/// `edge_rounding_radius`; see [`estimator_check::run_furnace_edge_rounding`].
fn report_furnace_edge_rounding(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!(
        "[Furnace, edge rounding] furnace anchor (rounded meet edges, still \
         energy-conserving) ... "
    );
    let result = estimator_check::run_furnace_edge_rounding(ctx)?;
    let passed = result.passed_edge_rounding() && furnace_has_samples(&result);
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
    report_furnace_components(rec, "edge rounding", &result, passed);
    Ok(passed)
}

/// Edge rounding, Tier 2: `shading_normal_near_edge`'s dedicated case-bank
/// self-test -- see [`shading_normal_check`]'s own module doc comment.
fn report_shading_normal_check(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    print!("[Tier 2] shading_normal_near_edge ... ");
    let result = shading_normal_check::run(ctx)?;
    let passed = result.passed();
    record_ulp(
        rec,
        &UlpComparison {
            tier: UlpTier::Tier2,
            label: "shading_normal_near_edge",
            comparisons: result.total * 3,
            max_genuine_ulp: result.max_genuine_ulp,
            max_raw_ulp: result.max_raw_ulp,
            exempted: result.exempted_near_zero,
            budget: None,
            passed,
        },
    );
    println!(
        "{} ({} cases x 3 components, max genuine ULP = {}, max raw ULP = {}, {} exempted \
         near-zero, {} over budget)",
        if passed { "PASS" } else { "FAIL" },
        result.total,
        result.max_genuine_ulp,
        result.max_raw_ulp,
        result.exempted_near_zero,
        result.over_budget_count
    );
    Ok(passed)
}

/// Edge rounding: every check exercising the facet edge-rounding port. Split out of `main`
/// to keep it under clippy's function-length lint.
pub fn run_task2_edge_rounding_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    println!();
    println!("== GPU port: facet edge rounding ==");
    let shading_normal_passed = report_shading_normal_check(rec, ctx)?;
    let furnace_edge_rounding_passed = report_furnace_edge_rounding(rec, ctx)?;
    let image_comparison_edge_rounding_passed = report_image_comparison_material(
        rec,
        "Diamond, edge_rounding_radius=0.02",
        &estimator_check::run_image_comparison_edge_rounding(ctx)?,
    );

    Ok(shading_normal_passed
        && furnace_edge_rounding_passed
        && image_comparison_edge_rounding_passed)
}
