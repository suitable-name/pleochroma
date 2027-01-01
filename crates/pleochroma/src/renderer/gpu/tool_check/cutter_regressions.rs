//! Dispatch the same independent geometric oracles through the production shader.

use super::{ProbeCase, ProbeOut, ToolProbe};
use crate::{
    geometry::tool::cutter_regressions::{
        axial_rays, carve_fixtures, cube, cylinder_normal_fixture, profiles, root_fixtures,
        sections,
    },
    optics::raytracer::Ray,
    renderer::gpu::test_support::context_or_skip,
};
use glam::Vec3;

#[test]
fn gpu_coincident_csg_occupancy_and_lost_exit_match_open_span_oracle() {
    let Some(ctx) =
        context_or_skip("gpu_coincident_csg_occupancy_and_lost_exit_match_open_span_oracle")
    else {
        return;
    };
    let probe = ToolProbe::new(&ctx);
    let planes = cube();
    let rays: Vec<_> = axial_rays().collect();
    for scene in carve_fixtures() {
        for recover in [false, true] {
            let cases: Vec<_> = rays
                .iter()
                .copied()
                .map(|ray| {
                    if recover {
                        ProbeCase::lost_exit(ray)
                    } else {
                        ProbeCase::intersect(ray)
                    }
                })
                .collect();
            let results = probe
                .run(&planes, &scene.tools, &cases)
                .expect("carve probe");
            assert_eq!(results.len(), rays.len());
            for (&ray, got) in rays.iter().zip(results) {
                let want = scene.expected(ray, recover);
                assert_eq!(
                    got.a[0],
                    if want.is_some() { 1.0 } else { 0.0 },
                    "{ray:?}, recovery={recover}, tools {:?}",
                    scene.tools
                );
                if let Some(want) = want {
                    let context = || {
                        format!(
                            "{ray:?}, recovery={recover}, tools {:?}, want {want:?}, got {:?}",
                            scene.tools, got.a,
                        )
                    };
                    assert_eq!(
                        got.a[2],
                        [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0][want.facet],
                        "facet: {}",
                        context()
                    );
                    assert_eq!(
                        got.a[3],
                        if want.entering { 1.0 } else { 2.0 },
                        "side: {}",
                        context()
                    );
                    let normal = Vec3::new(got.b[0], got.b[1], got.b[2]);
                    assert!(
                        normal.distance(want.normal) < 1e-6,
                        "normal {normal:?}: {}",
                        context()
                    );
                    assert!(
                        (got.a[1] - want.t).abs() <= 2.0 * f32::EPSILON * want.t.abs(),
                        "t: {}",
                        context()
                    );
                }
            }
        }
    }
}

