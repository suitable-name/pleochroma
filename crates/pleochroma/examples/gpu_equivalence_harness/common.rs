//! Report-printing helpers shared across more than one GPU-equivalence check
//! module: the generic per-function ULP-budget reporter used by every
//! `transport_check` instance, the Tier 3 statistical image-comparison reporter
//! reused across phases and materials, and the `LayoutCheckFn` shape shared by the
//! Phase 1 and Phase 2 struct-layout echo tests.

use pleochroma::renderer::gpu::{
    GpuContext, GpuFrameError, GpuFrameRenderer, estimator_check, layout_check,
    self_check_error::SelfCheck, transport_check,
};

use crate::summary::{
    Recorder, UlpComparison, UlpTier, check_verdict, record_frame_renderer_adapter, record_image,
    record_ulp,
};

/// A production frame renderer on its own device. The adapter it picked is recorded for the run
/// summary: on a multi-GPU machine it need not be the one the harness's `GpuContext` uses.
///
/// # Errors
///
/// [`GpuFrameError::Acquire`] when no adapter or device is usable.
pub fn new_frame_renderer(recorder: &mut Recorder) -> Result<GpuFrameRenderer, GpuFrameError> {
    let renderer = GpuFrameRenderer::new()?;
    record_frame_renderer_adapter(recorder, renderer.adapter_label(), renderer.stage_ends());
    Ok(renderer)
}

/// Common shape of a single struct-layout GPU echo check, used to build the
/// `[(&str, LayoutCheckFn); N]` table in [`crate::phase2_transport`]'s layout-check reporter.
pub type LayoutCheckFn = fn(&GpuContext) -> SelfCheck<layout_check::LayoutCheckResult>;

/// Generic Tier-2 ULP-budget check reporter, shared by every [`transport_check`]
/// instance (its `UlpCheckResult` is a deliberate duplicate of `environment_check`'s,
/// not the same type -- see `transport_check`'s own doc comment).
pub fn report_transport_ulp_check<Case: Clone + std::fmt::Debug>(
    recorder: &mut Recorder,
    label: &str,
    result: &transport_check::UlpCheckResult<Case>,
) -> bool {
    print!("[Tier 2] {label} ... ");
    // A check that compared nothing (an empty readback) proves nothing.
    let passed = check_verdict(result.total_comparisons, result.passed());
    record_ulp(
        recorder,
        &UlpComparison {
            tier: UlpTier::Tier2,
            label,
            comparisons: result.total_comparisons,
            max_genuine_ulp: result.max_ulp,
            max_raw_ulp: result.max_raw_ulp,
            exempted: result.exempted_count,
            budget: Some(result.budget),
            passed,
        },
    );
    if result.total_comparisons == 0 {
        println!("FAIL (0 comparisons)");
        return false;
    }
    if result.passed() {
        println!(
            "PASS ({} comparisons, max genuine ULP = {}, max raw ULP = {}, {} exempted near-zero)",
            result.total_comparisons, result.max_ulp, result.max_raw_ulp, result.exempted_count
        );
        return true;
    }
    println!(
        "FAIL (max ULP = {} exceeds budget of {}; {} comparison(s) over budget, {} exempted)",
        result.max_ulp, result.budget, result.over_budget_count, result.exempted_count
    );
    if let Some(a) = &result.argmax {
        println!(
            "  argmax: case={:?} component={}: cpu={:e} (0x{:08x}) gpu={:e} (0x{:08x}) ULP={}",
            a.case,
            a.component,
            a.cpu,
            a.cpu.to_bits(),
            a.gpu,
            a.gpu.to_bits(),
            a.ulp
        );
    }
    for s in &result.over_budget_samples {
        println!(
            "  over: case={:?} component={}: cpu={:e} (0x{:08x}) gpu={:e} (0x{:08x}) ULP={}",
            s.case,
            s.component,
            s.cpu,
            s.cpu.to_bits(),
            s.gpu,
            s.gpu.to_bits(),
            s.ulp
        );
    }
    false
}

