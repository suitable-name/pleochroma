//! Event wavefront transport pipeline checks against the megakernel.

use pleochroma::renderer::gpu::{
    GpuContext, estimator_check::run_event_wavefront_cpu_comparisons,
    frame::run_event_wavefront_equivalence, self_check_error::SelfCheck,
};

use crate::summary::{Recorder, record_check};

/// Runs event wavefront equivalence checks across material classes 1, 2, and 3.
///
/// Class 1 covers studio and HDR environments, a frosted girdle, scattering (studio and
/// HDR; only the HDR case sees NEE or MIS bugs) and a `max_bounces = 3` survivor case;
/// class 2 covers uniaxial stones with and without extraordinary dispersion curves,
/// including Ruby HDR scattering; class 3 covers biaxial stones (plain,
/// HDR). NaN or Inf in either image is a failure, never a tolerance pass.
pub fn run_event_wavefront_pipeline_checks(
    rec: &mut Recorder,
    ctx: &GpuContext,
) -> SelfCheck<bool> {
    println!();
    println!("== Event wavefront transport pipeline: class equivalence ==");

    let mut all_passed = true;

    for class in [1u32, 2, 3] {
        let label = match class {
            1 => "class 1 (isotropic)",
            2 => "class 2 (uniaxial)",
            3 => "class 3 (biaxial)",
            _ => "unknown",
        };
        let equiv = run_event_wavefront_equivalence(ctx, class)?;
        let passed = record_check(
            rec,
            &format!("event wavefront vs megakernel: {label}"),
            equiv.total_pixels,
            equiv.passed(),
        );
        println!(
            "[Event Wavefront] {label} equivalence ... {}",
            if passed { "PASS" } else { "FAIL" }
        );
        println!(
            "  {} / {} pixels differ, {} beyond golden, {} beyond rounding, weakest tier {:?}, max |delta| = {:e}",
            equiv.differing_pixels,
            equiv.total_pixels,
            equiv.tol_failing_pixels,
            equiv.rounding_failing_pixels,
            equiv.tier,
            equiv.max_abs_diff
        );
        if !passed {
            all_passed = false;
        }
    }

    Ok(all_passed)
}

/// Direct CPU references prevent two GPU pipelines sharing the same defect from
/// appearing correct merely because their images agree with one another.
pub fn run_event_wavefront_cpu_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    println!();
    println!("== Event wavefront against CPU: both extraordinary-dispersion paths ==");
    println!(
        "  Each observation is a mean of 16 rays: 32 observations = 512 actual spp per backend."
    );
    let mut passed = true;
    for (label, result) in run_event_wavefront_cpu_comparisons(ctx)? {
        passed &= crate::common::report_image_comparison_material(
            rec,
            &format!("event wavefront vs CPU: {label}"),
            &result,
        );
    }
    Ok(passed)
}
