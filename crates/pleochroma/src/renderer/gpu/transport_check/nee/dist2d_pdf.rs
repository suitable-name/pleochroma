//! Tier 2 check for `EnvironmentMap::pdf`'s piecewise-constant lookup (the shipped `dist2d_pdf`,
//! called through `shaders/nee_probe.wgsl`).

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

/// One input case for the dist2d pdf check: a world direction and the HDR map's yaw as
/// `(cos, sin, 0, 0)` (`(1, 0)` is the identity).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Dist2dPdfCase {
    dir: [f32; 3],
    _pad0: f32,
    rot: [f32; 4],
}

const _: () = assert!(size_of::<Dist2dPdfCase>() == 32);

/// Map yaw (radians) of the rotated half of the case table.
const ROTATED_HALF_YAW: f32 = 0.7;

const DIST2D_PDF_ULP_BUDGET: u32 = 32;
const DIST2D_PDF_ABS_FLOOR: f32 = 1e-5;

/// Every direction here must map to a `(u, v)` strictly inside a texel of the 8x4
/// [`super::synthetic_test_map`], never onto a bucket edge.
///
/// `EnvironmentMap::pdf` is piecewise constant and jumps at every texel edge, and neighbouring
/// texels differ by up to 10x in luminance. A direction on an edge can land in either texel,
/// depending on the last ULP of `atan2`/`acos`. The grid is therefore offset off the edges,
/// and the hand-picked directions avoid `phi` multiples of `PI/8` and `theta` multiples of
/// `PI/4`. The near-pole picks carry a small `x` so `phi` is neither `0` nor `PI`. The two
/// poles stay, since both sides return exactly `0.0` there.
fn build_dist2d_pdf_directions() -> Vec<Vec3> {
    let mut dirs = Vec::new();
    let hand_picked = [
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::new(0.007, 0.9999, 0.01).normalize(),
        Vec3::new(0.007, -0.9999, 0.01).normalize(),
        Vec3::new(0.3, 0.4, 0.5).normalize(),
        Vec3::new(-1.0, 2.0, -0.5).normalize(),
        Vec3::new(0.9, -0.1, -0.2).normalize(),
        Vec3::new(-0.2, -0.7, 0.6).normalize(),
    ];
    dirs.extend_from_slice(&hand_picked);
    for theta_i in 0..10 {
        let theta = (theta_i as f32 + 0.37) * std::f32::consts::PI / 10.0;
        let (sin_t, cos_t) = theta.sin_cos();
        for phi_i in 0..16 {
            let phi = (phi_i as f32 + 0.29) * 2.0 * std::f32::consts::PI / 16.0;
            let (sin_p, cos_p) = phi.sin_cos();
            dirs.push(Vec3::new(sin_t * sin_p, cos_t, sin_t * cos_p));
        }
    }
    dirs
}

/// The case table: every direction of [`build_dist2d_pdf_directions`] unrotated, then every
/// direction again with a [`ROTATED_HALF_YAW`] map yaw. The pdf is looked up at `to_map(dir)`,
/// so the rotated half passes `to_world(d)` of each edge-avoiding map-frame direction `d`: its
/// `to_map` lands back on `d` (to rounding), never on a bucket edge.
fn build_dist2d_pdf_cases() -> Vec<Dist2dPdfCase> {
    let dirs = build_dist2d_pdf_directions();
    let mut cases = Vec::with_capacity(dirs.len() * 2);
    for rotation in [
        EnvRotation::IDENTITY,
        EnvRotation::from_yaw(ROTATED_HALF_YAW),
    ] {
        let [rot_cos, rot_sin] = rotation.cos_sin();
        for &d in &dirs {
            cases.push(Dist2dPdfCase {
                dir: rotation.to_world(d).to_array(),
                _pad0: 0.0,
                rot: [rot_cos, rot_sin, 0.0, 0.0],
            });
        }
    }
    cases
}

