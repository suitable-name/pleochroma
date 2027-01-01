//! Lighting-model image comparisons (iso-hemisphere, light tent, daylight dome),
//! the production frame renderer's chunked-dispatch and wavefront-pipeline
//! equivalence checks, and material-class kernel specialisation.

use pleochroma::{
    optics::raytracer::environment::LightingPreset,
    renderer::gpu::{GpuContext, estimator_check, self_check_error::SelfCheck},
};

use crate::{
    checks::{LightingChecks, brilliant_tray_mirror},
    common::{new_frame_renderer, report_image_comparison_material},
    summary::{Recorder, record_check, run_or_skip_stone_shadow},
};

/// Tier 3 image comparisons for the lighting models. Returns whether every check passed.
pub fn run_lighting_model_checks(rec: &mut Recorder, gpu: &dyn LightingChecks) -> SelfCheck<bool> {
    println!();
    println!("== Lighting models: Tier 3 statistical image comparisons ==");
    let iso_passed = report_image_comparison_material(
        rec,
        &format!("Diamond, {}", LightingPreset::IsoHemisphere.label()),
        &gpu.iso_hemisphere()?,
    );
    let light_tent_passed = report_image_comparison_material(
        rec,
        &format!("Diamond, {}", LightingPreset::LightTent.label()),
        &gpu.light_tent()?,
    );
    let daylight_dome_passed = report_image_comparison_material(
        rec,
        &format!("Diamond, {}", LightingPreset::DaylightDome.label()),
        &gpu.daylight_dome()?,
    );
    let daylight_sun_passed = report_image_comparison_material(
        rec,
        &format!("Diamond, {}", LightingPreset::DaylightSun.label()),
        &gpu.daylight_sun()?,
    );
    let daylight_sun_frosted_passed = report_image_comparison_material(
        rec,
        &format!(
            "Diamond, frosted girdle, {} (sun NEE + MIS)",
            LightingPreset::DaylightSun.label()
        ),
        &gpu.daylight_sun_frosted_girdle()?,
    );
    let aset_passed = report_image_comparison_material(
        rec,
        &format!("Diamond, {}", LightingPreset::Aset.label()),
        &gpu.aset()?,
    );
    let glare_zero_passed = report_image_comparison_material(
        rec,
        "Diamond, Daylight D65, surface glare 0.0",
        &gpu.surface_glare(0.0)?,
    );
    let glare_half_passed = report_image_comparison_material(
        rec,
        "Diamond, Daylight D65, surface glare 0.5",
        &gpu.surface_glare(0.5)?,
    );
    let shadow_passed = run_or_skip_stone_shadow(
        rec,
        "Diamond, Stone Shadow",
        gpu.stone_shadow(),
        |rec, shadow| {
            Ok(report_image_comparison_material(
                rec,
                "Diamond, Stone Shadow",
                &shadow.image()?,
            ))
        },
    )?;
    let (mirror_passed, mirror_shadow_passed) = run_tray_mirror_checks(rec, gpu)?;
    Ok(iso_passed
        && shadow_passed
        && mirror_passed
        && mirror_shadow_passed
        && light_tent_passed
        && daylight_dome_passed
        && daylight_sun_passed
        && daylight_sun_frosted_passed
        && aset_passed
        && glare_zero_passed
        && glare_half_passed)
}

/// The tray-mirror image comparisons: the mirror alone, then the mirror with the stone shadow.
/// Returns whether each of the two passed.
fn run_tray_mirror_checks(rec: &mut Recorder, gpu: &dyn LightingChecks) -> SelfCheck<(bool, bool)> {
    // The mirror plane is the stone's tray plane (the culet), which every gpu build computes,
    // so this check does not need `stone-shadow`.
    let mirror_passed = report_image_comparison_material(
        rec,
        "Diamond, Tray Reflection 4 %",
        &gpu.tray_mirror(brilliant_tray_mirror())?,
    );
    // Its own line, so a failing mirror-only comparison still prints this one. The shadow map
    // comes from `build_tray_shadow_check_map` (`stone-shadow`), and the mirror sits on the
    // map's plane, as in production.
    let mirror_shadow_passed = run_or_skip_stone_shadow(
        rec,
        "Diamond, Tray Reflection + Stone Shadow",
        gpu.stone_shadow(),
        |rec, shadow| {
            Ok(report_image_comparison_material(
                rec,
                "Diamond, Tray Reflection 4 % with Stone Shadow",
                &shadow.mirror_image()?,
            ))
        },
    )?;
    Ok((mirror_passed, mirror_shadow_passed))
}

