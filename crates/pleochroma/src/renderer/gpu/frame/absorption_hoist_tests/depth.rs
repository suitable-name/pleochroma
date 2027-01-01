use super::{assert_close, material, oriented, replace_once, scalar_source};
use crate::{
    optics::{GemMaterial, absorption::AbsorptionTensor, raytracer::spectral_absorption},
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, StudioLight},
        gpu::{GpuContext, compute, frame::SHADER_SRC, test_support::context_or_skip},
    },
};
use glam::Vec3;

const ROW: usize = 24;
const ENTRY: &str = "hoisted_depths";

const PROBE: &str = r"
var<private> probe_fields: u32 = 0u;
@group(0) @binding(90) var<storage, read_write> probe_out: array<f32>;

@compute @workgroup_size(8)
fn hoisted_depths(@builtin(global_invocation_id) id: vec3<u32>) {
    let second = (id.x & 1u) != 0u;
    let repeated = (id.x & 2u) != 0u;
    let base_only = (id.x & 4u) != 0u;
    let offset = id.x * 24u;
    for (var k = 0u; k < NUM_CHANNELS; k++) {
        RAY_LAMBDAS[k] = 440.0 + 36.0 * f32(select(k, 0u, repeated && (k & 1u) == 0u));
        RAY_STOKES[k] = vec4<f32>(1.0, 0.0, 0.0, 0.0);
    }
    let rc = transport_hoist_ray_constants(HOIST_ALL);
    let wave = normalize(vec3<f32>(0.225, 0.785, 0.577));
    let segment = select(0.625, 0.125, base_only);
    let origin = vec3<f32>(select(0.0, -0.75, base_only), 0.0, 0.0);
    probe_fields = 0u;
    zoned_interior_absorption(segment, origin, vec3<f32>(1.0, 0.0, 0.0), wave, rc, second);
    probe_out[offset] = f32(probe_fields);
    for (var k = 0u; k < NUM_CHANNELS; k++) {
        probe_out[offset + 2u + k] = ZONE_ABSORB_DEPTH[k];
    }
    for (var z = 0u; z < ZONE_SLOTS; z++) {
        probe_out[offset + 18u + z] = ZONE_MM[z];
    }
    var s = BounceRay();
    s.k = wave;
    s.is_extraordinary = second;
    probe_fields = 0u;
    zoned_scatter_zone_alphas(&s, rc);
    probe_out[offset + 1u] = f32(probe_fields);
    for (var k = 0u; k < NUM_CHANNELS; k++) {
        var depth = 0.0;
        for (var z = 0u; z < ZONE_SLOTS; z++) {
            depth = fma(ZONE_SCATTER_ALPHA[z * 8u + k], ZONE_MM[z], depth);
        }
        probe_out[offset + 10u + k] = depth;
    }
    // Call the complete production scatter phase. Its zoned route must not evaluate
    // homogeneous absorption before the zoned coefficients.
    if (material_oriented_active()) {
        s.inside_gem = true;
        s.origin = origin;
        s.dir = vec3<f32>(1.0, 0.0, 0.0);
        var hit = BounceHit();
        hit.hit.t = segment;
        probe_fields = 0u;
        _ = bounce_scatter(&s, &hit, rc, 0u, 37u, vec3<f32>(0.0));
        probe_out[offset + 23u] = f32(probe_fields);
    }
}
";

fn probe_source(channels: u8, scalar: bool) -> String {
    let source = replace_once(
        SHADER_SRC,
        "    let axes = frame.axes;\n    if (frame.biaxial) {",
        "    let axes = frame.axes;\n    probe_fields += 1u;\n    if (frame.biaxial) {",
    );
    let source = replace_once(
        &source,
        "const NUM_CHANNELS: u32 = 8u;",
        &format!("const NUM_CHANNELS: u32 = {channels}u;"),
    );
    // `SCATTER_NEE` is 0 in the probe, so the scattering-point NEE never runs. The call stays in
    // the source though, and its shadow ray would demand the scene bindings (planes, environment
    // distributions) that the probe does not bind; the probe drops the dead call.
    let source = replace_once(
        &source,
        "bounce_scatter_nee(s, rc, m, bounce, seed0, ev);",
        "",
    );
    let source = if scalar {
        scalar_source(&source)
    } else {
        source
    };
    format!("{source}\n{PROBE}")
}

