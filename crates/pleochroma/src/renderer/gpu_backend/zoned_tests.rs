//! GPU backend tests of zoned stones (`gpu` feature).
//!
//! Like the other hardware tests in this module they skip with a reported skip when no adapter is
//! present (`PLEOCHROMA_REQUIRE_GPU=1` turns the skip into a failure).

use std::sync::atomic::AtomicBool;

use glam::Vec3;

use super::{
    GpuAccumulate, GpuBackend, GpuSceneRef,
    tests::acquire_or_skip,
    zoned_grazing_tests::{
        grazing_factor, soft_sum_factor, twin_conditioned_ulp, twin_difference_failure,
    },
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        inclusions::{InclusionSet, bragg::StructureSpec},
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa},
        zoning::{MAX_PRISM_SIDES, MAX_ZONES, SPAN_CAP, ZoneKernelF32},
    },
    renderer::{
        buffers::{GPU_SOFT_SUBDIV, GpuZoneTable, ZONE_GAUSS_POINTS, ZONE_SIDE_VECS},
        cpu_frame::trace_pixels_interleaved,
        frame_scene::FrameScene,
        gpu::{
            GpuContext,
            layout_check::{ZoneEchoSegment, run_zone_kernel_echo},
            zoned_cases::{
                ZonedImageCase, kernel_branch_fixtures, mirrored_bicolor_material,
                zoned_opal_material,
            },
        },
    },
};

/// How far the GPU and the CPU tracer whole-image channel totals (and the totals of each
/// image half) may differ, relative. `gpu_backend` has no GPU-vs-CPU tolerance of its own
/// (its other tests compare the GPU with itself); this is a deliberately loose bound for two
/// unbiased estimators at 48 x 48 x 24 samples, where the sampling noise of a total is well
/// below 1 percent. The statistically exact comparison is the Tier 3 z-score check
/// (`estimator_check::run_image_comparison_zoned`, reported by the GPU harness).
const ZONED_GPU_VS_CPU_MEAN_REL_TOL: f64 = 0.03;

const MAX_BOUNCES: u32 = 6;

fn camera() -> Camera {
    Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera")
}

pub(super) fn render_gpu(
    backend: &GpuBackend,
    material: &GemMaterial,
    (width, height): (u32, u32),
    spp: u32,
) -> (GpuAccumulate, Vec<Vec3>) {
    let camera = camera();
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = GpuSceneRef {
        interior_extent: None,
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces: MAX_BOUNCES,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
    };
    let mut accum = vec![Vec3::ZERO; (width * height) as usize];
    let never_cancel = AtomicBool::new(false);
    let outcome = backend.try_accumulate_cancellable(&scene, 0, spp, &mut accum, &never_cancel);
    (outcome, accum)
}

pub(super) fn render_cpu(
    material: &GemMaterial,
    (width, height): (u32, u32),
    spp: u32,
) -> Vec<Vec3> {
    let camera = camera();
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = FrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces: MAX_BOUNCES,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let soa = build_plane_soa(&planes);
    trace_pixels_interleaved(&scene, &soa, 0, 1, 0, spp).expect("a valid frame")
}

pub(super) fn totals(pixels: &[Vec3], width: u32, columns: &std::ops::Range<u32>) -> [f64; 3] {
    let mut sum = [0.0f64; 3];
    for (i, p) in pixels.iter().enumerate() {
        if columns.contains(&(u32::try_from(i).expect("a test picture is small") % width)) {
            sum[0] += f64::from(p.x);
            sum[1] += f64::from(p.y);
            sum[2] += f64::from(p.z);
        }
    }
    sum
}

/// Relative per-channel difference of two total triples.
fn relative_differences(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| ((a[k] - b[k]) / b[k]).abs())
}

/// Asserts every channel is within `tolerance`; on failure the message reports ALL channels
/// (not only the first failing one), so a run shows whether Z moves together with X.
pub(super) fn assert_channels_close(
    label: &str,
    (name_a, a): (&str, [f64; 3]),
    (name_b, b): (&str, [f64; 3]),
    tolerance: f64,
) {
    let rel = relative_differences(a, b);
    assert!(
        rel.iter().all(|r| *r <= tolerance),
        "{label}: {name_a} {a:?} vs {name_b} {b:?}; relative differences per channel \
         (X, Y, Z) {rel:.4?} (limit {tolerance})"
    );
}

