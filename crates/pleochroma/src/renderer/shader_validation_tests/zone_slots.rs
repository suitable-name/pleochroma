//! The zone rules: table values bounding loops are clamped to the CPU
//! limits, the zone totals run over the slot constant, the scatter tables are private and the
//! kernel takes its prism sides from the table. They are read from the validated IR of each unit
//! (`zone_ir`), and the mutations below show that they follow the code and not its spelling.
//! The mutations are located by the spans of that IR (`edit`), the slot loops are broken and run
//! in `loops`.
//! Behaviour twin of the side normals:
//! `gpu_backend::zoned_tests::the_gpu_zone_kernel_matches_the_f32_kernel_per_segment`.
//!
//! This is a child of `shader_validation_tests`.

mod edit;
mod eval;
mod loops;

use naga::{Expression, MathFunction};

use self::edit::Unit;
use super::zone_ir;
use crate::shader_fixtures::shader_test_source;

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
const EXTEND_SCATTER: &str = include_str!("../shaders/transport_bounce/08b_extend_scatter.wgsl");

fn megakernel(source: &str) -> Result<(), String> {
    zone_ir::check("zoned megakernel", source, "transport_main", true)
}

fn zoned_absorb(source: &str) -> Result<(), String> {
    zone_ir::check("zoned absorb kernel", source, "ew_zoned_absorb", false)
}

/// `source` with the clamp of the zone count in `zone_lengths_local` written as `spelled`.
fn with_clamp(source: &str, spelled: &str) -> String {
    let unit = Unit::new(source);
    let clamp = unit.expression("zone_lengths_local", |_, function, handle| {
        matches!(
            function.expressions[handle],
            Expression::Math {
                fun: MathFunction::Min,
                ..
            }
        )
    });
    unit.replaced(&[(unit.whole_call(&clamp), spelled)])
}

/// `source` with `text` as the first statements of `function`.
fn with_first_statements(source: &str, function: &str, text: &str) -> String {
    let unit = Unit::new(source);
    let at = unit.body_start(function);
    unit.replaced(&[(at..at, text)])
}

#[test]
fn the_zone_rules_hold_in_the_megakernel_and_the_zoned_absorb_kernel() {
    assert_eq!(
        megakernel(shader_test_source!("spectral_transport.generated.wgsl")),
        Ok(())
    );
    assert_eq!(
        zoned_absorb(shader_test_source!("ew_zoned_absorb.generated.wgsl")),
        Ok(())
    );
}

/// Another spelling of a bound, an old expression kept
/// in a comment and a shadowing declaration elsewhere pass; fails when a rule scans the text.
#[test]
fn equivalent_spelling_passes_the_zone_rules() {
    let unit = shader_test_source!("ew_zoned_absorb.generated.wgsl");
    let spelled = with_clamp(
        unit,
        "min( /* was: min(n, ZONE_MAX) */ ZONE_MAX ,\n        material . zones . header . zone_count )",
    );
    assert_eq!(zoned_absorb(&spelled), Ok(()));
    let shadowed = with_first_statements(unit, "zone_to_local", " let ZONE_MAX = 9u;");
    assert_eq!(zoned_absorb(&shadowed), Ok(()));
}

/// A changed bound (the old expression left in a
/// comment), a bound shadowed in scope, a literal slot and another loop limit each fail with a
/// rule's message in a unit that still validates.
#[test]
fn a_changed_bound_or_access_fails_the_zone_rules() {
    let unit = shader_test_source!("ew_zoned_absorb.generated.wgsl");
    let unclamped = with_clamp(
        unit,
        "/* min(material.zones.header.zone_count, ZONE_MAX) */ material.zones.header.zone_count",
    );
    let shadowed = with_first_statements(unit, "zone_lengths_local", " let ZONE_MAX = 9u;");
    for source in [unclamped, shadowed] {
        let refused = zoned_absorb(&source).expect_err("the bound changed");
        assert!(
            refused.contains("`material.zones.header.zone_count` unclamped"),
            "{refused}"
        );
    }
    let total = Unit::new(unit);
    let read = total.expression("zone_len_total", |_, function, handle| {
        matches!(function.expressions[handle], Expression::Access { .. })
    });
    let last_slot = total.replaced(&[(read, "ZONE_LEN[4]")]);
    let refused = zoned_absorb(&last_slot).expect_err("a literal slot");
    assert!(refused.contains("by the literal slot 4"), "{refused}");
    let trigonometry = with_first_statements(unit, "zone_side", " let angle = sin(f32(k));");
    let refused = zoned_absorb(&trigonometry).expect_err("a sine");
    assert!(refused.contains("`zone_side` takes a sine"), "{refused}");
    let kernel = Unit::new(shader_test_source!("spectral_transport.generated.wgsl"));
    let condition = kernel.slot_condition("zoned_weighted_rate");
    let short_loop = kernel.replaced(&[(condition, "j < ZONE_MAX")]);
    let refused = megakernel(&short_loop).expect_err("a short loop");
    assert!(refused.contains("zoned_weighted_rate"), "{refused}");
}

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
const FLIGHT_ECHO_ENTRY: &str = r"
const NUM_CHANNELS: u32 = 8u;

