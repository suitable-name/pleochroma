//! Focused transport regression groups, run by `--transport-regressions`.
//! Every group runs even if an earlier group fails; no tolerance is relaxed.

use pleochroma::renderer::gpu::{GpuContext, estimator_check, self_check_error::SelfCheck};

use crate::{
    common::{furnace_has_samples, report_furnace_components, report_image_comparison_material},
    event_wavefront_checks::{run_event_wavefront_cpu_checks, run_event_wavefront_pipeline_checks},
    lighting_and_pipeline_checks::run_wavefront_pipeline_checks,
    nee_checks::run_frosted_nee_checks,
    summary,
};

pub fn run(recorder: &mut summary::Recorder, ctx: &GpuContext) -> bool {
    let groups = vec![
        summary::group("hdr_nee", move |rec| run_frosted_nee_checks(rec, ctx)),
        summary::group("scattering_without_nee", move |rec| {
            run_scattering_control(rec, ctx)
        }),
        summary::group("extraordinary_dispersion_cpu", move |rec| {
            run_dispersion_controls(rec, ctx)
        }),
        summary::group("zoned_oriented_rim", move |rec| {
            Ok(report_image_comparison_material(
                rec,
                "zoned dichroic rim, Star Silk",
                &estimator_check::run_image_comparison_star_zoned_rim(ctx)?,
            ))
        }),
        summary::group("event_wavefront", move |rec| {
            run_event_wavefront_pipeline_checks(rec, ctx)
        }),
        summary::group("event_wavefront_cpu_reference", move |rec| {
            run_event_wavefront_cpu_checks(rec, ctx)
        }),
        summary::group("wavefront_pipeline", run_wavefront_pipeline_checks),
    ];
    summary::run_groups(recorder, groups)
}

fn run_scattering_control(rec: &mut summary::Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    let result = estimator_check::run_furnace_scattering(ctx)?;
    let passed = result.passed_scattering() && furnace_has_samples(&result);
    println!(
        "[Furnace, scattering without NEE] {}: target={:?}, CPU={:?}, GPU={:?}, z={:?}",
        if passed { "PASS" } else { "FAIL" },
        result.analytic_target.to_array(),
        result.cpu_mean.to_array(),
        result.gpu_mean.to_array(),
        result.cpu_gpu_z,
    );
    report_furnace_components(rec, "scattering without NEE", &result, passed);
    Ok(passed)
}

fn run_dispersion_controls(rec: &mut summary::Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    let quartz = report_image_comparison_material(
        rec,
        "Quartz, genuine extraordinary curve",
        &estimator_check::run_image_comparison_quartz(ctx)?,
    );
    let rutile = report_image_comparison_material(
        rec,
        "Rutile, genuine extraordinary curve",
        &estimator_check::run_image_comparison_rutile(ctx)?,
    );
    Ok(quartz && rutile)
}