pub(super) fn assert_close(label: &str, gpu: [f64; 3], cpu: [f64; 3]) {
    assert_channels_close(
        label,
        ("GPU", gpu),
        ("CPU", cpu),
        ZONED_GPU_VS_CPU_MEAN_REL_TOL,
    );
}

/// How far the totals of a stone and of its mirror-written twin (same physical stone, base and
/// zone materials swapped) may differ on ONE device. Both renders use the same sample
/// sequence, so only float-order effects of the swapped zone indices remain.
const MIRRORED_SELF_CONSISTENCY_REL_TOL: f64 = 0.01;

/// Segments per fixture in the kernel twin test.
const KERNEL_SEGMENTS: usize = 256;

/// The documented tolerance of the zone-kernel twin, in units of `f32::EPSILON` times the
/// segment length times the conditioning factor of the segment and zone, capped at
/// `GRAZING_FACTOR_CAP` (16), so the tolerance never exceeds 64 ulp of the segment, for every
/// fixture. The factor is `grazing_factor` (1 for every segment without a grazing prism cut)
/// plus `soft_sum_factor` (0 for a sharp kernel). The WGSL kernel is a function-by-function
/// port of `k32`; the allowed divergence is the shader compiler contracting `a * b + c` into
/// an fma and reassociating `r - side . q0`: a few eps of the largest term of that numerator.
/// It reaches a sharp cut point divided by `|side . qd|` (the grazing factor). On a soft
/// boundary it moves a breakpoint, which leaves the integral unchanged (the weight is flat at
/// the band edge) but changes the pieces, so each of the up to `soft_sum_nodes` adds into a
/// zone's fraction rounds differently, by at most half an ulp of that fraction (the soft sum
/// factor). The kernel calls no `sin` or `cos` (the host puts the prism side normals into the
/// zone table), so no trigonometry bound is left. The test prints the worst conditioned
/// ulp per fixture with its raw factor; a factor above the cap is judged under the capped
/// bound and its failure names the raw factor. Large ulp at a factor near 1 points to a twin
/// bug.
const KERNEL_TWIN_ULPS: f32 = 4.0;

/// A deterministic xorshift stream, so the segment set is the same on every run.
fn next_unit(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    // The top 24 bits are exact in f32.
    (*state >> 8) as f32 / 16_777_216.0
}

/// The segment seed of the fixture at `index` (image cases first, then the branch fixtures).
pub(super) fn fixture_seed(index: usize) -> u32 {
    0x9E37_79B9 ^ (u32::try_from(index).expect("few cases") + 1).wrapping_mul(0x85EB_CA6B)
}

pub(super) fn kernel_segments(seed: u32) -> Vec<ZoneEchoSegment> {
    let mut state = seed | 1;
    let point = |state: &mut u32| -> [f32; 4] {
        [
            next_unit(state).mul_add(7.0, -3.5),
            next_unit(state).mul_add(7.0, -3.5),
            next_unit(state).mul_add(7.0, -3.5),
            0.0,
        ]
    };
    let mut out = vec![
        // Degenerate (zero length), and the three axis-parallel chords through the origin.
        ZoneEchoSegment {
            from: [0.3, 0.2, 0.1, 0.0],
            to: [0.3, 0.2, 0.1, 0.0],
        },
        ZoneEchoSegment {
            from: [-4.0, 0.0, 0.0, 0.0],
            to: [4.0, 0.0, 0.0, 0.0],
        },
        ZoneEchoSegment {
            from: [0.0, -4.0, 0.0, 0.0],
            to: [0.0, 4.0, 0.0, 0.0],
        },
        ZoneEchoSegment {
            from: [0.0, 0.0, -4.0, 0.0],
            to: [0.0, 0.0, 4.0, 0.0],
        },
    ];
    while out.len() < KERNEL_SEGMENTS {
        let from = point(&mut state);
        let to = point(&mut state);
        out.push(ZoneEchoSegment { from, to });
    }
    out
}

