//! Device-backed interpolation twin over deterministic random rays and wavelengths.

use super::UlpAccumulator;
use crate::{
    optics::raytracer::environment::tray_shadow::{TrayShadowMap, pack_gpu_words},
    renderer::gpu::{
        GpuContext, compute,
        self_check_error::{InCheck, SelfCheck},
    },
};
use glam::Vec3;

/// A ray origin, direction and wavelength for the lookup comparison.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TrayShadowCase {
    origin: [f32; 4],
    direction_lambda: [f32; 4],
}

/// Builds a small nonuniform spectral map for the lookup and frame comparisons.
///
/// Its plane sits just below the culet (the lowest vertex) of the standard round brilliant the
/// frame comparisons render, so the shadow is physical: the stone floats above the tray.
///
/// # Panics
/// Panics if the standard round brilliant has no valid hull.
#[cfg(any(test, feature = "stone-shadow"))]
#[must_use]
pub fn build_tray_shadow_check_map() -> TrayShadowMap {
    let culet_y = crate::geometry::brep::GemPolyhedron::from_planes(
        crate::geometry::cuts::StandardGemCuts::standard_round_brilliant(),
    )
    .expect("the standard round brilliant is a valid hull")
    .vertices
    .iter()
    .map(|vertex| vertex.y)
    .fold(f32::INFINITY, f32::min);
    let mut state = 0x7213_5917_u32;
    let factors = (0..8 * 8 * 20)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            3.0f32.mul_add((state >> 8) as f32 / 16_777_216.0, 0.05)
        })
        .collect();
    TrayShadowMap::from_parts(
        culet_y - 1e-4,
        [0.1, -0.2],
        2.5,
        8,
        factors,
        vec![[1.0; 3]; 64],
        crate::optics::raytracer::environment::TrayShadowKey(91),
    )
}

/// Absolute difference below which a lookup comparison is exempt from the ULP budget.
///
/// WGSL cannot forbid FMA contraction, so the GPU may fuse the plane hit's `origin + dir * t` and
/// the lerps where the CPU does not. One ULP of the hit (about 5e-7 at |x| = 4) becomes up to
/// 2e-7 in map coordinates, times 4 in texels (an 8-texel map), times the factor's slope across a
/// texel (up to 3 in the check map): about 2.4e-6. The floor leaves room for that and nothing
/// near the size of a wrong texel or band.
const TRAY_SHADOW_ABS_FLOOR: f32 = 1e-5;

/// The rays of the lookup comparison: 4096 deterministic random rays, then hostile ones whose
/// outcome both twins decide by the same comparisons: a ray parallel to the plane, pointing up,
/// starting on or below the plane, with a zero direction, with NaN and infinite components,
/// hitting the map exactly at its edge or just outside it, and wavelengths outside the bands.
#[must_use]
pub fn tray_shadow_cases(map: &TrayShadowMap) -> Vec<TrayShadowCase> {
    let mut state = 0x59af_1287_u32;
    let mut random = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / 16_777_216.0
    };
    let mut cases: Vec<TrayShadowCase> = (0..4096)
        .map(|_| TrayShadowCase {
            origin: [
                8.0f32.mul_add(random(), -4.0),
                4.0f32.mul_add(random(), -0.5),
                8.0f32.mul_add(random(), -4.0),
                0.0,
            ],
            direction_lambda: [
                random() - 0.5,
                random() - 0.8,
                random() - 0.5,
                440.0f32.mul_add(random(), 360.0),
            ],
        })
        .collect();
    let plane = map.plane_y();
    let [cx, cz] = map.center();
    let edge = map.half_extent();
    let (above, below) = (plane + 2.0, plane - 1.0);
    let down = [0.0, -1.0, 0.0];
    let hostile = [
        // Parallel to the plane, pointing up, starting on or below it.
        ([cx, above, cz], [1.0, 0.0, 0.0], 550.0),
        ([cx, above, cz], [0.0, 1.0, 0.0], 550.0),
        ([cx, plane, cz], down, 550.0),
        ([cx, below, cz], down, 550.0),
        ([cx, above, cz], [0.0, 0.0, 0.0], 550.0),
        // NaN and infinite components.
        ([cx, above, cz], [0.0, f32::NAN, 0.0], 550.0),
        ([f32::NAN, above, cz], down, 550.0),
        ([cx, above, cz], [f32::INFINITY, -1.0, 0.0], 550.0),
        ([cx, above, cz], [0.0, f32::NEG_INFINITY, 0.0], 550.0),
        // The map edge, and just outside it.
        ([cx + edge, above, cz], down, 550.0),
        ([cx, above, cz - edge], down, 550.0),
        ([edge.mul_add(1.000_1, cx), above, cz], down, 550.0),
        // Wavelengths outside the bands the map holds.
        ([cx, above, cz], down, 300.0),
        ([cx, above, cz], down, 900.0),
    ];
    cases.extend(
        hostile
            .into_iter()
            .map(|(origin, direction, lambda_nm)| TrayShadowCase {
                origin: [origin[0], origin[1], origin[2], 0.0],
                direction_lambda: [direction[0], direction[1], direction[2], lambda_nm],
            }),
    );
    cases
}

/// Compares the rays of [`tray_shadow_cases`] using a 64 ULP or [`TRAY_SHADOW_ABS_FLOOR`] budget; a
/// CPU/GPU disagreement about a plane hit counts as one over-budget comparison.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// On GPU API misuse.
pub fn run_tray_shadow_lookup(
    ctx: &GpuContext,
    map: &TrayShadowMap,
) -> SelfCheck<super::UlpCheckResult<TrayShadowCase>> {
    lookup_with_words(ctx, map, &pack_gpu_words(map))
}

