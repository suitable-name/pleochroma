//! The abraded-edge band on the GPU against the CPU: `surface_in_edge_band` and
//! `surface_edge_distance` of the megakernel (`transport_bounce/05_intersect_and_edge_rounding.wgsl`)
//! against `surface::edge::in_edge_band` and `edge_distance`.
//!
//! The probe is appended to the generated megakernel source, as `tool_check` does, so it calls the
//! production functions on the production `planes` binding. The stones are the round brilliant
//! (hit points of a ray sweep, across several band widths) and two wedges of two planes at 10
//! degrees and at 3.75 degrees, the angle between two facets of a 96-index girdle. On a wedge the
//! band along the facet is `width / sin(angle)` away from the shared edge while the distance to the
//! neighbour's plane is `width * sin(angle)`: a twin that measured the plane distance puts the same
//! points on the other side of the band.

use glam::Vec3;

use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::raytracer::{
        Ray, intersect_polyhedron,
        surface::edge::{edge_distance, in_edge_band},
    },
    renderer::{
        buffers::GpuTransportParams,
        gpu::{GpuContext, compute, frame::SHADER_SRC},
    },
};

/// The probe kernel, appended to [`SHADER_SRC`]. The bindings 1 and 3 are the megakernel's own
/// `params` and `planes`; 90 and 91 are the probe's. One case per thread: `point.xyz` on facet
/// `mode.x`, `point.w` the band width; the answer is `(in band, edge distance, 0, 0)`.
const PROBE_WGSL: &str = "
struct EdgeProbeCase {
    point: vec4<f32>,
    mode: vec4<u32>,
}

@group(0) @binding(90) var<storage, read> ep_cases: array<EdgeProbeCase>;
@group(0) @binding(91) var<storage, read_write> ep_out: array<vec4<f32>>;

@compute @workgroup_size(64)
fn edge_probe_main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    // The plane-cache fill of `transport_main`, so that `plane_at` reads what it reads in
    // production.
    let plane_count = scene_plane_count();
    if (plane_count <= PLANES_SHARED_CAPACITY) {
        var fill_i = local_index;
        loop {
            if (fill_i >= plane_count) {
                break;
            }
            planes_shared[fill_i] = planes[fill_i];
            fill_i = fill_i + 64u;
        }
    }
    workgroupBarrier();

    let idx = gid.x;
    if (idx >= arrayLength(&ep_cases)) {
        return;
    }
    let c = ep_cases[idx];
    let band = surface_in_edge_band(c.point.xyz, c.mode.x, c.point.w);
    let distance = surface_edge_distance(c.point.xyz, c.mode.x);
    ep_out[idx] = vec4<f32>(select(0.0, 1.0, band), distance, 0.0, 0.0);
}
";

/// One probe query, 32 bytes: `EdgeProbeCase` of the kernel.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ProbeCase {
    point: [f32; 4],
    mode: [u32; 4],
}

/// One point on a facet and the band width it is tested against.
#[derive(Clone, Copy)]
struct EdgeCase {
    point: Vec3,
    facet: usize,
    width: f32,
}

impl EdgeCase {
    fn probe(self) -> ProbeCase {
        ProbeCase {
            point: [self.point.x, self.point.y, self.point.z, self.width],
            mode: [
                u32::try_from(self.facet).expect("a facet index fits u32"),
                0,
                0,
                0,
            ],
        }
    }
}

/// The relative tolerance on a distance: the two sides run the same operations, the GPU may
/// contract a multiply and an add into an FMA.
const DISTANCE_REL_TOLERANCE: f32 = 1e-4;

/// A band decision whose distance lies this close (relative to the width) to the width is
/// knife-edge: the two sides may land on different sides of the tie.
const KNIFE_EDGE: f32 = 1e-3;

/// A stone of two planes meeting at `degrees`: facet 0 is the plane `z = 0.5`, facet 1 is tilted
/// about the line `x = 0.5, z = 0.5` (the shared edge, along `y`).
fn wedge(degrees: f32) -> Vec<GpuFacetPlane> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let normal = Vec3::new(sin, 0.0, cos);
    let on_edge = Vec3::new(0.5, 0.0, 0.5);
    vec![
        GpuFacetPlane::new(Vec3::Z, -0.5),
        GpuFacetPlane::new(normal, -normal.dot(on_edge)),
    ]
}

