//! Tier 2 check for `EnvironmentMap::sample`'s continuous 2D importance sampling
//! (`dist2d_sample`).

use glam::Vec3;

use crate::renderer::{
    env_map::EnvRotation,
    env_map_gpu::HdrEnvGpuData,
    gpu::{
        compute,
        self_check_error::{InCheck, SelfCheck},
        transport_check::{UlpAccumulator, UlpCheckResult},
    },
};

use super::synthetic_test_map;

/// One input case for the dist2d sample check: the two uniform randoms and the HDR map's yaw as
/// `(cos, sin)` (`(1, 0)` is the identity).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Dist2dSampleCase {
    u0: f32,
    u1: f32,
    rot_cos: f32,
    rot_sin: f32,
}

const _: () = assert!(size_of::<Dist2dSampleCase>() == 16);

const DIST2D_SAMPLE_ULP_BUDGET: u32 = 48;
const DIST2D_SAMPLE_ABS_FLOOR: f32 = 1e-5;

/// Map yaw (radians) of the rotated half of the case table.
const ROTATED_HALF_YAW: f32 = 0.7;

/// The `(u0, u1)` pairs of the check: a dense grid plus adversarial points. The case table runs
/// them twice, unrotated and then with a [`ROTATED_HALF_YAW`] map yaw.
fn build_dist2d_sample_pairs() -> Vec<(f32, f32)> {
    let mut cases = Vec::new();
    let steps = 14;
    for i in 0..=steps {
        let u0 = (i as f32 / steps as f32).mul_add(0.998, 0.001);
        for j in 0..=steps {
            let u1 = (j as f32 / steps as f32).mul_add(0.998, 0.001);
            cases.push((u0, u1));
        }
    }
    let adversarial = [
        (0.0f32, 0.0f32),
        (0.0, 0.5),
        (0.5, 0.0),
        (0.999_999, 0.999_999),
        (1e-6, 1e-6),
        (0.5, 0.999_999),
        (0.999_999, 0.5),
        (0.25, 0.75),
        (0.75, 0.25),
    ];
    cases.extend_from_slice(&adversarial);
    cases
}

/// The case table: every pair of [`build_dist2d_sample_pairs`] unrotated, then every pair again
/// with a [`ROTATED_HALF_YAW`] map yaw.
fn build_dist2d_sample_cases() -> Vec<Dist2dSampleCase> {
    let pairs = build_dist2d_sample_pairs();
    let mut cases = Vec::with_capacity(pairs.len() * 2);
    for rotation in [
        EnvRotation::IDENTITY,
        EnvRotation::from_yaw(ROTATED_HALF_YAW),
    ] {
        let [rot_cos, rot_sin] = rotation.cos_sin();
        for &(u0, u1) in &pairs {
            cases.push(Dist2dSampleCase {
                u0,
                u1,
                rot_cos,
                rot_sin,
            });
        }
    }
    cases
}

/// `|dir.y|` above which [`run_dist2d_sample`] compares `pdf * sin(theta)` (each side's own
/// `sin(theta)`, read off its own returned direction) instead of the raw pdf.
///
/// The solid-angle pdf is `pdf_uv / (2 PI^2 sin(theta))`, so near either pole a small error in
/// `sin(theta)` is a large relative pdf error. Near the south pole the spacing of `v` (`6e-8`)
/// sets the error, and near the north pole WGSL's `sin` is bounded only absolutely. Both sides
/// are self-consistent, so the ULP comparison is meaningless there. `pdf * sin(theta)` cancels
/// the `1/sin(theta)` amplification and compares the well-conditioned `pdf_uv / (2 PI^2)`. The
/// band `|y| < 0.998` (`1 - v > 0.02`) keeps the south-pole error under the budget. The north
/// pole uses the same band.
const POLE_CONDITIONING_Y: f32 = 0.998;

/// `sin(theta)` of a unit direction, `|(x, z)|` -- the same expression
/// `EnvironmentMap::pdf` uses.
fn sin_theta_of(dir: Vec3) -> f32 {
    dir.x.hypot(dir.z)
}