/// The lookup comparison with the GPU buffer given as `words`, so a test can alter a header word
/// of the packed `map` while the CPU twin reads `map` itself.
fn lookup_with_words(
    ctx: &GpuContext,
    map: &TrayShadowMap,
    words: &[f32],
) -> SelfCheck<super::UlpCheckResult<TrayShadowCase>> {
    let cases = tray_shadow_cases(map);
    // The lookup unit's environment wrapper requires the production parameters. Only the
    // independent lookup functions are reached by this test kernel, so omit that wrapper.
    let lookup = super::tray_lookup_prefix();
    let source = format!(
        "{lookup}\n{}",
        include_str!("../../shaders/transport_functions/tray_shadow_check.wgsl")
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "tray shadow lookup twin",
        &source,
        "ts_check_main",
    );
    let data = compute::upload(
        &ctx.device,
        "tray shadow twin map",
        words,
        wgpu::BufferUsages::STORAGE,
    );
    let input = compute::upload(
        &ctx.device,
        "tray shadow twin rays",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let output = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "tray shadow twin output",
        cases.len() * 4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let count = compute::upload(
        &ctx.device,
        "tray shadow twin count",
        &[
            u32::try_from(cases.len()).expect("a check case count fits u32"),
            0,
            0,
            0,
        ],
        wgpu::BufferUsages::UNIFORM,
    );
    let bindings = compute::bind_buffers(
        &ctx.device,
        "tray shadow twin bindings",
        &pipeline,
        &[(190, &data), (191, &input), (192, &output), (193, &count)],
    );
    let workgroups = u32::try_from(cases.len())
        .expect("a check case count fits u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bindings,
        (workgroups, 1, 1),
    )
    .in_check("environment_check::tray_shadow")?;
    let results: Vec<f32> =
        ctx.checked_readback(&output, cases.len() * 4, "environment_check::tray_shadow")?;
    let mut comparison = UlpAccumulator::new("tray shadow lookup", 64, TRAY_SHADOW_ABS_FLOOR);
    for (case, result) in cases.iter().zip(results.as_chunks::<4>().0) {
        let origin = Vec3::new(case.origin[0], case.origin[1], case.origin[2]);
        let dir = Vec3::new(
            case.direction_lambda[0],
            case.direction_lambda[1],
            case.direction_lambda[2],
        );
        let hit = map.plane_uv(origin, dir);
        // A plane-hit disagreement is one failed comparison (1 against 0), not a panic.
        comparison.record(
            case,
            "hit",
            f32::from(u8::from(hit.is_some())),
            f32::from(u8::from(result[2] != 0.0)),
        );
        if let Some(uv) = hit {
            comparison.record(case, "u", uv[0], result[0]);
            comparison.record(case, "v", uv[1], result[1]);
        }
        let factor = hit.map_or(1.0, |uv| map.factor_at(uv, case.direction_lambda[3]));
        comparison.record(case, "factor", factor, result[3]);
    }
    Ok(comparison.finish())
}

/// The hostile rays of [`tray_shadow_cases`] reach the dispatch (the count uniform and
/// the workgroup count follow the case list) and the two twins agree on every one of them.
#[test]
fn the_tray_lookup_matches_the_cpu_on_hostile_rays() {
    let name = "the_tray_lookup_matches_the_cpu_on_hostile_rays";
    let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(name) else {
        return;
    };
    let map = build_tray_shadow_check_map();
    let cases = tray_shadow_cases(&map);
    assert!(
        cases.len() > 4096,
        "the hostile rays follow the random ones"
    );
    let result = run_tray_shadow_lookup(&ctx, &map).expect("the tray shadow lookup check runs");
    assert!(result.passed(), "{result:?}");
}

/// A shadow map whose header word 2 (the cell count per side) is 0 reads as a one-cell map: the
/// shader floors the count with `max(u32(tray_shadow[2]), 1u)` so `n - 1u` never wraps. The CPU
/// twin is the one-cell map (`resolution` 1 holds the same data block); a map with 0 cells cannot
/// be built on the CPU. Without the floor the GPU indexes with a wrapped 4-billion cell and the
/// factors differ from the one-cell twin.
#[test]
fn a_tray_shadow_map_with_a_zero_cell_count_reads_as_one_cell_like_the_cpu() {
    let name = "a_tray_shadow_map_with_a_zero_cell_count_reads_as_one_cell_like_the_cpu";
    let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(name) else {
        return;
    };
    let one_cell = TrayShadowMap::from_parts(
        -1.0,
        [0.1, -0.2],
        2.5,
        1,
        (0..20_u8)
            .map(|band| 0.1_f32.mul_add(f32::from(band), 0.25))
            .collect(),
        vec![[1.0; 3]; 1],
        crate::optics::raytracer::environment::TrayShadowKey(92),
    );
    let mut words = pack_gpu_words(&one_cell);
    assert_eq!(words[2], 1.0, "header word 2 holds the cell count");
    words[2] = 0.0;
    let result = lookup_with_words(&ctx, &one_cell, &words)
        .expect("the tray shadow lookup with an altered header runs");
    assert!(result.passed(), "{result:?}");
}

#[test]
fn the_tray_shadow_lookup_matches_the_cpu() {
    let Some(ctx) = crate::renderer::gpu::merge_tests::context_or_skip(
        "the_tray_shadow_lookup_matches_the_cpu",
    ) else {
        return;
    };
    let result = run_tray_shadow_lookup(&ctx, &build_tray_shadow_check_map())
        .expect("the tray shadow lookup check runs");
    assert!(result.passed(), "{result:?}");
}
