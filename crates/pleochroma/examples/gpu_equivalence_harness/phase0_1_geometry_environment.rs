//! Phase 0 (GPU self-determinism, struct-layout echoes, RNG bit-exactness) and
//! Phase 1 (geometry/environment: camera ray generation, `intersect_polyhedron`,
//! studio environment sampling, CIE 1931 CMF integration, the HDR environment lookup,
//! and the furnace anchor) checks.

use pleochroma::renderer::{
    buffers::GpuGemMaterial,
    gpu::{environment_check, furnace_check, layout_check, rng_check, self_check_error::SelfCheck},
};

use crate::{
    checks::{GeometryChecks, Layout},
    common::report_image_comparison_material,
    summary::{
        Recorder, UlpComparison, UlpTier, record_check, record_ulp, run_or_skip_stone_shadow,
    },
};

// ~10^6 (pixel, sample, bounce) tuples: 4096 pixels * 64 samples * 4 bounces = 1,048,576.
const NUM_PIXELS: u32 = 4096;
const NUM_SAMPLES: u32 = 64;

const DET_PIXELS: u32 = 65_536;
const DET_SAMPLES: u32 = 256;

/// Tier 1: the struct-layout GPU echo test for `GpuGemMaterial`. Returns whether it passed.
fn report_layout_check(rec: &mut Recorder, gpu: &dyn GeometryChecks) -> SelfCheck<bool> {
    print!(
        "[Tier 1] struct-layout echo test (GpuGemMaterial, {} bytes) ... ",
        std::mem::size_of::<GpuGemMaterial>()
    );
    let result = gpu.layout_material()?;
    let recorded = record_check(
        rec,
        "layout echo: GpuGemMaterial",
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
            "  byte offset {:>3} ({}): expected 0x{:02x}, got 0x{:02x}",
            m.offset,
            layout_check::field_name_at_offset(m.offset),
            m.expected,
            m.actual
        );
    }
    Ok(false)
}