/// Reads `const NAME: u32 = Nu;` out of WGSL source.
fn wgsl_u32(source: &str, name: &str) -> u32 {
    let needle = format!("const {name}: u32 = ");
    let start = source
        .find(&needle)
        .unwrap_or_else(|| panic!("{name} missing from the WGSL"))
        + needle.len();
    let end = source[start..].find("u;").expect("a u32 literal") + start;
    source[start..end]
        .trim()
        .parse()
        .expect("a decimal literal")
}

/// The 8-point Gauss-Legendre nodes (ascending) and weights, by Newton's method on `P8`.
fn gauss_legendre_8() -> ([f64; 8], [f64; 8]) {
    let mut nodes = [0.0_f64; 8];
    let mut weights = [0.0_f64; 8];
    for i in 0..8_u8 {
        let mut x = (std::f64::consts::PI * (f64::from(i) + 0.75) / 8.5).cos();
        let mut derivative = 1.0;
        for _ in 0..100 {
            let (mut previous, mut current) = (1.0, x);
            for k in 2..=8_u8 {
                let k = f64::from(k);
                let next =
                    (2.0_f64.mul_add(k, -1.0) * x).mul_add(current, -((k - 1.0) * previous)) / k;
                previous = current;
                current = next;
            }
            derivative = 8.0 * x.mul_add(current, -previous) / x.mul_add(x, -1.0);
            let step = current / derivative;
            x -= step;
            if step.abs() < 1e-15 {
                break;
            }
        }
        let at = 7 - usize::from(i);
        nodes[at] = x;
        weights[at] = 2.0 / (x.mul_add(-x, 1.0) * derivative * derivative);
    }
    (nodes, weights)
}

/// The zone limits and the quadrature of the WGSL kernel equal the host's, with no device: the
/// kernel twin test below runs only where an adapter exists.
#[test]
fn the_wgsl_zone_limits_and_quadrature_equal_the_host_ones() {
    const TABLE: &str = include_str!("../shaders/zoning/01_zone_table.wgsl");
    const KERNEL: &str = include_str!("../shaders/zoning/02_zone_kernel.wgsl");
    assert_eq!(wgsl_u32(TABLE, "ZONE_MAX") as usize, MAX_ZONES);
    // The length tables hold the base zone and every shaped zone, and every loop and
    // array size of the zone kernel and absorption names the constant.
    assert_eq!(wgsl_u32(TABLE, "ZONE_SLOTS") as usize, MAX_ZONES + 1);
    let absorption = include_str!("../shaders/zoning/03_zone_absorption.wgsl");
    for source in [KERNEL, absorption] {
        assert!(
            !source.contains("< 5u;") && !source.contains("array<f32, 5>"),
            "a zone table loop or array uses a bare 5 instead of ZONE_SLOTS"
        );
        assert!(source.contains("array<f32, ZONE_SLOTS>"));
    }
    // The zone table's side table holds every prism zone's sides, two to a 16-byte entry; the
    // kernel indexes it with the same half; the subdivision clamp never changes the host's value.
    assert_eq!(wgsl_u32(KERNEL, "ZONE_MAX_SIDES"), MAX_PRISM_SIDES);
    assert_eq!(MAX_PRISM_SIDES as usize / 2, ZONE_SIDE_VECS);
    assert!(TABLE.contains(&format!(
        "sides: array<vec4<f32>, {}>",
        MAX_ZONES * ZONE_SIDE_VECS
    )));
    assert!(KERNEL.contains("zi * (ZONE_MAX_SIDES / 2u) + k / 2u"));
    // The kernel takes no sine or cosine; the side normals come from the host.
    assert!(
        !KERNEL.contains("sin(") && !KERNEL.contains("cos("),
        "02_zone_kernel.wgsl calls sin or cos"
    );
    assert_eq!(wgsl_u32(KERNEL, "ZONE_MAX_SUBDIV"), 64);
    assert!(GPU_SOFT_SUBDIV <= wgsl_u32(KERNEL, "ZONE_MAX_SUBDIV"));
    // The breakpoint capacity of a soft boundary: both ends of the segment, and per zone two
    // spans, each cut twice, plus the mid-plane.
    assert_eq!(
        wgsl_u32(KERNEL, "ZONE_BP_CAP") as usize,
        2 + MAX_ZONES * (2 * SPAN_CAP * 2 + 1),
        "ZONE_BP_CAP follows the host's SPAN_CAP"
    );
    // The quadrature rule comes from the host table: the WGSL declares only the point count
    // and the `gauss` field, and the kernel reads that field. The Newton rule on P8 checks that
    // the host's f32 numbers are the Gauss-Legendre nodes and weights.
    let points = wgsl_u32(TABLE, "ZONE_GL_POINTS") as usize;
    assert_eq!(points, ZONE_GAUSS_POINTS);
    assert_eq!(points, ZoneKernelF32::GAUSS_NODES.len());
    assert_eq!(points, ZoneKernelF32::GAUSS_WEIGHTS.len());
    assert!(TABLE.contains("gauss: array<vec2<f32>, ZONE_GL_POINTS>"));
    assert!(KERNEL.contains("material.zones.gauss[g]"));
    assert!(
        !KERNEL.contains("ZONE_GL_X") && !KERNEL.contains("ZONE_GL_W"),
        "the kernel holds a literal copy of the quadrature"
    );
    let (nodes, weights) = gauss_legendre_8();
    for (kind, kernel, exact) in [
        ("node", ZoneKernelF32::GAUSS_NODES, &nodes[..]),
        ("weight", ZoneKernelF32::GAUSS_WEIGHTS, &weights[..]),
    ] {
        for (k, (want, exact)) in kernel.iter().zip(exact).enumerate() {
            assert!(
                (f64::from(*want) - exact).abs() < 1e-6,
                "{kind} {k}: {want} vs {exact}"
            );
        }
    }
}