/// The compensated carve arithmetic of `10b_concave_carve.wgsl` lost every low word on
/// RADV/ACO (NIR folded the two-sum and the `fma` error term to 0), so the cutter roots were
/// plain f32. Runs `ct_sum`, `ct_mul` and `ct_sqrt` (the text before `struct CtVec`) on runtime
/// inputs, with `CT_OPAQUE_ZERO` set by `ct_opaque_init` as production does, and checks each low
/// word against the f64 truth.
#[test]
fn compensated_carve_arithmetic_keeps_its_low_words_on_the_gpu() {
    use crate::renderer::gpu::compute;

    let Some(ctx) = context_or_skip("compensated_carve_arithmetic_keeps_its_low_words_on_the_gpu")
    else {
        return;
    };
    let carve = include_str!("../../shaders/transport_physics/10b_concave_carve.wgsl");
    let (arith, _) = carve.split_once("struct CtVec {").expect("10b has CtVec");
    let entry = "zz_ct_arith";
    let source = format!(
        "{arith}\n@group(0) @binding(0) var<storage, read> zz_in: array<f32>;\n\
         @group(0) @binding(1) var<storage, read_write> zz_out: array<f32>;\n\
         @compute @workgroup_size(1)\n\
         fn {entry}() {{\n\
             ct_opaque_init(bitcast<u32>(zz_in[5]));\n\
             let s = ct_sum(zz_in[0], zz_in[1]);\n\
             let w = CtWide(zz_in[2], 0.0);\n\
             let m = ct_mul(w, w);\n\
             let q = ct_sqrt(CtWide(zz_in[3], 0.0));\n\
             let r = ct_sqrt(CtWide(zz_in[4], 0.0));\n\
             let v = ct_div(ct_wide(zz_in[0]), ct_wide(zz_in[6]));\n\
             zz_out[0] = s.x; zz_out[1] = s.y; zz_out[2] = m.x; zz_out[3] = m.y;\n\
             zz_out[4] = q.x; zz_out[5] = q.y; zz_out[6] = r.x; zz_out[7] = r.y;\n\
             zz_out[8] = v.x; zz_out[9] = v.y;\n\
         }}\n"
    );
    let inputs = [
        1.0_f32,
        1e-9,
        1.0 + 2.0_f32.powi(-23),
        2.0_f32.powi(-50),
        2.0,
        0.0,
        3.0,
    ];
    let device = &ctx.device;
    let pipe = compute::create_compute_pipeline(device, entry, &source, entry);
    let input = compute::upload(device, "zz in", &inputs, wgpu::BufferUsages::STORAGE);
    let out = compute::zeroed_buffer::<f32>(
        device,
        "zz out",
        10,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let group = compute::bind_buffers(device, entry, &pipe, &[(0, &input), (1, &out)]);
    compute::dispatch_and_wait(device, &ctx.queue, &pipe, &group, (1, 1, 1))
        .expect("ct arith dispatch");
    let got: Vec<f32> = ctx
        .checked_readback(&out, 10, entry)
        .expect("ct arith results");
    let [one, tiny, near_one, perfect_square, two, _, three] = inputs.map(f64::from);
    // ct_sum and ct_mul are error-free: the low word is exactly the rounding error of the head.
    // The exact low word of a two-sum is `(one - head) + tiny`: `one - head` is exact, and adding
    // the f32 `tiny` is exact in f64. (`one + tiny - head` is not: `1.0 + 1e-9` already rounds in f64.)
    let sum_low = (one - f64::from(got[0])) + tiny;
    assert_eq!(
        f64::from(got[1]),
        sum_low,
        "ct_sum(1.0, 1e-9) low word, gpu {got:?}"
    );
    let mul_low = f64::mul_add(near_one, near_one, -f64::from(got[2]));
    assert_eq!(
        f64::from(got[3]),
        mul_low,
        "ct_mul((1+2^-23)^2) low word, gpu {got:?}"
    );
    // 2^-50 is a perfect square: head 2^-25, low 0.
    assert_eq!(
        (f64::from(got[4]), got[5]),
        (perfect_square.sqrt(), 0.0),
        "ct_sqrt(2^-50), gpu {got:?}"
    );
    // sqrt(2) is not: the low word is the head's error to within one ulp of itself.
    let sqrt_low = two.sqrt() - f64::from(got[6]);
    assert!(
        sqrt_low != 0.0
            && (f64::from(got[7]) - sqrt_low).abs() <= sqrt_low.abs() * f64::from(f32::EPSILON),
        "ct_sqrt(2.0) low word {}, expected {sqrt_low}",
        got[7]
    );
    // 1/3: the head is the f32 quotient, the low word its error to within one ulp of itself.
    let div_low = one / three - f64::from(got[8]);
    assert!(
        div_low != 0.0
            && (f64::from(got[9]) - div_low).abs() <= div_low.abs() * f64::from(f32::EPSILON),
        "ct_div(1, 3) low word {}, expected {div_low}, gpu {got:?}",
        got[9]
    );
}

fn probe_interval(out: ProbeOut) -> Option<(f64, f64)> {
    assert!(out.a[0] == 0.0 || out.a[0] == 1.0);
    (out.a[0] == 1.0).then(|| {
        (
            f64::from(out.a[1]) + f64::from(out.b[0]),
            f64::from(out.a[2]) + f64::from(out.b[1]),
        )
    })
}

#[test]
fn gpu_conditioned_cutter_roots_match_independent_local_geometry() {
    let Some(ctx) =
        context_or_skip("gpu_conditioned_cutter_roots_match_independent_local_geometry")
    else {
        return;
    };
    let probe = ToolProbe::new(&ctx);
    let planes = cube();
    // Batch the scenarios in a single real dispatch. Tools are packed together,
    // with an explicit index so each interval probe selects exactly one.
    let fixtures = root_fixtures();
    let tools: Vec<_> = fixtures.iter().map(|case| case.tool).collect();
    let cases: Vec<_> = fixtures
        .iter()
        .enumerate()
        .map(|(i, case)| ProbeCase::interval(case.ray, u32::try_from(i).unwrap()))
        .collect();
    let answers = probe
        .run(&planes, &tools, &cases)
        .expect("direct cutter intervals");
    assert_eq!(answers.len(), fixtures.len());
    for (out, case) in answers.into_iter().zip(fixtures) {
        let got = probe_interval(out);
        assert_eq!(
            got.is_some(),
            case.span.is_some(),
            "{:?} {:?}",
            case.tool,
            case.ray
        );
        if let (Some((a, b)), Some((lo, hi))) = (got, case.span) {
            // The interval is reconstructed from both f32 words. The error
            // budget is small relative to the smallest physical chord.
            let tolerance = 3e-9 * case.error_scale(lo, hi, 0.01);
            assert!(
                (a - lo).abs() <= tolerance && (b - hi).abs() <= tolerance,
                "{:?} {:?}: {a}..{b}, expected {lo}..{hi}",
                case.tool,
                case.ray
            );
        }
    }
}

#[test]
fn gpu_conditioned_cutter_side_and_cap_resolve_to_the_physical_normal() {
    let Some(ctx) =
        context_or_skip("gpu_conditioned_cutter_side_and_cap_resolve_to_the_physical_normal")
    else {
        return;
    };
    let probe = ToolProbe::new(&ctx);
    let planes = cube().map(|p| crate::geometry::GpuFacetPlane { d: -2.0, ..p });
    let (tool, rays) = cylinder_normal_fixture();
    let cases = rays.map(|(ray, _, _)| ProbeCase::intersect(ray));
    let out = probe
        .run(&planes, &[tool], &cases)
        .expect("side and cap transitions");
    assert_eq!(out.len(), cases.len());
    for (out, (_, t, normal)) in out.into_iter().zip(rays) {
        assert_eq!((out.a[0], out.a[2], out.a[3]), (1.0, 6.0, 1.0));
        assert!((out.a[1] - t).abs() <= 2.0 * f32::EPSILON);
        let got = Vec3::new(out.b[0], out.b[1], out.b[2]);
        assert!(got.distance(normal) <= 1e-6);
    }
}

#[test]
fn gpu_axial_cutter_envelope_matches_the_maximum_over_translations() {
    let Some(ctx) =
        context_or_skip("gpu_axial_cutter_envelope_matches_the_maximum_over_translations")
    else {
        return;
    };
    let probe = ToolProbe::new(&ctx);
    let planes = cube();
    let tools = profiles();
    let mut cases = Vec::new();
    let mut expected = Vec::new();
    for (index, tool) in tools.iter().enumerate() {
        let index = u32::try_from(index).unwrap();
        for (z, radius) in sections(tool) {
            let origin = Vec3::Z * (tool.axis[2] * z);
            cases.push(ProbeCase::interval(
                Ray {
                    origin,
                    dir: Vec3::X,
                },
                index,
            ));
            expected.push(radius.filter(|&r| r > 0.0));
        }
    }
    let results = probe
        .run(&planes, &tools, &cases)
        .expect("axial cutter sections");
    assert_eq!(results.len(), expected.len());
    for (out, want) in results.into_iter().zip(expected) {
        let got = probe_interval(out);
        assert_eq!(got.is_some(), want.is_some());
        if let (Some((lo, hi)), Some(want)) = (got, want) {
            assert!((lo + want).abs().max((hi - want).abs()) <= 2e-7);
        }
    }
    let section = ProbeCase::surface(Vec3::new(1.75, 0.0, 0.5), 0);
    let out = probe
        .run(&planes, &tools, &[section])
        .expect("real envelope side")[0];
    assert_eq!(out.a[0], 1.0);
    assert!(out.a[1].abs() < 1e-7);
    let actual = Vec3::new(out.b[0], out.b[1], out.b[2]);
    assert!(actual.distance(Vec3::new(1.0, 0.0, -1.0).normalize()) <= 1e-6);
}
