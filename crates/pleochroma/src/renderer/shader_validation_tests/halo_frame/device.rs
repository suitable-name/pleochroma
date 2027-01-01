//! Both shipped halo sites run on a device for a round and an anisotropic polish, with what
//! `ground_frame_new` is given captured.

use super::{replace_nth, shipped};
use crate::{
    optics::{
        GemMaterial,
        raytracer::surface::{FacetSurface, PolishPreset},
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, StudioLight},
        gpu::{GpuContext, compute, test_support::context_or_skip},
    },
};

const ENTRY: &str = "hf_main";
const RAYS: usize = 256;

/// Per invocation: what the frame of `surface_begin` and of `surface_finish_event` were given
/// (`xyz` the direction, `w` 0 without a frame, 1 round, 2 anisotropic).
const PROBE: &str = r"
var<private> HF_SEEN: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 0.0);
@group(0) @binding(91) var<storage, read_write> hf_out: array<vec4<f32>>;
@group(0) @binding(92) var<uniform> hf_word: vec4<u32>;

@compute @workgroup_size(64)
fn hf_main(@builtin(global_invocation_id) id: vec3<u32>) {
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        RAY_LAMBDAS[k] = 440.0 + 30.0 * f32(k);
    }
    let rc = transport_hoist_ray_constants(HOIST_INDICES);
    let normal = vec3<f32>(0.0, 1.0, 0.0);
    let k = normalize(vec3<f32>(0.3, -1.0, 0.1));

    _ = surface_begin(hf_word.x, vec3<f32>(0.0, 0.0, 0.0), 0u, normal, k, k, false, 440.0, 1.76, id.x, 0u);
    hf_out[id.x] = HF_SEEN;

    HF_SEEN = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    var s = BounceRay();
    s.k = reflect(k, normal);
    var h = BounceHit();
    h.finish = hf_word.x;
    h.hit.normal = normal;
    h.wave_dir_at_bounce = k;
    surface_finish_event(&s, &h, rc, 0u, id.x);
    hf_out[256u + id.x] = HF_SEEN;
}
";

/// The megakernel with a capture in `ground_frame_new` and the edge-band queries, which need the
/// stone's planes, answered by the probe (no edge is abraded here).
fn probed(source: &str) -> String {
    let frame_head = "fn ground_frame_new(normal: vec3<f32>, across: vec3<f32>, has_across: bool) \
                      -> GroundFrame {";
    let mut source = replace_nth(
        source,
        frame_head,
        &format!("{frame_head}\n    HF_SEEN = vec4<f32>(across, select(1.0, 2.0, has_across));"),
        0,
        1,
    );
    for (query, answer) in [
        (
            "surface_in_edge_band(hit_point, facet_idx, edge.x)",
            "false",
        ),
        ("surface_edge_distance(hit_point, facet_idx)", "0.0"),
    ] {
        source = replace_nth(&source, query, answer, 0, 1);
    }
    format!("{source}\n{PROBE}")
}

fn run(ctx: &GpuContext, source: &str, word: u32) -> Vec<[f32; 4]> {
    let device = &ctx.device;
    let params = GpuTransportParams::new(0, 1, 0, 0, 0.0, StudioLight::NONE, [1.0; 3]);
    let params = compute::upload(device, ENTRY, &[params], wgpu::BufferUsages::UNIFORM);
    let material = GemMaterial::by_name("Ruby").expect("a built-in material");
    let material = GpuGemMaterial::try_encode(&material).expect("GPU material encoding");
    let material = compute::upload(device, ENTRY, &[material], wgpu::BufferUsages::STORAGE);
    let word = compute::upload(device, ENTRY, &[[word; 4]], wgpu::BufferUsages::UNIFORM);
    let out = compute::zeroed_buffer::<[f32; 4]>(
        device,
        ENTRY,
        RAYS * 2,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(device, ENTRY, &probed(source), ENTRY);
    let group = compute::bind_buffers(
        device,
        ENTRY,
        &pipeline,
        &[(1, &params), (2, &material), (91, &out), (92, &word)],
    );
    compute::dispatch_and_wait(device, &ctx.queue, &pipeline, &group, (4, 1, 1))
        .expect("the halo probe dispatch");
    ctx.checked_readback(&out, RAYS * 2, ENTRY)
        .expect("the halo probe results")
}

/// Whether every frame of one site was built the way a round (`anisotropic == false`) or an
/// anisotropic lobe asks, with at least one halo among the rays.
fn frames_match(site: &[[f32; 4]], anisotropic: bool) -> bool {
    let frames: Vec<&[f32; 4]> = site.iter().filter(|seen| seen[3] != 0.0).collect();
    !frames.is_empty()
        && frames.iter().all(|seen| {
            let length = seen[0].hypot(seen[1]).hypot(seen[2]);
            if anisotropic {
                seen[3].to_bits() == 2.0f32.to_bits() && length > 1e-3
            } else {
                seen[3].to_bits() == 1.0f32.to_bits() && length == 0.0
            }
        })
}

/// Fails when a site draws a direction for a round lobe, draws none for an
/// anisotropic one, or hands the frame another flag; each site is broken alone.
#[test]
fn each_halo_site_draws_only_for_an_anisotropic_lobe_on_the_device() {
    let Some(ctx) =
        context_or_skip("each_halo_site_draws_only_for_an_anisotropic_lobe_on_the_device")
    else {
        return;
    };
    let round = FacetSurface::from_preset(PolishPreset::Prepolish, 0.0).packed();
    let aniso = FacetSurface::from_preset(PolishPreset::Prepolish, 1.0).packed();
    let source = shipped();
    for (word, anisotropic) in [(round, false), (aniso, true)] {
        let out = run(&ctx, &source, word);
        for (at, site) in out.as_chunks::<RAYS>().0.iter().enumerate() {
            assert!(frames_match(site, anisotropic), "site {at}: {site:?}");
        }
    }

    let frame = "let frame = ground_frame_new(n_side, across, has_across);";
    for nth in 0..2 {
        let broken = replace_nth(
            &source,
            frame,
            "let frame = ground_frame_new(n_side, n_side, true);",
            nth,
            2,
        );
        let out = run(&ctx, &broken, round);
        let sites = out.as_chunks::<RAYS>().0;
        assert!(!frames_match(&sites[nth], false), "site {nth} is not seen");
        assert!(
            frames_match(&sites[1 - nth], false),
            "site {nth} masks the other"
        );
    }
    crate::renderer::gpu::test_support::report_signoff_reached();
}