/// The GPU zone kernel (`02_zone_kernel.wgsl`) against `ZoneKernelF32::lengths` (`k32`),
/// segment by segment, for the fixtures of `zoned_cases` (sharp and soft) and the extra
/// fixtures of the kernel's remaining branches (`kernel_branch_fixtures`): the twin claim as a
/// measured fact rather than an image-total statistic.
#[test]
fn the_gpu_zone_kernel_matches_the_f32_kernel_per_segment() {
    let test = "the_gpu_zone_kernel_matches_the_f32_kernel_per_segment";
    let Some(ctx) = crate::renderer::gpu::test_support::or_skip(test, GpuContext::acquire()) else {
        return;
    };
    let ulps = KERNEL_TWIN_ULPS;
    // Every fixture runs before the verdict, so one device run lists all differences.
    let mut failures: Vec<String> = Vec::new();
    let image_fixtures = ZonedImageCase::ALL
        .into_iter()
        .map(|case| (case.label(), case.zoning()));
    let branch_fixtures = kernel_branch_fixtures()
        .into_iter()
        .map(|fixture| (fixture.label, fixture.zoning));
    for (index, (label, zoning)) in image_fixtures.chain(branch_fixtures).enumerate() {
        let table = GpuZoneTable::encode(&zoning).expect("fixtures are GPU-renderable");
        let kernel = ZoneKernelF32::new(&zoning).expect("fixtures have no mesh shell");
        let segments = kernel_segments(fixture_seed(index));
        let gpu = run_zone_kernel_echo(&ctx, &table, &segments).expect("the zone kernel echo runs");
        assert_eq!(gpu.len(), segments.len(), "{label}");

        let export = kernel.export();
        let mut worst = 0.0f32;
        // The conditioning factor of the worst segment and zone (grazing plus soft sum).
        let mut worst_factor = f32::NAN;
        for (at, (segment, got)) in segments.iter().zip(&gpu).enumerate() {
            let from = Vec3::new(segment.from[0], segment.from[1], segment.from[2]);
            let to = Vec3::new(segment.to[0], segment.to[1], segment.to[2]);
            let want = kernel.lengths(from, to);
            let ends = (from.to_array(), to.to_array());
            let grazing = grazing_factor(&export, ends.0, ends.1);
            let len = (to - from).length();
            for z in 0..=MAX_ZONES {
                let factor = grazing + soft_sum_factor(&export, want[z], len, ulps);
                let ulp = twin_conditioned_ulp(ends, got[z], want[z], factor);
                if len > 0.0 && ulp > worst {
                    worst = ulp;
                    worst_factor = factor;
                }
                if let Some(failure) =
                    twin_difference_failure((label, at, z), ends, (got[z], want[z]), factor, ulps)
                {
                    failures.push(failure);
                }
            }
        }
        println!(
            "{label}: {} segments, worst GPU-vs-k32 difference {worst:.2} conditioned ulp of the \
             segment (its conditioning factor {worst_factor:.3})",
            segments.len()
        );
    }
    assert!(
        failures.is_empty(),
        "{} GPU-vs-k32 differences over the limit:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// A zoned stone renders on the GPU like it does on the CPU: whole-image and per-half
/// channel totals agree within [`ZONED_GPU_VS_CPU_MEAN_REL_TOL`], for sharp and soft zones of
/// every shape family.
#[test]
#[ignore = "over 60 s in retest step 02d; run on request: scripts/run_tests_on_request.sh"]
fn zoned_stones_render_on_the_gpu_like_on_the_cpu() {
    let Some(backend) = acquire_or_skip("zoned_stones_render_on_the_gpu_like_on_the_cpu") else {
        return;
    };
    let size = (48u32, 48u32);
    let width = size.0;
    let spp = 24;
    for case in ZonedImageCase::ALL {
        let material = case.material();
        assert!(material.gpu_supported(), "{}", case.label());
        let (outcome, gpu) = render_gpu(&backend, &material, size, spp);
        assert_eq!(outcome, GpuAccumulate::Done, "{}", case.label());
        let cpu = render_cpu(&material, size, spp);
        // Printed before the verdict, so "seed-twin renders agree tightly" is a measured number
        // per case (and a failing opal can be read against the diamonds that pass).
        let whole = 0..width;
        println!(
            "{}: whole-image GPU-vs-CPU relative differences (X, Y, Z) {:.4?}",
            case.label(),
            relative_differences(totals(&gpu, width, &whole), totals(&cpu, width, &whole))
        );
        for (suffix, columns) in [
            ("", 0..width),
            (" (left half)", 0..width / 2),
            (" (right half)", width / 2..width),
        ] {
            assert_close(
                &format!("{}{suffix}", case.label()),
                totals(&gpu, width, &columns),
                totals(&cpu, width, &columns),
            );
        }
    }
}

/// The bicolor fixture and its mirror (base and zone materials swapped, half-space normal
/// flipped) are the same physical stone, so each device must render them identically. Run on
/// the GPU and on the CPU separately, this decides where a GPU-vs-CPU bicolor disagreement
/// lives: a pair that disagrees with itself on one device means that device mishandles a
/// plane-crossing segment; both pairs consistent but GPU != CPU means a shared convention.
#[test]
fn a_bicolor_renders_the_same_whichever_half_is_the_base() {
    let Some(backend) = acquire_or_skip("a_bicolor_renders_the_same_whichever_half_is_the_base")
    else {
        return;
    };
    let size = (48u32, 48u32);
    let width = size.0;
    let spp = 24;
    let all = 0..width;
    let plain = ZonedImageCase::Bicolor.material();
    let mirrored = mirrored_bicolor_material();
    assert!(plain.gpu_supported() && mirrored.gpu_supported());

    let (outcome_a, gpu_plain) = render_gpu(&backend, &plain, size, spp);
    let (outcome_b, gpu_mirrored) = render_gpu(&backend, &mirrored, size, spp);
    assert_eq!(outcome_a, GpuAccumulate::Done);
    assert_eq!(outcome_b, GpuAccumulate::Done);
    let cpu_plain = render_cpu(&plain, size, spp);
    let cpu_mirrored = render_cpu(&mirrored, size, spp);

    let gpu_pair = (
        totals(&gpu_plain, width, &all),
        totals(&gpu_mirrored, width, &all),
    );
    let cpu_pair = (
        totals(&cpu_plain, width, &all),
        totals(&cpu_mirrored, width, &all),
    );
    println!(
        "bicolor totals (X, Y, Z): GPU {:?} / mirrored {:?}; CPU {:?} / mirrored {:?}",
        gpu_pair.0, gpu_pair.1, cpu_pair.0, cpu_pair.1
    );
    // Both devices are checked before either verdict, so one run reports both pairs.
    let gpu_rel = relative_differences(gpu_pair.1, gpu_pair.0);
    let cpu_rel = relative_differences(cpu_pair.1, cpu_pair.0);
    let tol = MIRRORED_SELF_CONSISTENCY_REL_TOL;
    let gpu_ok = gpu_rel.iter().all(|r| *r <= tol);
    let cpu_ok = cpu_rel.iter().all(|r| *r <= tol);
    assert!(
        gpu_ok && cpu_ok,
        "mirrored bicolor self-consistency (limit {tol}): GPU pair differs per channel by \
         {gpu_rel:.4?} ({}), CPU pair by {cpu_rel:.4?} ({})",
        if gpu_ok { "consistent" } else { "INCONSISTENT" },
        if cpu_ok { "consistent" } else { "INCONSISTENT" },
    );
}

/// A zoned host that also holds a Bragg domain structure (the bicolor opal) renders on the GPU
/// like on the CPU, whole image and each half (`bounce_scatter_sample_zoned_bragg` against
/// `maybe_scatter_oriented_zoned_bragg`). The structure must show: the structured stone differs
/// from the same stone without it on the CPU.
#[test]
#[ignore = "over 60 s in retest step 02d; run on request: scripts/run_tests_on_request.sh"]
fn a_zoned_opal_renders_on_the_gpu_like_on_the_cpu() {
    let Some(backend) = acquire_or_skip("a_zoned_opal_renders_on_the_gpu_like_on_the_cpu") else {
        return;
    };
    let size = (48u32, 48u32);
    let width = size.0;
    let spp = 24;
    let material = zoned_opal_material();
    assert!(material.gpu_supported());
    let (outcome, gpu) = render_gpu(&backend, &material, size, spp);
    assert_eq!(outcome, GpuAccumulate::Done);
    let cpu = render_cpu(&material, size, spp);
    // The same stone without its structure, on both devices, rendered and printed BEFORE any
    // verdict: a GPU total that matches the plain stone instead of the structured CPU stone
    // says the structure is inert on the GPU.
    let plain_material = zoned_opal_material().with_inclusions(InclusionSet::EMPTY);
    let plain = render_cpu(&plain_material, size, spp);
    let (plain_outcome, plain_gpu) = render_gpu(&backend, &plain_material, size, spp);
    assert_eq!(plain_outcome, GpuAccumulate::Done);
    for (suffix, columns) in [
        ("", 0..width),
        (" (left half)", 0..width / 2),
        (" (right half)", width / 2..width),
    ] {
        println!(
            "zoned opal{suffix} totals (X, Y, Z): GPU {:?} vs CPU {:?}; without structure: \
             GPU {:?} vs CPU {:?}",
            totals(&gpu, width, &columns),
            totals(&cpu, width, &columns),
            totals(&plain_gpu, width, &columns),
            totals(&plain, width, &columns),
        );
    }
    for (suffix, columns) in [
        ("", 0..width),
        (" (left half)", 0..width / 2),
        (" (right half)", width / 2..width),
    ] {
        assert_close(
            &format!("zoned opal{suffix}"),
            totals(&gpu, width, &columns),
            totals(&cpu, width, &columns),
        );
    }
    assert_ne!(
        totals(&cpu, width, &(0..width)),
        totals(&plain, width, &(0..width)),
        "the structure must change the zoned opal's render"
    );
}

/// Precious Opal (White) with its default play-of-color structure and NO zones renders on the
/// GPU like on the CPU under the Daylight studio (`bragg_track` against
/// `maybe_scatter_oriented_bragg`). The Tier 3 comparison of this stone runs under the HDR map
/// only, and only in the GPU harness, so without this test the shared Bragg route is never
/// compared under the studio by `cargo test`.
#[test]
fn an_unzoned_opal_renders_on_the_gpu_like_on_the_cpu() {
    let Some(backend) = acquire_or_skip("an_unzoned_opal_renders_on_the_gpu_like_on_the_cpu")
    else {
        return;
    };
    let size = (48u32, 48u32);
    let width = size.0;
    let spp = 24;
    let name = "Precious Opal (White)";
    let material = GemMaterial::by_name(name)
        .expect("the opal is a built-in material")
        .with_structure_spec(
            &StructureSpec::default_for(name).expect("the opal has a default structure"),
        );
    assert!(material.gpu_supported());
    let (outcome, gpu) = render_gpu(&backend, &material, size, spp);
    assert_eq!(outcome, GpuAccumulate::Done);
    let cpu = render_cpu(&material, size, spp);
    let halves = [
        ("", 0..width),
        (" (left half)", 0..width / 2),
        (" (right half)", width / 2..width),
    ];
    for (suffix, columns) in halves.clone() {
        println!(
            "unzoned opal{suffix} totals (X, Y, Z): GPU {:?} vs CPU {:?}",
            totals(&gpu, width, &columns),
            totals(&cpu, width, &columns),
        );
    }
    for (suffix, columns) in halves {
        assert_close(
            &format!("unzoned opal{suffix}"),
            totals(&gpu, width, &columns),
            totals(&cpu, width, &columns),
        );
    }
}

/// The zoned opal with every domain switched off (coverage 0) renders on the GPU like on the
/// CPU: the stochastic zoned absorption through `bounce_scatter_sample_zoned_bragg` with every
/// null weight exactly 1, without any reflection. Together with the two tests above it says
/// which half of the zoned Bragg route a GPU-vs-CPU gap sits in.
#[test]
#[ignore = "over 60 s in retest step 02d; run on request: scripts/run_tests_on_request.sh"]
fn a_zoned_opal_without_reflections_renders_on_the_gpu_like_on_the_cpu() {
    let Some(backend) =
        acquire_or_skip("a_zoned_opal_without_reflections_renders_on_the_gpu_like_on_the_cpu")
    else {
        return;
    };
    let size = (48u32, 48u32);
    let width = size.0;
    let spp = 24;
    let inert = StructureSpec {
        coverage: 0.0,
        ..StructureSpec::default_for("Precious Opal (White)")
            .expect("the opal has a default structure")
    };
    let material = zoned_opal_material().with_structure_spec(&inert);
    assert!(material.gpu_supported());
    let (outcome, gpu) = render_gpu(&backend, &material, size, spp);
    assert_eq!(outcome, GpuAccumulate::Done);
    let cpu = render_cpu(&material, size, spp);
    let halves = [
        ("", 0..width),
        (" (left half)", 0..width / 2),
        (" (right half)", width / 2..width),
    ];
    for (suffix, columns) in halves.clone() {
        println!(
            "zoned opal, coverage 0{suffix} totals (X, Y, Z): GPU {:?} vs CPU {:?}",
            totals(&gpu, width, &columns),
            totals(&cpu, width, &columns),
        );
    }
    for (suffix, columns) in halves {
        assert_close(
            &format!("zoned opal, coverage 0{suffix}"),
            totals(&gpu, width, &columns),
            totals(&cpu, width, &columns),
        );
    }
}

/// Diagnosis of the GPU-vs-CPU gap of `a_zoned_opal_renders_on_the_gpu_like_on_the_cpu`: prints,
/// for four opals and two structure-free controls, the per-sample XYZ totals of both devices at
/// 24 and at 96 samples per pixel and their ratio, then the within-side ratios B/A, C/D and
/// A/plain per device. It asserts nothing and changes no tolerance.
///
/// Reading the table: a ratio that moves between 24 and 96 spp is sampling noise. Coverage 0
/// switches the reflections off, so only the tracking loop and the zoned estimator run. A
/// ratio near 1 at coverage 0 and far from 1 at coverage 0.8 puts the gap in the reflection.
/// A gap at coverage 0 too puts it in the zoned estimator or the routing. A gap in the
/// unzoned rows puts it in the Bragg estimator.
#[test]
#[ignore = "diagnostic: prints a GPU/CPU table for six opals, asserts nothing"]
fn zoned_opal_gap_diagnosis() {
    let Some(backend) = acquire_or_skip("zoned_opal_gap_diagnosis") else {
        return;
    };
    let size = (48u32, 48u32);
    let width = size.0;
    let all = 0..width;
    let name = "Precious Opal (White)";
    let reflecting = StructureSpec::default_for(name).expect("the opal has a default structure");
    let inert = StructureSpec {
        coverage: 0.0,
        ..reflecting
    };
    let unzoned = |spec: &StructureSpec| {
        GemMaterial::by_name(name)
            .expect("the opal is a built-in material")
            .with_structure_spec(spec)
    };
    let cases = [
        (
            "zoned opal, coverage 0.8",
            zoned_opal_material().with_structure_spec(&reflecting),
        ),
        (
            "zoned opal, coverage 0 (no reflections)",
            zoned_opal_material().with_structure_spec(&inert),
        ),
        ("unzoned opal, coverage 0.8", unzoned(&reflecting)),
        ("unzoned opal, coverage 0", unzoned(&inert)),
        // Controls without any structure: the zoned opal's deterministic zoned absorption
        // (the zoned-diamond pipeline, for the opal's own index and bands), and the bare opal
        // host (no zones, no structure). A gap here too puts it in the host under the studio,
        // not in the Bragg or zoned-scatter route.
        (
            "zoned opal, no structure (plain)",
            zoned_opal_material().with_inclusions(InclusionSet::EMPTY),
        ),
        (
            "bare opal host",
            GemMaterial::by_name(name)
                .expect("the opal is a built-in material")
                .with_inclusions(InclusionSet::EMPTY),
        ),
    ];
    let spps = [24u32, 96];
    // means[case][spp index] = (GPU per-sample XYZ, CPU per-sample XYZ).
    let mut means = Vec::with_capacity(cases.len());
    for (label, material) in &cases {
        assert!(material.gpu_supported(), "{label}");
        let mut per_spp = Vec::with_capacity(spps.len());
        for spp in spps {
            let (outcome, gpu) = render_gpu(&backend, material, size, spp);
            assert_eq!(outcome, GpuAccumulate::Done, "{label}");
            let cpu = render_cpu(material, size, spp);
            let per_sample = f64::from(spp);
            let gpu_mean = totals(&gpu, width, &all).map(|v| v / per_sample);
            let cpu_mean = totals(&cpu, width, &all).map(|v| v / per_sample);
            let ratio = [0, 1, 2].map(|k| gpu_mean[k] / cpu_mean[k]);
            println!(
                "{label}, {spp} spp: GPU per sample {gpu_mean:.1?}, CPU per sample \
                 {cpu_mean:.1?}, GPU/CPU (X, Y, Z) {ratio:.4?}"
            );
            per_spp.push((gpu_mean, cpu_mean));
        }
        means.push(per_spp);
    }
    // Within-side ratios from the same renders: on a correct device B/A, C/D and A/plain are
    // definite numbers both devices must agree on, so the device whose ratio departs from the
    // other's names the suspect side (rows: 0 = B zoned 0.8, 1 = A zoned 0, 2 = C unzoned 0.8,
    // 3 = D unzoned 0, 4 = plain).
    let ratio_of = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|k| a[k] / b[k]);
    for (si, spp) in spps.iter().enumerate() {
        for (name_ab, top, bottom) in [("B/A", 0, 1), ("C/D", 2, 3), ("A/plain", 1, 4)] {
            let (gpu_top, cpu_top) = means[top][si];
            let (gpu_bottom, cpu_bottom) = means[bottom][si];
            println!(
                "{spp} spp, {name_ab} (X, Y, Z): GPU {:.4?}, CPU {:.4?}",
                ratio_of(gpu_top, gpu_bottom),
                ratio_of(cpu_top, cpu_bottom)
            );
        }
    }
}