/// Points of the wedge's facet 0 at `x` away from the edge's `x = 0.5`, over two widths.
fn wedge_cases() -> Vec<EdgeCase> {
    let mut cases = Vec::new();
    for x in [0.0f32, 0.3, 0.4, 0.45, 0.46, 0.49, 0.499] {
        for width in [0.05f32, 0.2] {
            cases.push(EdgeCase {
                point: Vec3::new(x, 0.0, 0.5),
                facet: 0,
                width,
            });
        }
    }
    cases
}

/// Hit points of a ray sweep on the round brilliant, over three band widths.
fn brilliant_cases(planes: &[GpuFacetPlane]) -> Vec<EdgeCase> {
    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    let count = 256usize;
    let mut cases = Vec::new();
    for i in 0..count {
        let y = 1.0 - 2.0 * (i as f32) / ((count - 1) as f32);
        let radius = y.mul_add(-y, 1.0).max(0.0).sqrt();
        let theta = golden_angle * i as f32;
        let d = Vec3::new(theta.cos() * radius, y, theta.sin() * radius);
        let ray = Ray {
            origin: d * 5.0,
            dir: -d,
        };
        let Some(hit) = intersect_polyhedron(ray, planes) else {
            continue;
        };
        let point = ray.origin + hit.t * ray.dir;
        for width in [0.002f32, 0.02, 0.1] {
            cases.push(EdgeCase {
                point,
                facet: hit.facet_idx,
                width,
            });
        }
    }
    cases
}

