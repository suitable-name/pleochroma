//! The production scatter phase run on a device for a plain haze and an oriented stone, with and
//! without the medium build.

use super::{MEGAKERNEL, broken, unit};
use crate::{
    optics::{
        GemMaterial,
        inclusions::{FamilyKind, InclusionSet, ResolvedFamily},
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, StudioLight},
        gpu::{GpuContext, compute, test_support::context_or_skip},
    },
};

const ENTRY: &str = "om_main";
const RAYS: usize = 64;

/// Scattered direction and the hero's weight of 64 rays. The scattering-point NEE is off, so its
/// call is removed and no scene binding is needed.
const PROBE: &str = r"
@group(0) @binding(91) var<storage, read_write> om_out: array<f32>;

@compute @workgroup_size(64)
fn om_main(@builtin(global_invocation_id) id: vec3<u32>) {
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        RAY_LAMBDAS[k] = 440.0 + 30.0 * f32(k);
        RAY_STOKES[k] = vec4<f32>(1.0, 0.0, 0.0, 0.0);
    }
    let rc = transport_hoist_ray_constants(HOIST_ALL);
    var s = BounceRay();
    s.inside_gem = true;
    s.dir = vec3<f32>(0.0, 0.0, 1.0);
    s.k = s.dir;
    var hit = BounceHit();
    hit.hit.t = 1.0;
    _ = bounce_scatter(&s, &hit, rc, 0u, id.x, vec3<f32>(0.0, 0.0, 0.0));
    om_out[id.x * 4u] = s.dir.x;
    om_out[id.x * 4u + 1u] = s.dir.y;
    om_out[id.x * 4u + 2u] = s.dir.z;
    om_out[id.x * 4u + 3u] = RAY_STOKES[0].x;
}
";

fn haze() -> GemMaterial {
    let mut material = GemMaterial::by_name("Ruby").expect("a built-in material");
    material.scattering_sigma_s = 5.0;
    material.scattering_g = 0.4;
    material
}

fn oriented() -> GemMaterial {
    haze().with_inclusions(InclusionSet::new(&[ResolvedFamily {
        kind: FamilyKind::Needle,
        dir: glam::Vec3::X,
        sigma: 5.0,
        p: 2,
        lobe: 0.2,
        rho: 0.1,
    }]))
}

/// The bits of every output of the probe appended to `source`.
fn run(ctx: &GpuContext, source: &str, material: &GemMaterial) -> Vec<u32> {
    let device = &ctx.device;
    let params = GpuTransportParams::new(0, 1, 0, 0, 0.0, StudioLight::NONE, [1.0; 3]);
    let params = compute::upload(device, ENTRY, &[params], wgpu::BufferUsages::UNIFORM);
    let material = GpuGemMaterial::try_encode(material).expect("GPU material encoding");
    let material = compute::upload(device, ENTRY, &[material], wgpu::BufferUsages::STORAGE);
    let out = compute::zeroed_buffer::<f32>(
        device,
        ENTRY,
        RAYS * 4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let source = source.replacen("bounce_scatter_nee(s, rc, m, bounce, seed0, ev);", "", 1);
    let pipeline = compute::create_compute_pipeline_with_constants(
        device,
        ENTRY,
        &format!("{source}\n{PROBE}"),
        ENTRY,
        &[
            ("SCATTER_NEE", 0.0),
            ("ZONED_ORIENTED", 1.0),
            ("ORIENTED_INCLUSIONS", 1.0),
        ],
    );
    let group = compute::bind_buffers(
        device,
        ENTRY,
        &pipeline,
        &[(1, &params), (2, &material), (91, &out)],
    );
    compute::dispatch_and_wait(device, &ctx.queue, &pipeline, &group, (1, 1, 1))
        .expect("the medium probe dispatch");
    ctx.checked_readback::<f32>(&out, RAYS * 4, ENTRY)
        .expect("the medium probe results")
        .into_iter()
        .map(f32::to_bits)
        .collect()
}

/// The plain haze is the same with and without the build; the oriented stone
/// scatters differently from the haze, and differently again when its medium is left empty.
#[test]
fn an_empty_medium_changes_the_oriented_scatter_and_not_the_plain_haze() {
    let Some(ctx) =
        context_or_skip("an_empty_medium_changes_the_oriented_scatter_and_not_the_plain_haze")
    else {
        return;
    };
    let shipped = unit(MEGAKERNEL).replace("\r\n", "\n");
    let empty = broken(MEGAKERNEL, &[("m = oriented_medium();", "")]);

    let plain = run(&ctx, &shipped, &haze());
    assert_eq!(
        run(&ctx, &empty, &haze()),
        plain,
        "plain haze reads no medium"
    );
    let needles = run(&ctx, &shipped, &oriented());
    assert_ne!(needles, plain, "the needles change the scatter");
    assert_ne!(
        run(&ctx, &empty, &oriented()),
        needles,
        "an empty medium goes unnoticed"
    );
    crate::renderer::gpu::test_support::report_signoff_reached();
}