/// Runs the Tier 2 check for
/// [`EnvironmentMap::pdf`](crate::renderer::env_map::EnvironmentMap::pdf).
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when a dispatch or a readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_dist2d_pdf(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<Dist2dPdfCase>> {
    let map = synthetic_test_map();
    let gpu_data = HdrEnvGpuData::upload(&ctx.device, &map)?;
    let cases = build_dist2d_pdf_cases();
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "dist2d_pdf_main",
        &super::probe_source(),
        "dist2d_pdf_main",
    );
    // The shipped `dist2d_pdf` reads the map's yaw from `params` (`hdr_rot()`): the unrotated and
    // the rotated half of the case table are two dispatches.
    let half = cases.len() / 2;
    let mut gpu_out: Vec<f32> = Vec::with_capacity(cases.len());
    for (rotation, part) in [
        (EnvRotation::IDENTITY, &cases[..half]),
        (EnvRotation::from_yaw(ROTATED_HALF_YAW), &cases[half..]),
    ] {
        let total = part.len();
        let params_buf = super::upload_probe_params(&ctx.device, &super::probe_params(rotation));
        let in_buf = compute::upload(
            &ctx.device,
            "dist2d pdf in",
            part,
            wgpu::BufferUsages::STORAGE,
        );
        let out_buf = compute::zeroed_buffer::<f32>(
            &ctx.device,
            "dist2d pdf out",
            total,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let bind_group = compute::bind_buffers(
            &ctx.device,
            "dist2d pdf bind group",
            &pipeline,
            &[
                (1, &params_buf),
                (12, &gpu_data.dist_func),
                (14, &gpu_data.dist_dims),
                (71, &in_buf),
                (72, &out_buf),
            ],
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
        .in_check("nee::dist2d_pdf")?;
        let part_out: Vec<f32> = ctx.checked_readback(&out_buf, total, "nee::dist2d_pdf")?;
        gpu_out.extend(part_out);
    }

    let mut acc = UlpAccumulator::new("dist2d_pdf", DIST2D_PDF_ULP_BUDGET, DIST2D_PDF_ABS_FLOOR);
    let rotated_from = cases.len() / 2;
    let rotated = EnvRotation::from_yaw(ROTATED_HALF_YAW);
    for (idx, case) in cases.iter().enumerate() {
        let rotation = if idx < rotated_from {
            EnvRotation::IDENTITY
        } else {
            rotated
        };
        let cpu = map.pdf_rotated(Vec3::from_array(case.dir), rotation);
        acc.record(case, "pdf", cpu, gpu_out[idx]);
    }
    Ok(acc.finish())
}

#[cfg(test)]
mod numerical_contract_tests {
    use super::*;
    use crate::renderer::gpu::test_support::require_gpu;

    const DIRECTION_CASES: [[f32; 4]; 10] = [
        [0.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, -1.0, -0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, 0.0],
        [1e-4, 1.0, 0.0, 0.0],
        [1e-4, -1.0, 0.0, 0.0],
        [1e30, 1e30, 0.0, 0.0],
        [1e-30, 1e-30, 0.0, 0.0],
    ];

    fn expected_coordinates() -> [[f64; 2]; DIRECTION_CASES.len()] {
        // The small-angle cases are right triangles with a horizontal leg of 1e-4 and
        // a unit vertical leg. The signs in the remaining fixtures give quarter turns.
        let polar_offset = f64::from(DIRECTION_CASES[6][0]).atan() / std::f64::consts::PI;
        [
            [0.0, 0.5],
            [0.0, 0.0],
            [0.5, 1.0],
            [0.25, 0.5],
            [0.75, 0.5],
            [0.5, 0.5],
            [0.25, polar_offset],
            [0.25, 1.0 - polar_offset],
            [0.25, 0.25],
            [0.25, 0.25],
        ]
    }

    fn assert_coordinates(label: &str, observed: &[[f32; 2]], tolerance: f64) {
        let expected = expected_coordinates();
        assert_eq!(observed.len(), expected.len());
        for (i, (actual, target)) in observed.iter().zip(expected).enumerate() {
            for (a, b) in actual.iter().zip(target) {
                assert!(
                    (f64::from(*a) - b).abs() <= tolerance,
                    "{label} case {i}: got {actual:?}, expected {target:?}"
                );
            }
        }
    }

    #[test]
    fn gpu_hdr_angles_match_cardinals_poles_and_scale_extremes() {
        let Some(ctx) = require_gpu() else {
            return;
        };
        let cases = compute::upload(
            &ctx.device,
            "HDR angle cases",
            &DIRECTION_CASES,
            wgpu::BufferUsages::STORAGE,
        );
        for (name, unit, function) in [
            (
                "transport",
                super::super::MEGAKERNEL_SRC,
                "hdr_direction_to_uv",
            ),
            (
                "staged transport",
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/spectral_transport_staged.generated.wgsl"
                )),
                "hdr_direction_to_uv",
            ),
            (
                "sorted wavefront",
                include_str!(concat!(env!("OUT_DIR"), "/sorted_wavefront.generated.wgsl")),
                "hdr_direction_to_uv",
            ),
            (
                "event wavefront NEE",
                include_str!(concat!(env!("OUT_DIR"), "/ew_nee_hg.generated.wgsl")),
                "hdr_direction_to_uv",
            ),
            (
                "environment check",
                include_str!(concat!(env!("OUT_DIR"), "/environment.generated.wgsl")),
                "hdr_direction_to_uv",
            ),
            (
                "Whitted",
                include_str!(concat!(env!("OUT_DIR"), "/whitted.generated.wgsl")),
                "wt_hdr_uv",
            ),
        ] {
            let output = compute::upload(
                &ctx.device,
                "HDR angle results",
                &[[f32::NAN; 2]; DIRECTION_CASES.len()],
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            );
            let source = format!(
                "{unit}\n
                @group(0) @binding(250) var<storage, read> angles_in: array<vec4<f32>>;
                @group(0) @binding(251) var<storage, read_write> angles_out: array<vec2<f32>>;
                @compute @workgroup_size(64)
                fn hdr_angles(@builtin(global_invocation_id) id: vec3<u32>) {{
                    if (id.x < arrayLength(&angles_in)) {{
                        angles_out[id.x] = {function}(angles_in[id.x].xyz);
                    }}
                }}"
            );
            let pipeline =
                compute::create_compute_pipeline(&ctx.device, name, &source, "hdr_angles");
            let bindings = compute::bind_buffers(
                &ctx.device,
                name,
                &pipeline,
                &[(250, &cases), (251, &output)],
            );
            compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bindings, (1, 1, 1))
                .expect("HDR angle dispatch");
            let observed: Vec<[f32; 2]> = ctx
                .checked_readback(&output, DIRECTION_CASES.len(), name)
                .expect("HDR angle readback");
            assert_coordinates(name, &observed, 2e-6);
        }
    }
}