/// Runs `cases` against the stone `planes` on the GPU.
fn run_probe(
    ctx: &GpuContext,
    planes: &[GpuFacetPlane],
    cases: &[EdgeCase],
) -> crate::renderer::gpu::self_check_error::SelfCheck<Vec<[f32; 4]>> {
    use crate::renderer::gpu::self_check_error::InCheck;
    let device = &ctx.device;
    let probe_cases: Vec<ProbeCase> = cases.iter().copied().map(EdgeCase::probe).collect();
    let params = GpuTransportParams::new(
        0,
        1,
        0,
        0,
        0.0,
        crate::renderer::buffers::StudioLight::NONE,
        [1.0; 3],
    );
    let params_buf = compute::upload(
        device,
        "edge band params",
        std::slice::from_ref(&params),
        wgpu::BufferUsages::UNIFORM,
    );
    let planes_buf = compute::upload(
        device,
        "edge band planes",
        planes,
        wgpu::BufferUsages::STORAGE,
    );
    let cases_buf = compute::upload(
        device,
        "edge band cases",
        &probe_cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<[f32; 4]>(
        device,
        "edge band output",
        cases.len(),
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let source = format!("{SHADER_SRC}\n{PROBE_WGSL}");
    let pipeline =
        compute::create_compute_pipeline(device, "edge band probe", &source, "edge_probe_main");
    let bind_group = compute::bind_buffers(
        device,
        "edge band bind group",
        &pipeline,
        &[
            (1, &params_buf),
            (3, &planes_buf),
            (90, &cases_buf),
            (91, &out_buf),
        ],
    );
    let workgroups = u32::try_from(cases.len())
        .expect("a few thousand cases")
        .div_ceil(64);
    compute::dispatch_and_wait(
        device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("edge_band_check::run_probe")?;
    ctx.checked_readback(&out_buf, cases.len(), "edge_band_check::run_probe")
}

/// What one stone's comparison found.
#[derive(Default)]
struct Tally {
    /// Points the CPU puts in the band.
    in_band: usize,
    /// Points the CPU puts outside it.
    outside: usize,
    /// Points where the two sides disagree, one line each.
    mismatches: Vec<String>,
}

/// Compares the GPU answers `outs` with the CPU's `in_edge_band` and `edge_distance` for `cases`.
fn compare(label: &str, planes: &[GpuFacetPlane], cases: &[EdgeCase], outs: &[[f32; 4]]) -> Tally {
    let mut tally = Tally::default();
    if cases.is_empty() || cases.len() != outs.len() {
        tally.mismatches.push(format!(
            "{label}: invalid coverage {} cases, {} outputs",
            cases.len(),
            outs.len()
        ));
        return tally;
    }
    for (index, (case, out)) in cases.iter().zip(outs).enumerate() {
        let cpu_distance = edge_distance(planes, case.point, case.facet);
        let cpu_band = in_edge_band(planes, case.point, case.facet, case.width);
        if cpu_band {
            tally.in_band += 1;
        } else {
            tally.outside += 1;
        }
        if let Some(error) = invalid_observation(cpu_distance, out) {
            tally
                .mismatches
                .push(format!("{label}: case {index}: {error}"));
            continue;
        }
        let tolerance = DISTANCE_REL_TOLERANCE.mul_add(cpu_distance.abs(), 1e-6);
        if (out[1] - cpu_distance).abs() > tolerance {
            tally.mismatches.push(format!(
                "{label}: distance at {:?} facet {}: CPU {cpu_distance} vs GPU {}",
                case.point, case.facet, out[1]
            ));
        }
        let knife_edge = (cpu_distance - case.width).abs() <= KNIFE_EDGE * case.width;
        if !knife_edge && (out[0] > 0.5) != cpu_band {
            tally.mismatches.push(format!(
                "{label}: band at {:?} facet {} width {}: CPU {cpu_band} vs GPU {}",
                case.point,
                case.facet,
                case.width,
                out[0] > 0.5
            ));
        }
    }
    tally
}

fn invalid_observation(cpu_distance: f32, observed: &[f32; 4]) -> Option<String> {
    if !cpu_distance.is_finite() {
        return Some("CPU distance is non-finite".to_owned());
    }
    observed
        .iter()
        .position(|v| !v.is_finite())
        .map(|component| format!("GPU component {component} is non-finite"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::gpu::test_support::context_or_skip;

    #[test]
    fn invalid_edge_band_components_propagate_to_the_tally() {
        let planes = wedge(10.0);
        let cases = wedge_cases();
        let correct: Vec<_> = cases
            .iter()
            .map(|case| {
                let distance = edge_distance(&planes, case.point, case.facet);
                let band = in_edge_band(&planes, case.point, case.facet, case.width);
                [f32::from(u8::from(band)), distance, 0.0, 0.0]
            })
            .collect();
        assert_eq!(
            compare("wedge", &planes, &cases, &correct).mismatches,
            [] as [String; 0]
        );
        for component in 0..4 {
            let mut bad = correct.clone();
            bad[0][component] = f32::NAN;
            let tally = compare("wedge", &planes, &cases, &bad);
            assert!(tally.mismatches[0].contains(&format!("case 0: GPU component {component}")));
        }
        assert_eq!(
            invalid_observation(f32::NAN, &correct[0]).as_deref(),
            Some("CPU distance is non-finite")
        );
        assert_ne!(
            compare("wedge", &planes, &cases, &correct[..1]).mismatches,
            [] as [String; 0]
        );
    }

    /// The megakernel's edge band and edge distance are the CPU's, measured along the
    /// facet. On the 10 degree and 3.75 degree wedges the points at 0.1 from the edge lie
    /// outside a band of 0.05 (the plane distance, 0.017 and 0.0065, would put them inside), and
    /// both sides agree on every point; on the round brilliant they agree over a ray sweep.
    #[test]
    fn the_gpu_edge_band_is_measured_along_the_facet_like_the_cpu() {
        let Some(ctx) =
            context_or_skip("the_gpu_edge_band_is_measured_along_the_facet_like_the_cpu")
        else {
            return;
        };
        let brilliant = StandardGemCuts::standard_round_brilliant();
        let brilliant_points = brilliant_cases(&brilliant);
        let stones = [
            ("round brilliant", brilliant, brilliant_points),
            ("10 degree wedge", wedge(10.0), wedge_cases()),
            ("3.75 degree wedge", wedge(3.75), wedge_cases()),
        ];
        for (label, planes, cases) in &stones {
            let outs = run_probe(&ctx, planes, cases).expect("the edge band probe runs");
            let tally = compare(label, planes, cases, &outs);
            assert!(
                tally.mismatches.is_empty(),
                "{} mismatches, first: {:?}",
                tally.mismatches.len(),
                &tally.mismatches[..tally.mismatches.len().min(8)]
            );
            assert!(
                tally.in_band > 0 && tally.outside > 0,
                "{label}: the cases must hold points inside and outside the band \
                 ({} in, {} out)",
                tally.in_band,
                tally.outside
            );
        }
        // The premise of the wedges: along the facet, 0.1 from the edge is outside a 0.05 band.
        for degrees in [10.0f32, 3.75] {
            let planes = wedge(degrees);
            let point = Vec3::new(0.4, 0.0, 0.5);
            assert!(!in_edge_band(&planes, point, 0, 0.05), "{degrees} degrees");
            assert!((edge_distance(&planes, point, 0) - 0.1).abs() < 1e-4);
        }
    }
}
