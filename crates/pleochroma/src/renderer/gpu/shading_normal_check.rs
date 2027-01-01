//! `shading_normal_near_edge` GPU self-test.
//!
//! Driven by `shaders/shading_normal.wgsl`, a standalone kernel with its own `planes` binding,
//! bound to the same 57-facet Standard Round Brilliant plane set that `polyhedron_check` uses.
//!
//! Every case's `(hit_point, hit_facet_idx, hit_normal)` triple comes from the CPU
//! `optics::raytracer::intersect_polyhedron` on real rays through the real geometry, crossed with
//! a sweep of `rounding_radius` values from smaller than any real gap up to large enough to blend
//! deep into most facets. The case bank thus covers the flat-interior, partial-blend and
//! at-the-edge regimes.

use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::raytracer::{Ray, intersect_polyhedron, shading_normal_near_edge},
    renderer::gpu::{
        compute,
        self_check_error::{InCheck, SelfCheck},
        ulp::{ulp_distance, within_tolerance},
    },
};
use glam::Vec3;

const SHADER_SRC: &str = include_str!("../shaders/shading_normal.wgsl");

/// One input case for the shading normal check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShadingNormalCase {
    hit_point: [f32; 3],
    hit_facet_idx: u32,
    hit_normal: [f32; 3],
    rounding_radius: f32,
    travel: [f32; 3],
    pad: u32,
}

const _: () = assert!(size_of::<ShadingNormalCase>() == 48);

/// ULP budget for `shading_normal_near_edge`.
///
/// The up-to-57-plane loop is comparable to the one behind `polyhedron_check::HIT_ULP_BUDGET`
/// (512). The extra `normalize` and smoothstep blend arithmetic on top gets the doubled budget.
pub const SHADING_NORMAL_ULP_BUDGET: u32 = 1024;
/// Absolute-difference floor, per `crate::renderer::gpu::ulp::within_tolerance`'s doc
/// comment.
///
/// A shading normal's individual x/y/z components legitimately cross zero near several
/// facet orientations, where ULP distance alone is a poor metric.
pub const SHADING_NORMAL_ABS_FLOOR: f32 = 1e-5;

/// `n` well-spaced directions on the unit sphere (a Fibonacci-sphere lattice).
///
/// The same construction as `polyhedron_check::fibonacci_sphere`, duplicated so that each check
/// module stays self-contained.
fn fibonacci_sphere(n: usize) -> Vec<Vec3> {
    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32) / ((n - 1).max(1) as f32);
            let radius = y.mul_add(-y, 1.0).max(0.0).sqrt();
            let theta = golden_angle * i as f32;
            Vec3::new(theta.cos() * radius, y, theta.sin() * radius)
        })
        .collect()
}

/// Builds the case bank.
///
/// Every real `(hit_point, hit_facet_idx, hit_normal)` triple from a dense directional
/// ray sweep through the real round-brilliant geometry, crossed with a spread of
/// `rounding_radius` values (including `0.0`, the default-off case, and negative, to
/// pin the early-return path too). Each is taken with the ray's own direction and with two that
/// run almost along the facet, so that some bent normals face away; directions too close to
/// the facing limit for two float implementations to agree are left out.
///
/// # Panics
///
/// Panics if a facet index does not fit in `u32`, which the round brilliant never reaches.
#[must_use]
pub fn build_cases() -> Vec<ShadingNormalCase> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let directions = fibonacci_sphere(256);
    let radii = [0.0f32, -0.5, 0.001, 0.01, 0.05, 0.2, 1.0];

    let mut cases = Vec::new();
    for &d in &directions {
        let ray = Ray {
            origin: d * 5.0,
            dir: -d,
        };
        let Some(hit) = intersect_polyhedron(ray, &planes) else {
            continue;
        };
        let hit_point = ray.origin + hit.t * ray.dir;
        let along = hit.normal.any_orthonormal_vector();
        let grazing = [1.0, -1.0].map(|sign| (sign * along - 0.05 * hit.normal).normalize());
        for &radius in &radii {
            // A ray along the reversed facet normal faces every bent normal of the facet.
            let bent = shading_normal_near_edge(
                &planes,
                hit_point,
                hit.facet_idx,
                hit.normal,
                radius,
                -hit.normal,
            );
            for travel in [ray.dir, grazing[0], grazing[1]] {
                if travel.dot(bent).abs() < 1e-3 {
                    continue;
                }
                cases.push(ShadingNormalCase {
                    hit_point: hit_point.to_array(),
                    hit_facet_idx: u32::try_from(hit.facet_idx).expect("a facet index fits u32"),
                    hit_normal: hit.normal.to_array(),
                    rounding_radius: radius,
                    travel: travel.to_array(),
                    pad: 0,
                });
            }
        }
    }
    cases
}

fn cpu_shading_normal(planes: &[GpuFacetPlane], c: &ShadingNormalCase) -> [f32; 3] {
    shading_normal_near_edge(
        planes,
        Vec3::from_array(c.hit_point),
        c.hit_facet_idx as usize,
        Vec3::from_array(c.hit_normal),
        c.rounding_radius,
        Vec3::from_array(c.travel),
    )
    .to_array()
}

/// Outcome of the shading normal check.
#[derive(Debug, Clone)]
pub struct ShadingNormalResult {
    /// Total.
    pub total: usize,
    /// Max genuine ulp.
    pub max_genuine_ulp: u32,
    /// Largest ULP distance including exempt comparisons.
    pub max_raw_ulp: u32,
    /// Number of comparisons that exceeded the budget.
    pub over_budget_count: usize,
    /// Exempted near zero.
    pub exempted_near_zero: usize,
}