/// Tier 1a: the struct-layout GPU echo tests for `GpuFacetPlane`, `GpuCameraParams`,
/// `GpuRay` and the girdle finish array. Returns whether ALL passed.
fn report_phase1_layout_checks(rec: &mut Recorder, gpu: &dyn GeometryChecks) -> SelfCheck<bool> {
    let checks: [(&str, &dyn Fn() -> SelfCheck<Layout>); 4] = [
        ("GpuFacetPlane, 16 bytes", &|| gpu.layout_facet_plane()),
        ("GpuCameraParams, 64 bytes", &|| gpu.layout_camera_params()),
        ("GpuRay, 32 bytes", &|| gpu.layout_ray()),
        ("facet_finish array<u32>, girdle finish", &|| {
            gpu.layout_facet_finish()
        }),
    ];
    let mut all_passed = true;
    for (label, check_fn) in checks {
        print!("[Tier 1] Phase 1 struct-layout echo test ({label}) ... ");
        let result = check_fn()?;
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

/// Tier 1b (integer bit-exactness) and Tier 2 (`jx`/`jy`/`hero_rand`/`lambdas` ULP
/// budget), both from the same `rng_check::run` dispatch -- see [`rng_check`]'s module
/// doc comment for why those float fields are excluded from Tier 1. Returns whether
/// BOTH passed.
fn report_rng_check(rec: &mut Recorder, gpu: &dyn GeometryChecks) -> SelfCheck<bool> {
    let total_tuples =
        u64::from(NUM_PIXELS) * u64::from(NUM_SAMPLES) * u64::from(rng_check::NUM_BOUNCES);
    print!(
        "[Tier 1] RNG bit-exactness ({} pixel*sample pairs x {} bounces = {total_tuples} tuples) ... ",
        NUM_PIXELS * NUM_SAMPLES,
        rng_check::NUM_BOUNCES,
    );
    let result = gpu.rng(NUM_PIXELS, NUM_SAMPLES)?;
    let tier1_passed = record_check(
        rec,
        "RNG Tier 1 bit-exactness",
        result.total_records,
        result.tier1_passed(),
    );
    if tier1_passed {
        println!("PASS ({} records compared)", result.total_records);
    } else {
        println!(
            "FAIL ({} mismatch(es) out of {} records, showing up to 64)",
            result.mismatches.len(),
            result.total_records
        );
        for m in &result.mismatches {
            println!(
                "  pixel={} sample={} field={}: cpu={} gpu={}",
                m.pixel, m.sample, m.field, m.cpu, m.gpu
            );
        }
    }

    let float = result.float_ulp;
    print!(
        "[Tier 2] jx/jy/hero_rand/lambdas ULP budget ({} values compared, budget={}) ... ",
        float.total_values_compared, float.budget
    );
    let tier2_passed = float.passed();
    println!(
        "worst absolute difference: draws (tolerance {:e}) = {:e}, wavelengths = {:e}",
        rng_check::DRAW_ABS_TOLERANCE,
        float.max_abs_draw,
        float.max_abs_wavelength
    );
    record_ulp(
        rec,
        &UlpComparison {
            tier: UlpTier::Tier2,
            label: "jx/jy/hero_rand/lambdas",
            comparisons: float.total_values_compared,
            max_genuine_ulp: float.max_ulp,
            max_raw_ulp: float.max_raw_ulp,
            exempted: float.exempted_count,
            budget: Some(float.budget),
            passed: tier2_passed,
        },
    );
    if tier2_passed {
        println!(
            "PASS (max genuine ULP = {}, max raw ULP = {}, {} exempted near-zero)",
            float.max_ulp, float.max_raw_ulp, float.exempted_count
        );
    } else {
        println!(
            "FAIL (max ULP distance = {} exceeds budget of {}; {} value(s) over budget, {} exempted)",
            float.max_ulp, float.budget, float.over_budget_count, float.exempted_count
        );
        if let Some(a) = float.argmax {
            println!(
                "  argmax: pixel={} sample={} field={} channel={}: cpu={:e} (0x{:08x}) gpu={:e} (0x{:08x}) ULP={}",
                a.pixel,
                a.sample,
                a.field,
                a.channel,
                a.cpu,
                a.cpu.to_bits(),
                a.gpu,
                a.gpu.to_bits(),
                a.ulp
            );
        }
    }

    Ok(tier1_passed && tier2_passed)
}

/// Tier 0: GPU self-determinism (two runs of the same dispatch, byte-for-byte).
fn report_determinism_check(rec: &mut Recorder, gpu: &dyn GeometryChecks) -> SelfCheck<bool> {
    print!(
        "[Tier 0] GPU self-determinism ({DET_PIXELS} pixels x {DET_SAMPLES} samples, two runs) ... "
    );
    let result = gpu.determinism(DET_PIXELS, DET_SAMPLES)?;
    let recorded = record_check(
        rec,
        "GPU self-determinism, two runs",
        result.num_pixels as usize,
        result.passed(),
    );
    if recorded {
        println!("PASS (two runs byte-identical across {DET_PIXELS} pixels)");
        return Ok(true);
    }
    println!(
        "FAIL ({} pixel(s) differed between runs, showing up to 64)",
        result.mismatches.len()
    );
    for m in &result.mismatches {
        let ulp = (i64::from(m.run1.to_bits()) - i64::from(m.run2.to_bits())).unsigned_abs();
        println!(
            "  pixel={}: run1={:e} (0x{:08x}) run2={:e} (0x{:08x}) ULP-distance={}",
            m.pixel,
            m.run1,
            m.run1.to_bits(),
            m.run2,
            m.run2.to_bits(),
            ulp
        );
    }
    Ok(false)
}

/// Tier 2: camera ray generation (`Camera::new` + `Camera::generate_ray`, including
/// RNG-derived jitter).
fn report_camera_check(rec: &mut Recorder, gpu: &dyn GeometryChecks) -> SelfCheck<bool> {
    print!("[Tier 2] Phase 1 camera ray generation (dense + adversarial case grid) ... ");
    let result = gpu.camera()?;
    record_ulp(
        rec,
        &UlpComparison {
            tier: UlpTier::Tier2,
            label: "camera ray generation",
            comparisons: result.total_cases * 6,
            max_genuine_ulp: result.max_ulp,
            max_raw_ulp: result.max_raw_ulp,
            exempted: result.exempted_count,
            budget: Some(result.budget),
            passed: result.passed(),
        },
    );
    println!(
        "worst absolute difference: dir (scale 1) = {:e}, origin = {:e} (scale {}), worst ratio to tolerance = {:.3}",
        result.max_abs_dir,
        result.max_abs_origin,
        result.max_abs_origin_scale,
        result.max_tolerance_ratio
    );
    if result.passed() {
        println!(
            "PASS ({} cases, {} components compared, max genuine ULP = {}, max raw ULP = {}, {} exempted near-zero)",
            result.total_cases,
            result.total_cases * 6,
            result.max_ulp,
            result.max_raw_ulp,
            result.exempted_count
        );
        return Ok(true);
    }
    println!(
        "FAIL (max ULP = {} exceeds budget of {}; {} component(s) over budget, {} exempted)",
        result.max_ulp, result.budget, result.over_budget_count, result.exempted_count
    );
    if let Some(a) = result.argmax {
        println!(
            "  argmax: case[{}]={:?} component={}: cpu={:e} (0x{:08x}) gpu={:e} (0x{:08x}) ULP={}",
            a.case_index,
            a.case,
            a.component,
            a.cpu,
            a.cpu.to_bits(),
            a.gpu,
            a.gpu.to_bits(),
            a.ulp
        );
    }
    Ok(false)
}

/// `intersect_polyhedron` case-bank check (entry AND exit branches, plus adversarial
/// denom/tie cases). Not a bare ULP sweep -- see [`polyhedron_check`]'s module doc
/// comment.
fn report_polyhedron_check(rec: &mut Recorder, gpu: &dyn GeometryChecks) -> SelfCheck<bool> {
    print!("[Tier 2] Phase 1 intersect_polyhedron case bank (57-facet round brilliant) ... ");
    let result = gpu.polyhedron()?;
    let recorded = record_check(
        rec,
        "intersect_polyhedron case bank",
        result.total_cases,
        result.passed(),
    );
    if recorded {
        println!(
            "PASS ({} cases, {} whitelisted grazing ties, {} tie-capable cases)",
            result.total_cases, result.whitelisted_ties, result.tie_capable_cases
        );
        return Ok(true);
    }
    println!(
        "FAIL ({} mismatch(es) out of {} cases, {} whitelisted ties, {} tie-capable cases, showing up to 64)",
        result.total_mismatches,
        result.total_cases,
        result.whitelisted_ties,
        result.tie_capable_cases
    );
    for m in &result.mismatches {
        println!(
            "  case[{}] label={} outcome={:?}: {}",
            m.case_index, m.case.label, m.outcome, m.detail
        );
    }
    Ok(false)
}

/// Concave-tool check: the megakernel's tool carve, containment and shading-normal rule
/// against the CPU, for every tool primitive (cylinder, cone, ball, disc) as a plunge and
/// with both reciprocating sweeps -- see [`tool_check`]'s module doc comment.
fn report_tool_check(rec: &mut Recorder, gpu: &dyn GeometryChecks) -> SelfCheck<bool> {
    print!("[Tier 2] Concave tools: intersect / contains / shading normal vs CPU ... ");
    let result = gpu.tool()?;
    let recorded = record_check(
        rec,
        "concave tools: intersect / contains / shading normal",
        result.compared,
        result.passed(),
    );
    if recorded {
        println!(
            "PASS ({} comparisons, {} on tool surfaces, {} knife-edge excluded)",
            result.compared, result.tool_hits, result.excluded_knife_edge
        );
        return Ok(true);
    }
    println!(
        "FAIL ({} mismatch(es) out of {} comparisons, showing up to {})",
        result.total_mismatches,
        result.compared,
        result.mismatches.len()
    );
    for line in &result.mismatches {
        println!("  {line}");
    }
    Ok(false)
}

/// Generic ULP-budget check reporter, shared by the four [`environment_check`]
/// instances.
fn report_ulp_check<Case: Clone + std::fmt::Debug>(
    rec: &mut Recorder,
    label: &str,
    result: &environment_check::UlpCheckResult<Case>,
) -> bool {
    print!("[Tier 2] {label} ... ");
    // A check that compared nothing (an empty readback) proves nothing.
    let passed = crate::summary::check_verdict(result.total_comparisons, result.passed());
    record_ulp(
        rec,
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
    false
}

/// The furnace anchor -- see [`furnace_check`]'s module doc comment.
fn report_furnace_check(rec: &mut Recorder, gpu: &dyn GeometryChecks) -> SelfCheck<bool> {
    print!(
        "[Furnace] Phase 1 furnace anchor ({} tuples) ... ",
        NUM_PIXELS as usize * (NUM_SAMPLES as usize)
    );
    let result = gpu.furnace()?;
    let passed = record_check(
        rec,
        "furnace anchor (Phase 1)",
        result.total_tuples,
        result.passed(),
    );
    record_ulp(
        rec,
        &UlpComparison {
            tier: UlpTier::Furnace,
            label: "furnace anchor per-tuple CPU vs GPU",
            comparisons: result.per_tuple_comparisons,
            max_genuine_ulp: result.per_tuple_max_genuine_ulp,
            max_raw_ulp: result.per_tuple_max_raw_ulp,
            exempted: result.per_tuple_exempted_count,
            budget: Some(result.per_tuple_ulp_budget),
            passed: result.per_tuple_over_budget_count == 0,
        },
    );
    if passed {
        println!("PASS");
    } else {
        println!("FAIL");
    }
    println!(
        "  analytic target XYZ = {:?}",
        (
            result.analytic_target.x,
            result.analytic_target.y,
            result.analytic_target.z
        )
    );
    println!(
        "  per-tuple ULP: max={} (budget={}), {} over budget",
        result.per_tuple_max_ulp, result.per_tuple_ulp_budget, result.per_tuple_over_budget_count
    );
    if let Some(a) = result.per_tuple_argmax {
        println!(
            "    argmax: pixel={} sample={} component={}: cpu={:e} gpu={:e} ULP={}",
            a.pixel, a.sample, a.component, a.cpu, a.gpu, a.ulp
        );
    }
    println!(
        "  CPU mean XYZ = {:?} (relative error {:.6}, tolerance {})",
        (result.cpu_mean.x, result.cpu_mean.y, result.cpu_mean.z),
        result.cpu_relative_error,
        furnace_check::CONVERGENCE_RELATIVE_TOLERANCE
    );
    println!(
        "  GPU mean XYZ = {:?} (relative error {:.6}, tolerance {})",
        (result.gpu_mean.x, result.gpu_mean.y, result.gpu_mean.z),
        result.gpu_relative_error,
        furnace_check::CONVERGENCE_RELATIVE_TOLERANCE
    );
    println!(
        "  determinism: {}/{} pixel-sum values differed between two runs",
        result.determinism_mismatches, result.determinism_value_count
    );
    Ok(passed)
}

/// RNG, struct-layout, self-determinism and geometry/environment checks. Returns whether
/// every one passed.
pub fn run_phase0_and_phase1_checks(
    rec: &mut Recorder,
    gpu: &dyn GeometryChecks,
) -> SelfCheck<bool> {
    println!();
    println!("== Phase 0: RNG / struct-layout / self-determinism ==");
    let layout_passed = report_layout_check(rec, gpu)?;
    let rng_passed = report_rng_check(rec, gpu)?;
    let determinism_passed = report_determinism_check(rec, gpu)?;

    println!();
    println!("== Phase 1: geometry / environment ==");
    let phase1_layout_passed = report_phase1_layout_checks(rec, gpu)?;
    let camera_passed = report_camera_check(rec, gpu)?;
    let polyhedron_passed = report_polyhedron_check(rec, gpu)?;
    let tool_check_passed = report_tool_check(rec, gpu)?;
    let concave_passed = report_image_comparison_material(
        rec,
        "Diamond, concave (table dimple + crown groove)",
        &gpu.concave_image()?,
    );
    let tool_passed = tool_check_passed && concave_passed;
    let cmf_passed = report_ulp_check(rec, "cie_1931_cmf", &gpu.cmf()?);
    let d65_passed = report_ulp_check(rec, "d65_relative_spectral_power", &gpu.d65()?);
    let blackbody_passed = report_ulp_check(rec, "blackbody_spectrum", &gpu.blackbody()?);
    let studio_env_passed = report_ulp_check(rec, "sample_studio_environment", &gpu.studio_env()?);
    let sun_nee_passed = report_ulp_check(rec, "daylight_sun_nee", &gpu.sun_nee()?);
    let hdr_env_result = gpu.hdr_env()?;
    let hdr_env_passed = report_ulp_check(rec, "hdr_env_radiance_at", &hdr_env_result);
    let hdr_zero_width_passed = report_ulp_check(
        rec,
        "hdr_env_radiance_at (width 0)",
        &gpu.hdr_env_zero_width()?,
    );
    let shadow_lookup_passed = run_or_skip_stone_shadow(
        rec,
        "tray shadow lookup",
        gpu.stone_shadow(),
        |rec, shadow| {
            Ok(report_ulp_check(
                rec,
                "tray shadow lookup",
                &shadow.lookup()?,
            ))
        },
    )?;
    let mirror_floor_passed = report_ulp_check(
        rec,
        "tray mirror floor",
        &gpu.mirror_floor(
            pleochroma::optics::raytracer::environment::TrayMirror::new(0.3, 0.04)
                .expect("a finite plane and a positive reflectance"),
        )?,
    );
    let furnace_passed = report_furnace_check(rec, gpu)?;

    Ok(layout_passed
        && rng_passed
        && determinism_passed
        && phase1_layout_passed
        && camera_passed
        && polyhedron_passed
        && tool_passed
        && cmf_passed
        && d65_passed
        && blackbody_passed
        && studio_env_passed
        && sun_nee_passed
        && hdr_env_passed
        && hdr_zero_width_passed
        && shadow_lookup_passed
        && mirror_floor_passed
        && furnace_passed)
}
