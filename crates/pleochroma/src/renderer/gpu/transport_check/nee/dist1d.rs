//! Tier 2 check for `Distribution1D::find_bucket`'s binary search
//! (the shipped `dist1d_find_bucket`, called through `shaders/nee_probe.wgsl`).

use crate::renderer::{
    env_map::{Distribution1D, Distribution2D},
    env_map_gpu::HdrEnvGpuData,
    gpu::{
        compute,
        self_check_error::{InCheck, SelfCheck},
        transport_check::{UlpAccumulator, UlpCheckResult},
    },
};

use super::synthetic_test_map;

/// One input case for the dist1d find bucket check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Dist1dFindBucketCase {
    cdf_start: u32,
    count: u32,
    u: f32,
    _pad0: f32,
}

const _: () = assert!(size_of::<Dist1dFindBucketCase>() == 16);

fn build_dist1d_find_bucket_cases(
    map: &crate::renderer::env_map::EnvironmentMap,
) -> (Vec<Dist1dFindBucketCase>, Vec<usize>) {
    let mut cases = Vec::new();
    let mut cpu_expected = Vec::new();
    let width = u32::try_from(map.width()).expect("an environment map width fits u32");
    let height = u32::try_from(map.height()).expect("an environment map height fits u32");
    let dist: &Distribution2D = map.distribution();

    let fixed_u = [
        0.0f32, 0.001, 0.05, 0.12, 0.25, 0.38, 0.5, 0.63, 0.77, 0.89, 0.95, 0.999, 1.0,
    ];
    // The fixed draws plus every CDF knot of the distribution itself: a draw exactly on a knot
    // is where `cdf[i] <= u` flips, and where a zero-width bucket (equal neighbouring knots)
    // decides which of the equal knots the search lands on.
    let draws_for = |dist: &Distribution1D| -> Vec<f32> {
        let mut draws = fixed_u.to_vec();
        draws.extend_from_slice(dist.cdf());
        draws
    };

    // Conditional distributions (rows)
    for (row_idx, row_dist) in dist.conditional().iter().enumerate() {
        let row_dist: &Distribution1D = row_dist;
        let cdf_start = u32::try_from(row_idx).expect("a map row index fits u32") * (width + 1);
        for u in draws_for(row_dist) {
            cases.push(Dist1dFindBucketCase {
                cdf_start,
                count: width,
                u,
                _pad0: 0.0,
            });
            cpu_expected.push(row_dist.find_bucket(u));
        }
    }

    // Marginal distribution
    let marginal = dist.marginal();
    let marginal_cdf_start = height * (width + 1);
    for u in draws_for(marginal) {
        cases.push(Dist1dFindBucketCase {
            cdf_start: marginal_cdf_start,
            count: height,
            u,
            _pad0: 0.0,
        });
        cpu_expected.push(marginal.find_bucket(u));
    }

    (cases, cpu_expected)
}

/// A 16x4 map whose rows hold runs of black texels, so the CDFs have zero-width buckets.
///
/// Row 0 is all black (the uniform fallback), row 1 has a black run in the middle, row 2 has a
/// single lit texel and row 3 is lit everywhere. The marginal then carries a zero-weight bucket.
fn black_run_map() -> crate::renderer::env_map::EnvironmentMap {
    let width = 16;
    let height = 4;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let lit = match y {
                0 => false,
                1 => !(3..10).contains(&x),
                2 => x == 7,
                _ => true,
            };
            pixels.push(if lit {
                [
                    0.1f32.mul_add(x as f32, 0.2),
                    0.5,
                    0.05f32.mul_add(y as f32, 0.3),
                ]
            } else {
                [0.0, 0.0, 0.0]
            });
        }
    }
    crate::renderer::env_map::EnvironmentMap::from_rgb(width, height, pixels)
        .expect("valid black-run env map")
}

/// Runs the Tier 2 check for [`Distribution1D::find_bucket`].
///
/// Covers the smooth synthetic map and a map with black texel runs (zero-width buckets).
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when a dispatch or a readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_dist1d_find_bucket(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<Dist1dFindBucketCase>> {
    let mut acc = UlpAccumulator::new("dist1d_find_bucket", 0, 0.0);
    for map in [synthetic_test_map(), black_run_map()] {
        record_map(ctx, &map, &mut acc)?;
    }
    Ok(acc.finish())
}

/// Dispatches the bucket search for one map and records every comparison into `acc`.
fn record_map(
    ctx: &crate::renderer::gpu::GpuContext,
    map: &crate::renderer::env_map::EnvironmentMap,
    acc: &mut UlpAccumulator<Dist1dFindBucketCase>,
) -> SelfCheck<()> {
    let gpu_data = HdrEnvGpuData::upload(&ctx.device, map)?;
    let (cases, cpu_expected) = build_dist1d_find_bucket_cases(map);
    let total = cases.len();

    let in_buf = compute::upload(
        &ctx.device,
        "dist1d find bucket in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<u32>(
        &ctx.device,
        "dist1d find bucket out",
        total,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "dist1d_find_bucket_main",
        &super::probe_source(),
        "dist1d_find_bucket_main",
    );
    // The shipped `dist1d_find_bucket` reads `dist_cdf` (binding 13).
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "dist1d find bucket bind group",
        &pipeline,
        &[(13, &gpu_data.dist_cdf), (67, &in_buf), (68, &out_buf)],
    );
    let workgroups = u32::try_from(total)
        .expect("the case count fits u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("nee::dist1d")?;
    let gpu_out: Vec<u32> = ctx.checked_readback(&out_buf, total, "nee::dist1d")?;

    for (idx, case) in cases.iter().enumerate() {
        acc.record(
            case,
            "bucket",
            cpu_expected[idx] as f32,
            gpu_out[idx] as f32,
        );
    }
    Ok(())
}