impl ShadingNormalResult {
    /// Whether every compared value stayed within its budget.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.over_budget_count == 0
    }
}

/// Runs the check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<ShadingNormalResult> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let cases = build_cases();
    let total = cases.len();

    let planes_buf = compute::upload(
        &ctx.device,
        "shading normal planes",
        &planes,
        wgpu::BufferUsages::STORAGE,
    );
    let cases_buf = compute::upload(
        &ctx.device,
        "shading normal cases",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "shading normal out",
        total * 3,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline =
        compute::create_compute_pipeline(&ctx.device, "shading_normal", SHADER_SRC, "main");
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "shading normal bind group",
        &pipeline,
        &[(0, &planes_buf), (1, &cases_buf), (2, &out_buf)],
    );
    let workgroups = u32::try_from(total).expect("a few cases").div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("shading_normal_check::run")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total * 3, "shading_normal_check::run")?;

    let mut max_genuine_ulp = 0u32;
    let mut max_raw_ulp = 0u32;
    let mut over_budget = 0usize;
    let mut exempted = 0usize;
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_shading_normal(&planes, case);
        for c_idx in 0..3 {
            let cpu_v = cpu[c_idx];
            let gpu_v = gpu_out[idx * 3 + c_idx];
            let ulp = ulp_distance(cpu_v, gpu_v);
            max_raw_ulp = max_raw_ulp.max(ulp);
            if within_tolerance(
                cpu_v,
                gpu_v,
                SHADING_NORMAL_ULP_BUDGET,
                SHADING_NORMAL_ABS_FLOOR,
            ) {
                if ulp > SHADING_NORMAL_ULP_BUDGET {
                    exempted += 1;
                } else {
                    max_genuine_ulp = max_genuine_ulp.max(ulp);
                }
                continue;
            }
            over_budget += 1;
            max_genuine_ulp = max_genuine_ulp.max(ulp);
        }
    }

    Ok(ShadingNormalResult {
        total,
        max_genuine_ulp,
        max_raw_ulp,
        over_budget_count: over_budget,
        exempted_near_zero: exempted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        optics::raytracer::{build_plane_soa, restart_before_crossed_facet},
        renderer::gpu::{
            test_support::context_or_skip,
            tool_check::probe::{ProbeCase, ToolProbe},
        },
    };

    /// The case bank holds bent normals that face away from the ray, and
    /// there the CPU keeps the facet's normal. Fails on a rounding that ignores the ray.
    #[test]
    fn the_case_bank_holds_bent_normals_that_face_away() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let dropped = build_cases()
            .iter()
            .filter(|c| {
                let n = Vec3::from_array(c.hit_normal);
                let p = Vec3::from_array(c.hit_point);
                let facet = c.hit_facet_idx as usize;
                let bent = shading_normal_near_edge(&planes, p, facet, n, c.rounding_radius, -n);
                bent != n && cpu_shading_normal(&planes, c) == c.hit_normal
            })
            .count();
        assert!(dropped > 0, "no case drops its bent normal");
    }

    #[test]
    fn the_wgsl_shading_normal_matches_the_cpu() {
        let Some(ctx) = context_or_skip("the_wgsl_shading_normal_matches_the_cpu") else {
            return;
        };
        let result = run(&ctx).expect("the shading normal check runs");
        assert!(result.passed(), "{result:?}");
    }

    /// The megakernel's restart of a ray that crossed its facet is the
    /// CPU's, on both sides of the facet, at the edge of two facets and with the rounding off.
    #[test]
    fn the_wgsl_restart_behind_a_crossed_facet_matches_the_cpu() {
        let name = "the_wgsl_restart_behind_a_crossed_facet_matches_the_cpu";
        let Some(ctx) = context_or_skip(name) else {
            return;
        };
        let planes: Vec<_> = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .map(|n| GpuFacetPlane::new(n, -0.5))
        .collect();
        let mut queries = Vec::new();
        // In the middle of the top facet and beside its edge with the `x` facet.
        for point in [Vec3::new(0.1, 0.5, 0.2), Vec3::new(0.5 - 5e-5, 0.5, 0.0)] {
            for dir in [(1.0, 0.2), (1.0, -0.2), (-1.0, 0.2)] {
                let dir = Vec3::new(dir.0, dir.1, 0.0).normalize();
                let ray = Ray {
                    origin: point + 1e-4 * dir,
                    dir,
                };
                for inside in [true, false] {
                    for radius in [0.0f32, 0.1] {
                        queries.push((ray, inside, radius));
                    }
                }
            }
        }
        let cases: Vec<_> = queries
            .iter()
            .map(|&(ray, inside, radius)| ProbeCase::restart(ray, inside, radius))
            .collect();
        let outs = ToolProbe::new(&ctx)
            .run(&planes, &[], &cases)
            .expect("the restart probe runs");
        let soa = build_plane_soa(&planes);
        let mut moved = 0;
        for (&(ray, inside, radius), out) in queries.iter().zip(&outs) {
            // The CPU is handed the facet the ray left, the top one.
            let cpu = restart_before_crossed_facet(ray, inside, &soa, radius, 2).origin;
            let gpu = Vec3::new(out.b[0], out.b[1], out.b[2]);
            assert!(
                (cpu - gpu).length() < 1e-5,
                "{ray:?} inside={inside} radius={radius}: GPU {gpu:?}, CPU {cpu:?}"
            );
            if cpu != ray.origin {
                moved += 1;
            }
        }
        assert_eq!(
            moved, 5,
            "the premise: rays of both sides and of the edge move"
        );
    }
}