/// The production frame renderer's own check: a chunked dispatch (`pixel_offset != 0`).
///
/// Every other check in this harness dispatches a whole frame at once, so none of them
/// ever exercises the chunked path -- see `renderer::gpu::frame::run_chunk_equivalence`
/// for why that matters. Builds its own `GpuFrameRenderer` rather than reusing the
/// harness's `GpuContext`, because owning the device and pipeline across frames is part
/// of what this checks.
pub fn run_chunk_check(rec: &mut Recorder) -> SelfCheck<bool> {
    println!();
    println!("== Production frame renderer: chunked dispatch ==");
    match new_frame_renderer(rec) {
        Ok(mut renderer) => {
            let r = pleochroma::renderer::gpu::frame::run_chunk_equivalence(&mut renderer)?;
            let passed = record_check(
                rec,
                "chunked dispatch, bit-exact",
                r.total_pixels,
                r.passed(),
            );
            println!(
                "[Chunking] one dispatch vs {} chunks, bit-exact ... {}",
                r.chunks_forced,
                if passed { "PASS" } else { "FAIL" }
            );
            println!(
                "  {} / {} pixels differ, max |delta| = {:e}",
                r.differing_pixels, r.total_pixels, r.max_abs_diff
            );
            Ok(passed)
        }
        Err(e) => {
            println!("[Chunking] FAIL -- could not build a frame renderer: {e}");
            Ok(false)
        }
    }
}

/// The wavefront transport pipeline's own checks -- `out_xyz` equal to the megakernel's
/// under the twin rule on the same fixture
/// (`renderer::gpu::frame::run_pipeline_equivalence`), plus the wavefront pipeline's own
/// two-runs-identical determinism check
/// (`renderer::gpu::frame::run_wavefront_determinism`), the wavefront-pipeline
/// counterpart of [`run_chunk_check`]/`estimator_check::run_determinism`. Builds its own
/// `GpuFrameRenderer` for the same reason `run_chunk_check` does.
pub fn run_wavefront_pipeline_checks(rec: &mut Recorder) -> SelfCheck<bool> {
    println!();
    println!("== Wavefront transport pipeline ==");
    match new_frame_renderer(rec) {
        Ok(mut renderer) => {
            let equiv = pleochroma::renderer::gpu::frame::run_pipeline_equivalence(&mut renderer)?;
            let equiv_passed = record_check(
                rec,
                "wavefront vs megakernel, twin rule",
                equiv.total_pixels,
                equiv.passed(),
            );
            println!(
                "[Wavefront] megakernel vs wavefront, twin rule ... {}",
                if equiv_passed { "PASS" } else { "FAIL" }
            );
            println!(
                "  {} / {} pixels differ, tier {:?}, max |delta| = {:e}",
                equiv.differing_pixels, equiv.total_pixels, equiv.tier, equiv.max_abs_diff
            );

            let det = pleochroma::renderer::gpu::frame::run_wavefront_determinism(&mut renderer)?;
            // Bit-exact means no pixel differs at all: no tolerance, and a non-finite
            // difference is a difference.
            let det_passed = record_check(
                rec,
                "wavefront determinism, two runs",
                det.total_pixels,
                det.passed() && det.differing_pixels == 0 && det.max_abs_diff <= 0.0,
            );
            println!(
                "[Wavefront] two runs, bit-exact ... {}",
                if det_passed { "PASS" } else { "FAIL" }
            );
            println!(
                "  {} / {} pixels differ, max |delta| = {:e}",
                det.differing_pixels, det.total_pixels, det.max_abs_diff
            );

            Ok(equiv_passed && det_passed)
        }
        Err(e) => {
            println!("[Wavefront] FAIL -- could not build a frame renderer: {e}");
            Ok(false)
        }
    }
}

/// Kernel specialisation: GPU dispatch determinism for each specialised pipeline (the
/// SAME pipeline, dispatched twice against identical input, must be byte-identical),
/// plus a diagnostic GENERIC-vs-specialised diff count -- see
/// [`pleochroma::renderer::gpu::frame::run_specialisation_equivalence`]'s doc comment for
/// why GENERIC-vs-specialised is NOT required to be bit-exact (that rigorous
/// correctness gate is [`run_specialisation_image_comparison_check`] below).
fn run_specialisation_check(rec: &mut Recorder) -> SelfCheck<bool> {
    println!();
    println!("== Production frame renderer: material-class kernel specialisation ==");
    match new_frame_renderer(rec) {
        Ok(mut renderer) => {
            let r =
                pleochroma::renderer::gpu::frame::run_specialisation_equivalence(&mut renderer)?;
            // The rows come from the library rule, so a failing case is recorded
            // once, under its own name, and "cases ran" only says that cases ran.
            let cases: Vec<_> = r
                .cases
                .iter()
                .map(|c| (c.material_name.clone(), c.total_pixels, c.passed()))
                .collect();
            let mut rows =
                pleochroma::renderer::harness_summary::specialisation_rows(&cases).into_iter();
            let (ran_name, ran_count, ran_passed) = rows.next().expect("the cases-ran row");
            let mut all_passed = record_check(rec, &ran_name, ran_count, ran_passed);
            for (case, (name, count, passed)) in r.cases.iter().zip(rows) {
                let case_passed = record_check(rec, &name, count, passed);
                all_passed &= case_passed;
                println!(
                    "[Specialisation] {} (class={}): same pipeline twice, self-deterministic ... {}",
                    case.material_name,
                    case.material_class,
                    if case_passed { "PASS" } else { "FAIL" }
                );
                println!(
                    "  self-determinism: {} / {} pixels differ",
                    case.self_determinism_differing_pixels, case.total_pixels
                );
                println!(
                    "  diagnostic (not gated): GENERIC vs specialised {} / {} pixels differ, max |delta| = {:e}",
                    case.generic_vs_specialised_differing_pixels,
                    case.total_pixels,
                    case.generic_vs_specialised_max_abs_diff
                );
            }
            Ok(all_passed)
        }
        Err(e) => {
            println!("[Specialisation] FAIL -- could not build a frame renderer: {e}");
            Ok(false)
        }
    }
}