/// Tier 3: statistical image equivalence for one material. The method is described in
/// [`estimator_check::run_image_comparison`]'s doc comment.
pub fn report_image_comparison_material(
    recorder: &mut Recorder,
    label: &str,
    result: &estimator_check::ImageComparisonResult,
) -> bool {
    print!(
        "[Tier 3] statistical image comparison ({label}, studio rig, {}x{} pixels) ... ",
        result.width, result.height
    );
    let passed = result.passed() && result.total_pixels > 0;
    record_image(recorder, label, result, passed);
    println!("{}", if passed { "PASS" } else { "FAIL" });
    println!(
        "  {} pixels, {} CPU observations/pixel, {} GPU observations/pixel (disjoint ranges)",
        result.total_pixels, result.cpu_samples_per_pixel, result.gpu_samples_per_pixel
    );
    println!(
        "  image-aggregate mean z = {:.4} (gate: |mean z| <= {:.4}, {} of {} pixels stochastic)",
        result.mean_z,
        pleochroma::renderer::gpu::z_stats::mean_z_bound(
            result.total_pixels,
            result.stochastic_pixels
        ),
        result.stochastic_pixels,
        result.total_pixels
    );
    println!(
        "  |z|>3 pixels: {} observed / {} total ({:.4}% vs {:.4}% binomial expectation)",
        result.over_3_sigma_count,
        result.total_pixels,
        100.0 * result.over_3_sigma_count as f64 / result.total_pixels as f64,
        100.0 * result.over_3_sigma_expected
    );
    println!(
        "  max |z| = {:.3} at pixel ({}, {})",
        result.max_abs_z, result.max_abs_z_pixel.0, result.max_abs_z_pixel.1
    );
    println!(
        "  connected components of |z|>3 pixels (largest first, up to 10 shown): {:?}",
        &result.cluster_sizes[..result.cluster_sizes.len().min(10)]
    );
    if !result.failing_channels.is_empty() {
        println!(
            "  failing XYZ components (0 = X, 1 = Y, 2 = Z): {:?}",
            result.failing_channels
        );
    }
    if result.non_finite_samples > 0 {
        println!(
            "  non-finite (NaN/inf) XYZ components in the samples: {}",
            result.non_finite_samples
        );
    }
    passed
}

/// Whether a furnace run took samples on both the CPU and the GPU side. A furnace that sampled
/// nothing proves nothing, so its gate also requires this.
pub const fn furnace_has_samples(result: &estimator_check::FurnaceResult) -> bool {
    result.total_cpu_samples > 0 && result.total_gpu_samples > 0
}

/// Record an HDR furnace and print the host-only decomposition of its existing
/// spectral readback. This residual includes integration roundoff, not only raw NEE.
pub fn report_furnace_components(
    recorder: &mut Recorder,
    label: &str,
    result: &estimator_check::FurnaceResult,
    passed: bool,
) {
    crate::summary::record_furnace(recorder, label, result, passed);
    let Some(c) = &result.gpu_components else {
        return;
    };
    println!(
        "  GPU host decomposition: {} / {} valid tuples (diagnostic residual includes integration roundoff)",
        c.valid_samples, c.expected_samples
    );
    println!(
        "  reconstructed spectral mean XYZ (continuation + surface NEE) = {:?}",
        c.continuation_mean.to_array()
    );
    println!(
        "  effective HG-scatter NEE residual mean XYZ = {:?}",
        c.residual_mean.to_array()
    );
    println!(
        "  malformed buffers: {}; nonfinite tuples: {}; malformed compatibility tuples: {}; negative residual tuples: {}",
        c.malformed_buffers,
        c.non_finite_samples,
        c.malformed_compat_samples,
        c.negative_residual_samples
    );
    println!(
        "  negative residual allowance: {} absolute + {} relative (energy gates unchanged)",
        c.residual_abs_floor, c.residual_rel_floor
    );
    for sample in &c.samples {
        println!(
            "  {} pixel={} sample={}: final={:?}, continuation={:?}, residual={:?}",
            sample.reason,
            sample.pixel,
            sample.sample,
            sample.final_xyz.to_array(),
            sample.continuation_xyz.map(|v| v.to_array()),
            sample.residual_xyz.map(|v| v.to_array())
        );
    }
}