/// One dispatch of `dist2d_sample_main` over `cases` with the map yaw `rotation` in the uniform:
/// seven floats per case (direction, color, pdf).
fn dispatch_half(
    ctx: &crate::renderer::gpu::GpuContext,
    pipeline: &wgpu::ComputePipeline,
    gpu_data: &HdrEnvGpuData,
    dims: &wgpu::Buffer,
    rotation: EnvRotation,
    cases: &[Dist2dSampleCase],
) -> SelfCheck<Vec<f32>> {
    let total = cases.len();
    let params_buf = super::upload_probe_params(&ctx.device, &super::probe_params(rotation));
    let in_buf = compute::upload(
        &ctx.device,
        "dist2d sample in",
        cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "dist2d sample out",
        total * 7,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let mut bindings = vec![(1, &params_buf), (69, &in_buf), (70, &out_buf)];
    bindings.extend(super::hdr_bindings(gpu_data));
    // The `hdr_env_dims` binding (11) is the caller's buffer, not the map's own.
    for binding in &mut bindings {
        if binding.0 == 11 {
            binding.1 = dims;
        }
    }
    let bind_group =
        compute::bind_buffers(&ctx.device, "dist2d sample bind group", pipeline, &bindings);
    let workgroups = u32::try_from(total)
        .expect("the case count fits u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("nee::dist2d_sample")?;
    ctx.checked_readback(&out_buf, total * 7, "nee::dist2d_sample")
}

/// Runs the Tier 2 check for
/// [`EnvironmentMap::sample`](crate::renderer::env_map::EnvironmentMap::sample).
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when a dispatch or a readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_dist2d_sample(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<Dist2dSampleCase>> {
    let map = synthetic_test_map();
    let gpu_data = HdrEnvGpuData::upload(&ctx.device, &map)?;
    let cases = build_dist2d_sample_cases();
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "dist2d_sample_main",
        &super::probe_source(),
        "dist2d_sample_main",
    );
    // The shipped `dist2d_sample` reads the map's yaw from `params` (`hdr_rot()`), so the two
    // halves of the case table (unrotated, then rotated) are two dispatches.
    let half = cases.len() / 2;
    let mut gpu_out: Vec<f32> = Vec::with_capacity(cases.len() * 7);
    for (rotation, part) in [
        (EnvRotation::IDENTITY, &cases[..half]),
        (EnvRotation::from_yaw(ROTATED_HALF_YAW), &cases[half..]),
    ] {
        gpu_out.extend(dispatch_half(
            ctx,
            &pipeline,
            &gpu_data,
            &gpu_data.dims,
            rotation,
            part,
        )?);
    }

    let mut acc = UlpAccumulator::new(
        "dist2d_sample",
        DIST2D_SAMPLE_ULP_BUDGET,
        DIST2D_SAMPLE_ABS_FLOOR,
    );
    let rotated_from = cases.len() / 2;
    let rotated = EnvRotation::from_yaw(ROTATED_HALF_YAW);
    for (idx, case) in cases.iter().enumerate() {
        let rotation = if idx < rotated_from {
            EnvRotation::IDENTITY
        } else {
            rotated
        };
        let (cpu_dir, cpu_rgb, cpu_pdf) = map.sample_rotated(case.u0, case.u1, rotation);
        let base = idx * 7;
        for (c_idx, comp) in ["dir_x", "dir_y", "dir_z"].iter().enumerate() {
            acc.record(case, comp, cpu_dir[c_idx], gpu_out[base + c_idx]);
        }
        for (c_idx, comp) in ["rgb_r", "rgb_g", "rgb_b"].iter().enumerate() {
            acc.record(case, comp, cpu_rgb[c_idx], gpu_out[base + 3 + c_idx]);
        }
        let gpu_pdf = gpu_out[base + 6];
        if cpu_dir.y.abs() > POLE_CONDITIONING_Y {
            let gpu_dir = Vec3::new(gpu_out[base], gpu_out[base + 1], gpu_out[base + 2]);
            acc.record(
                case,
                "pdf*sin_theta (pole, see POLE_CONDITIONING_Y)",
                cpu_pdf * sin_theta_of(cpu_dir),
                gpu_pdf * sin_theta_of(gpu_dir),
            );
        } else {
            acc.record(case, "pdf", cpu_pdf, gpu_pdf);
        }
    }
    Ok(acc.finish())
}

/// Height of the one-column map of [`run_dist2d_sample_zero_width`].
const ZERO_WIDTH_MAP_HEIGHT: usize = 8;

/// The shipped `dist2d_sample` color with a `hdr_env_dims` that says width 0, against the CPU on
/// the one-column map the kernel then reads.
///
/// The megakernel's `hdr_env_sample_bilinear` takes `max(hdr_env_dims.width, 1u)` and reads its
/// columns through `hdr_wrap_x` of `transport_physics/05_nee_env_sampling.wgsl`, which floors the
/// width at 1. The texel and distribution buffers hold a one-column map of
/// [`ZERO_WIDTH_MAP_HEIGHT`] rows, the dims buffer says `0 x ZERO_WIDTH_MAP_HEIGHT`, and the CPU
/// reference is `EnvironmentMap::sample_rotated` of that one-column map. Without the floor in
/// `hdr_wrap_x` (or in the width read) the column index is out of range and the color differs.
///
/// # Errors
///
/// As [`run_dist2d_sample`].
///
/// # Panics
///
/// On `wgpu` API misuse.
pub fn run_dist2d_sample_zero_width(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<Dist2dSampleCase>> {
    let pixels: Vec<[f32; 3]> = (0..ZERO_WIDTH_MAP_HEIGHT)
        .map(|y| {
            let v = y as f32 / ZERO_WIDTH_MAP_HEIGHT as f32;
            [
                0.3f32.mul_add(v, 0.2),
                0.6f32.mul_add(v, 0.1),
                0.5f32.mul_add(-v, 0.9),
            ]
        })
        .collect();
    let map = crate::renderer::env_map::EnvironmentMap::from_rgb(1, ZERO_WIDTH_MAP_HEIGHT, pixels)
        .expect("a one-column map is self-consistent by construction");
    let height = u32::try_from(ZERO_WIDTH_MAP_HEIGHT).expect("a small height");
    run_with_dims(ctx, &map, [0, height, 0, 0], "dist2d_sample (hdr width 0)")
}

/// Width of the one-row map of [`run_dist2d_sample_zero_height`].
const ZERO_HEIGHT_MAP_WIDTH: usize = 8;

/// The shipped `dist2d_sample` color with a `hdr_env_dims` that says height 0, against the CPU.
///
/// The CPU reference runs on the one-row map the kernel then reads: `hdr_clamp_y` of
/// `transport_physics/05_nee_env_sampling.wgsl` floors the height at 1, so every row index is 0.
///
/// # Errors
///
/// As [`run_dist2d_sample`].
///
/// # Panics
///
/// On `wgpu` API misuse.
pub fn run_dist2d_sample_zero_height(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<Dist2dSampleCase>> {
    let pixels: Vec<[f32; 3]> = (0..ZERO_HEIGHT_MAP_WIDTH)
        .map(|x| {
            let u = x as f32 / ZERO_HEIGHT_MAP_WIDTH as f32;
            [
                0.3f32.mul_add(u, 0.2),
                0.5f32.mul_add(-u, 0.9),
                0.6f32.mul_add(u, 0.1),
            ]
        })
        .collect();
    let map = crate::renderer::env_map::EnvironmentMap::from_rgb(ZERO_HEIGHT_MAP_WIDTH, 1, pixels)
        .expect("a one-row map is self-consistent by construction");
    let width = u32::try_from(ZERO_HEIGHT_MAP_WIDTH).expect("a small width");
    run_with_dims(ctx, &map, [width, 0, 0, 0], "dist2d_sample (hdr height 0)")
}

/// The color of `dist2d_sample_main` with the dims buffer `dims` (replacing the map's own),
/// against `EnvironmentMap::sample_rotated` of `map`.
fn run_with_dims(
    ctx: &crate::renderer::gpu::GpuContext,
    map: &crate::renderer::env_map::EnvironmentMap,
    dims: [u32; 4],
    label: &'static str,
) -> SelfCheck<UlpCheckResult<Dist2dSampleCase>> {
    let gpu_data = HdrEnvGpuData::upload(&ctx.device, map)?;
    let zero_width_dims = compute::upload(
        &ctx.device,
        "dist2d sample dims (zero side)",
        &dims,
        wgpu::BufferUsages::UNIFORM,
    );
    let cases: Vec<Dist2dSampleCase> = build_dist2d_sample_pairs()
        .into_iter()
        .map(|(u0, u1)| Dist2dSampleCase {
            u0,
            u1,
            rot_cos: 1.0,
            rot_sin: 0.0,
        })
        .collect();
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "dist2d_sample_main",
        &super::probe_source(),
        "dist2d_sample_main",
    );
    let gpu_out = dispatch_half(
        ctx,
        &pipeline,
        &gpu_data,
        &zero_width_dims,
        EnvRotation::IDENTITY,
        &cases,
    )?;
    let mut acc = UlpAccumulator::new(label, DIST2D_SAMPLE_ULP_BUDGET, DIST2D_SAMPLE_ABS_FLOOR);
    for (idx, case) in cases.iter().enumerate() {
        let (_, cpu_rgb, _) = map.sample_rotated(case.u0, case.u1, EnvRotation::IDENTITY);
        for (c_idx, comp) in ["rgb_r", "rgb_g", "rgb_b"].iter().enumerate() {
            acc.record(case, comp, cpu_rgb[c_idx], gpu_out[idx * 7 + 3 + c_idx]);
        }
    }
    Ok(acc.finish())
}