/// The probe pipeline, created under the validation, out-of-memory and internal error scopes
/// (`compute::validate_compute_pipeline`). A shader the driver or wgpu rejects panics here with
/// that error, not later as a bare `NotSubmitted` from the dispatch.
fn probe_pipeline(ctx: &GpuContext, channels: u8, scalar: bool) -> wgpu::ComputePipeline {
    use crate::renderer::gpu::context::GpuFailure;

    let source = probe_source(channels, scalar);
    let options = [
        ("SCATTER_NEE", 0.0),
        ("ZONED_ORIENTED", 1.0),
        ("ORIENTED_INCLUSIONS", 1.0),
    ];
    let validated = pollster::block_on(compute::validate_compute_pipeline(
        ctx,
        None,
        compute::PipelineSource {
            label: ENTRY,
            source: &source,
            entry: ENTRY,
            constants: &options,
        },
    ));
    match validated {
        Ok(pipeline) => pipeline.publish(),
        Err(GpuFailure::Lost(detail) | GpuFailure::Declined(detail)) => panic!(
            "probe pipeline (channels={channels}, scalar={scalar}) did not validate: {detail}"
        ),
    }
}

fn dispatch(ctx: &GpuContext, pipe: &wgpu::ComputePipeline, host: &GemMaterial) -> Vec<f32> {
    let device = &ctx.device;
    let params = GpuTransportParams::new(0, 1, 0, 0, 0.0, StudioLight::NONE, [1.0; 3]);
    let params = compute::upload(device, "params", &[params], wgpu::BufferUsages::UNIFORM);
    let material = GpuGemMaterial::try_encode(host).expect("GPU material encoding");
    let material = compute::upload(
        device,
        "material",
        &[material],
        wgpu::BufferUsages::STORAGE,
    );
    let out = compute::zeroed_buffer::<f32>(
        device,
        "depth and counts",
        ROW * 8,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    // The bind group and the dispatch run under a validation scope: a binding the derived layout
    // demands but the probe does not bind, or a buffer under a binding's minimum size, panics
    // with wgpu's message and not a bare `NotSubmitted`.
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let group = compute::bind_buffers(
        device,
        ENTRY,
        pipe,
        &[(1, &params), (2, &material), (90, &out)],
    );
    let waited = compute::dispatch_and_wait(device, &ctx.queue, pipe, &group, (1, 1, 1));
    if let Some(error) = pollster::block_on(scope.pop()) {
        panic!("bind group or dispatch is invalid: {error}");
    }
    waited.expect("depth dispatch");
    ctx.checked_readback(&out, ROW * 8, ENTRY)
        .expect("results")
}

fn expected(host: &GemMaterial, channels: u8, case: usize) -> ([f32; 8], u8) {
    let mut keys = std::collections::BTreeSet::new();
    let mut depth = [0.0; 8];
    let normal = Vec3::new(0.225, 0.785, 0.577).normalize();
    let shapes = host
        .zoning
        .as_ref()
        .map_or(&[][..], |zoning| zoning.zones.as_slice());
    for k in 0..channels {
        let lambda = f32::from(if case & 2 != 0 && k.is_multiple_of(2) {
            0
        } else {
            k
        })
        .mul_add(36.0, 440.0);
        let ind = host.biaxial_indicatrix(lambda).expect("biaxial fixture");
        keys.insert([ind.n_alpha, ind.n_beta, ind.n_gamma].map(f32::to_bits));
        let p = ind.axes.transpose() * ind.assigned_mode_e_field(normal, case & 1 != 0);
        let alpha = |tensor: &AbsorptionTensor| {
            let o = spectral_absorption(&tensor.o_ray, lambda);
            let beta = tensor
                .beta_ray
                .as_ref()
                .map_or(o, |bands| spectral_absorption(bands, lambda));
            let e = spectral_absorption(&tensor.e_ray, lambda);
            e.mul_add(p.z * p.z, beta.mul_add(p.y * p.y, o * (p.x * p.x)))
        };
        // Plane layers have 1/8 length each before the last zone, which owns the rest.
        let total = if case & 4 != 0 {
            alpha(&host.absorption) * 0.125
        } else if let Some((last, earlier)) = shapes.split_last() {
            let partial = earlier
                .iter()
                .fold(alpha(&host.absorption) * 0.125, |sum, zone| {
                    alpha(&zone.absorption.tensor).mul_add(0.125, sum)
                });
            let boundaries = u8::try_from(shapes.len()).expect("at most four zones");
            alpha(&last.absorption.tensor)
                .mul_add(f32::from(boundaries).mul_add(-0.125, 0.625), partial)
        } else {
            alpha(&host.absorption) * 0.625
        };
        depth[usize::from(k)] = total;
    }
    (depth, u8::try_from(keys.len()).expect("eight channels"))
}

fn compare_depths(host: &GemMaterial, channels: u8, zones: u8, actual: &[f32], scalar: &[f32]) {
    assert_eq!(actual.len(), 8 * ROW);
    assert_eq!(scalar.len(), 8 * ROW);
    for (case, (got, reference)) in actual
        .as_chunks::<ROW>()
        .0
        .iter()
        .zip(scalar.as_chunks::<ROW>().0)
        .enumerate()
    {
        let (expected, frames) = expected(host, channels, case);
        let active = if case & 4 != 0 { 1 } else { zones + 1 };
        assert_eq!(
            &got[..2],
            &[f32::from(frames); 2],
            "case={case} zones={zones}"
        );
        assert_eq!(
            &reference[..2],
            &[
                f32::from(channels * active),
                f32::from(channels * (zones + 1))
            ]
        );
        for z in 0..5u8 {
            let length = if case & 4 != 0 {
                if z == 0 { 0.125 } else { 0.0 }
            } else if z < zones {
                0.125
            } else if z == zones {
                f32::from(zones).mul_add(-0.125, 0.625)
            } else {
                0.0
            };
            assert_close(got[18 + usize::from(z)], length, 2e-6, 2e-6);
        }
        if zones > 0 {
            assert_eq!(
                got[23],
                f32::from(frames),
                "production scatter evaluated geometry twice"
            );
            assert_eq!(reference[23], f32::from(channels * (zones + 1)));
        }
        for (k, expected) in expected.into_iter().take(usize::from(channels)).enumerate() {
            assert!(expected > 0.0, "case={case}, channel={k}");
            for i in [2 + k, 10 + k] {
                assert_close(got[i], reference[i], 2e-6, 2e-6);
                assert_close(got[i], expected, 1e-5, 2e-5);
            }
        }
        println!(
            "depths case={case} zones={zones} channels={channels}: shared={:?} scalar={:?}",
            &got[..2],
            &reference[..2]
        );
    }
}

/// The grouped absorption depths equal the scalar reference. Runs in
/// every standard run; skips (fails under `PLEOCHROMA_REQUIRE_GPU=1`) without an adapter.
#[test]
fn shader_field_counts_and_depths_match_scalar_reference() {
    let Some(ctx) = context_or_skip("shader_field_counts_and_depths_match_scalar_reference")
    else {
        return;
    };
    for channels in [1, 8] {
        let optimized = probe_pipeline(&ctx, channels, false);
        let reference = probe_pipeline(&ctx, channels, true);
        for dispersive in [false, true] {
            for zones in 0..=4 {
                let mut host = material(zones, dispersive);
                if zones > 0 {
                    host = oriented(host);
                }
                let got = dispatch(&ctx, &optimized, &host);
                let scalar = dispatch(&ctx, &reference, &host);
                compare_depths(&host, channels, zones, &got, &scalar);
            }
        }
    }
}