/// Kernel specialisation: the rigorous GENERIC-vs-specialised correctness gate --
/// Tier 3 statistical image comparison, the SAME z-score/clustering
/// criteria [`report_image_comparison_material`] already uses for CPU-vs-GPU, on one
/// representative material per class. See
/// [`pleochroma::renderer::gpu::estimator_check::run_specialisation_image_comparison`]'s doc
/// comment for why this (not bit-exact equality) is the right instrument.
fn run_specialisation_image_comparison_check(
    rec: &mut Recorder,
    ctx: &GpuContext,
) -> SelfCheck<bool> {
    println!();
    println!(
        "== Production frame renderer: material-class specialisation, Tier 3 statistical comparison =="
    );
    let materials = [
        ("Diamond", "isotropic"),
        ("Zircon", "uniaxial"),
        ("Alexandrite", "biaxial"),
    ];
    let mut all_passed = true;
    for (name, class_label) in materials {
        // Bare built-in on purpose (scale 1.0, no `material_for_stone`): this compares CPU
        // against GPU on the same material, so only parity matters, not the render's color scale.
        let material =
            pleochroma::optics::materials::GemMaterial::by_name(name).unwrap_or_else(|| {
                panic!("{name:?} is a built-in material in GemMaterial::all_materials()")
            });
        let results = estimator_check::run_specialisation_image_comparison(ctx, &material)?;
        for (channel, result) in ["X", "Y", "Z"].into_iter().zip(&results) {
            all_passed &= report_image_comparison_material(
                rec,
                &format!("{name}, {class_label}, GENERIC vs specialised {channel}"),
                result,
            );
        }
    }
    Ok(all_passed)
}

/// Kernel specialisation, the FEATURE bits: one material per compile-time feature (an
/// extraordinary curve, the scattering-point NEE under an HDR map, the zoned oriented estimator)
/// through its specialised pipeline against the GENERIC pipeline with every feature compiled in.
/// [`run_specialisation_image_comparison_check`] cannot see a wrong feature bit: its GENERIC side
/// takes the material's own. X, Y and Z are each z-tested.
fn run_specialisation_feature_check(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    println!();
    println!(
        "== Production frame renderer: specialisation feature bits vs every-feature GENERIC, Tier 3 =="
    );
    let mut all_passed = true;
    for case in estimator_check::SpecialisationFeatureCase::ALL {
        let results = estimator_check::run_specialisation_feature_image_comparison(ctx, case)?;
        for (component, result) in ["X", "Y", "Z"].into_iter().zip(&results) {
            all_passed &= report_image_comparison_material(
                rec,
                &format!(
                    "{}, specialised vs all-features GENERIC [{component}]",
                    case.label()
                ),
                result,
            );
        }
    }
    Ok(all_passed)
}

/// Every kernel-specialisation check: GPU dispatch determinism per specialised
/// pipeline plus a diagnostic diff count ([`run_specialisation_check`]), the
/// rigorous Tier 3 statistical GENERIC-vs-specialised comparison per class
/// ([`run_specialisation_image_comparison_check`]) and per feature bit
/// ([`run_specialisation_feature_check`]). Combined purely to keep `main`
/// under clippy's function-length lint.
pub fn run_all_specialisation_checks(rec: &mut Recorder, ctx: &GpuContext) -> SelfCheck<bool> {
    let specialisation_passed = run_specialisation_check(rec)?;
    let specialisation_image_comparison_passed =
        run_specialisation_image_comparison_check(rec, ctx)?;
    let specialisation_feature_passed = run_specialisation_feature_check(rec, ctx)?;
    Ok(specialisation_passed
        && specialisation_image_comparison_passed
        && specialisation_feature_passed)
}