@compute @workgroup_size(64)
fn flight_echo(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= arrayLength(&segments)) {
        return;
    }
    let seg = segments[i];
    for (var k = 0u; k < NUM_CHANNELS; k = k + 1u) {
        ZONE_SCATTER_SIGMA_S[k] = 0.0;
    }
    for (var k = 0u; k < ZONE_SCATTER_SLOTS; k = k + 1u) {
        ZONE_SCATTER_ALPHA[k] = 0.0;
    }
    ZONE_SCATTER_ALPHA[8u] = seg.b.w;
    ZONE_SCATTER_ALPHA[9u] = seg.b.w * 0.5;
    let delta = seg.b.xyz - seg.a.xyz;
    let hit_t = length(delta);
    let p = zoned_scatter_profile(seg.a.xyz, delta / hit_t, hit_t, 1.0);
    let full = ZONE_FLIGHT_PREFIX[p.cuts - 1u];
    let t = zoned_hero_free_flight(p, hit_t, seg.a.w);
    let at = i * 8u;
    lengths_out[at] = t;
    lengths_out[at + 1u] = zoned_weighted_rate(full, 0u) * p.length_mm;
    lengths_out[at + 2u] = full.shapes.x * p.length_mm;
    lengths_out[at + 3u] = full.base * p.length_mm;
    if (seg.a.w < lengths_out[at + 1u]) {
        lengths_out[at + 4u] = ZONE_SCATTER_SIGMA_T_LOCAL[0];
        lengths_out[at + 5u] = ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FREE * 8u];
        lengths_out[at + 6u] = ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FREE * 8u + 1u];
        lengths_out[at + 7u] = ZONE_SCATTER_SIGMA_T_LOCAL[1];
    }
}
";

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
fn run_zone_flight_echo(
    ctx: &crate::renderer::gpu::GpuContext,
    shape: crate::optics::zoning::ZoneShape,
    softness: f32,
    segments: &[crate::renderer::gpu::layout_check::ZoneEchoSegment],
) -> Vec<[f32; 8]> {
    use crate::{
        optics::{
            absorption::AbsorptionTensor,
            zoning::{Zone, ZoneAbsorption, ZonedAbsorption},
        },
        renderer::{buffers::GpuZoneTable, gpu::compute},
    };
    let clear = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));
    let mut zoning = ZonedAbsorption::new(clear.clone());
    zoning.zones.push(Zone {
        shape,
        absorption: clear,
    });
    zoning.boundary_softness_mm = softness;
    let table = GpuZoneTable::encode(&zoning).expect("GPU-compatible test zoning");
    let echo = include_str!(concat!(env!("OUT_DIR"), "/zone_kernel_echo.generated.wgsl"));
    // The existing echo supplies the exact production table transforms and
    // kernel declarations. Extract only the transport flight's dependency-free
    // portion, preserving its standalone WGSL source verbatim.
    let globals = EXTEND_SCATTER
        .split_once("const ZONE_SCATTER_SLOTS")
        .expect("flight globals")
        .1
        .split_once("// The scattering coefficients of the segment")
        .expect("flight globals end")
        .0;
    let profile = EXTEND_SCATTER
        .split_once("struct ZoneFlightMass")
        .expect("flight profile")
        .1
        .split_once("// oriented_zoned::maybe_scatter_oriented_zoned:")
        .expect("flight profile end")
        .0;
    let source = format!(
        "{echo}\nconst ZONE_SCATTER_SLOTS{globals}\nstruct ZoneFlightMass{profile}\n{FLIGHT_ECHO_ENTRY}"
    );
    let pipeline =
        compute::create_compute_pipeline(&ctx.device, "zone flight echo", &source, "flight_echo");
    let layout = compute::upload(
        &ctx.device,
        "zone flight table",
        &[table],
        wgpu::BufferUsages::STORAGE,
    );
    let input = compute::upload(
        &ctx.device,
        "zone flight rays",
        segments,
        wgpu::BufferUsages::STORAGE,
    );
    let output = compute::upload(
        &ctx.device,
        "zone flight results",
        &vec![[f32::NAN; 8]; segments.len()],
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let bind = compute::bind_buffers(
        &ctx.device,
        "zone flight echo bindings",
        &pipeline,
        &[(0, &layout), (1, &input), (2, &output)],
    );
    let groups = u32::try_from(segments.len().div_ceil(64)).expect("fixture count");
    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind, (groups, 1, 1))
        .expect("flight echo dispatch");
    ctx.checked_readback(&output, segments.len(), "flight_echo")
        .expect("flight echo results")
}

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
#[test]
fn wgsl_thin_layer_preserves_companion_depth_when_position_rounds_to_the_boundary() {
    use crate::{
        optics::zoning::ZoneShape,
        renderer::gpu::{layout_check::ZoneEchoSegment, test_support::context_or_skip},
    };
    let Some(ctx) = context_or_skip(
        "wgsl_thin_layer_preserves_companion_depth_when_position_rounds_to_the_boundary",
    ) else {
        return;
    };
    let shape = ZoneShape::Slab {
        normal: glam::DVec3::X,
        offset_min: 8192.0,
        offset_max: 8194.0,
    };
    for (origin, end, expected_t) in [(0.0, 16384.0, 8192.0), (16384.0, 0.0, 8190.0)] {
        let segments = [0.25, 1.5, 5.0].map(|tau| ZoneEchoSegment {
            from: [origin, 0.0, 0.0, tau],
            to: [end, 0.0, 0.0, 1e6],
        });
        let result = run_zone_flight_echo(&ctx, shape.clone(), 0.0, &segments);
        for (row, segment) in result.iter().zip(segments) {
            assert!(
                row.iter().all(|v| v.is_finite()),
                "unwritten result: {row:?}"
            );
            let tau = segment.from[3];
            assert_eq!(row[0], expected_t);
            assert!((row[1] - 2e6).abs() < 0.5);
            assert!((row[2] - 2.0).abs() < 1e-5);
            assert_eq!(row[4], 1e6);
            assert!((row[5] - tau).abs() < 1e-5);
            assert!(tau.mul_add(-0.5, row[6]).abs() < 1e-5);
            assert_eq!(row[7], 5e5);
        }
    }
    crate::renderer::gpu::test_support::report_signoff_reached();
}

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
#[test]
fn wgsl_annular_boundary_runs_own_the_same_slots_as_the_point_rule() {
    use crate::{
        optics::zoning::ZoneShape,
        renderer::gpu::{layout_check::ZoneEchoSegment, test_support::context_or_skip},
    };
    let Some(ctx) =
        context_or_skip("wgsl_annular_boundary_runs_own_the_same_slots_as_the_point_rule")
    else {
        return;
    };
    let shape = ZoneShape::CoaxialCylinder {
        axis_point: glam::DVec3::ZERO,
        axis_dir: glam::DVec3::Z,
        r_in: 1.0,
        r_out: 2.0,
    };
    let cases = [
        (1.0f32.next_down(), 0.0),
        (1.0, 2.0),
        (1.0f32.next_up(), 2.0),
        (2.0f32.next_down(), 2.0),
        (2.0, 2.0),
        (2.0f32.next_up(), 0.0),
    ];
    for dir in [1.0, -1.0] {
        let segments = cases.map(|(x, _)| ZoneEchoSegment {
            from: [x, 0.0, -dir, 8.0],
            to: [x, 0.0, dir, 1.0],
        });
        let result = run_zone_flight_echo(&ctx, shape.clone(), 0.0, &segments);
        for (row, (_, expected)) in result.iter().zip(cases) {
            assert!((row[2] - expected).abs() < 1e-6);
            assert!((row[3] - (2.0 - expected)).abs() < 1e-6);
        }
    }
    crate::renderer::gpu::test_support::report_signoff_reached();
}

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
#[test]
fn wgsl_soft_opaque_gradient_agrees_with_a_closed_form_event_rate() {
    use crate::{
        optics::zoning::ZoneShape,
        renderer::gpu::{layout_check::ZoneEchoSegment, test_support::context_or_skip},
    };
    let Some(ctx) =
        context_or_skip("wgsl_soft_opaque_gradient_agrees_with_a_closed_form_event_rate")
    else {
        return;
    };
    let lo = 0.25f32;
    let width = 1.0 / 65_536.0;
    let hi = 8.0_f32.mul_add(width, lo);
    let rate = 2_097_152.0;
    let shape = ZoneShape::Slab {
        normal: glam::DVec3::X,
        offset_min: f64::from(lo),
        offset_max: f64::from(hi),
    };
    let fractions = [0.25f32, 0.5, 0.75];
    let segments = fractions.map(|xi| {
        let mass = width * xi.powi(3) * (-0.5_f32).mul_add(xi, 1.0);
        ZoneEchoSegment {
            from: [0.0, 0.0, 0.0, rate * mass],
            to: [1.0, 0.0, 0.0, rate],
        }
    });
    let result = run_zone_flight_echo(&ctx, shape, width, &segments);
    for ((row, xi), segment) in result.iter().zip(fractions).zip(segments) {
        let t = (xi - 0.5).mul_add(width, lo);
        let derivative = xi * xi * (-2.0_f32).mul_add(xi, 3.0);
        let expected = segment.from[3];
        assert!((row[0] - t).abs() <= 2e-7, "{row:?} {t}");
        assert!(rate.mul_add(-(hi - lo), row[1]).abs() < 0.01);
        assert!((row[4] / rate - derivative).abs() < 0.004);
        assert!((row[5] - expected).abs() < 0.008);
        assert!(0.5_f32.mul_add(-expected, row[6]).abs() < 0.004);
    }
    crate::renderer::gpu::test_support::report_signoff_reached();
}
