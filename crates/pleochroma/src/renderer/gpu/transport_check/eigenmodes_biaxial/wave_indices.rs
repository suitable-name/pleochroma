//! Tier 2 check for `BiaxialIndicatrix::wave_indices`.

use glam::Vec3;

use crate::{
    optics::birefringence::{BiaxialIndicatrix, alpha_axis_from_turn},
    renderer::gpu::{
        compute,
        transport_check::{SHADER_SRC, UlpAccumulator, UlpCheckResult},
    },
};

use super::{biaxial_test_directions_index_stable, biaxial_test_indicatrices};

/// One input case for the biaxial wave indices check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BiaxialWaveIndicesCase {
    n_alpha: f32,
    n_beta: f32,
    n_gamma: f32,
    _pad0: f32,
    gamma_axis: [f32; 3],
    _pad1: f32,
    wave_normal: [f32; 3],
    _pad2: f32,
    /// `.xyz` the requested alpha direction, `.w` 1.0 when set (the framed pin); all zero
    /// is the gamma-only completion.
    a_axis_and_flag: [f32; 4],
}

/// Budget and absolute floor of the check.
///
/// The indices come from Fresnel's quadratic solved in the unknown shifted to the middle
/// coefficient, whose discriminant is a sum of two non-negative terms: nothing cancels. An `f32`
/// prototype of the solve stays within 2.5e-7 of the exact index, so the CPU-GPU difference is
/// expected within a few ULP and the 64 ULP budget carries the check; the floor only covers values
/// near zero. The 1e-6 floor is derived from that prototype, not measured on a GPU: the next
/// hardware run measures it. The direction filter ([`biaxial_test_directions_index_stable`])
/// is unchanged. The floor stays far below the index error of a wrong axis or coefficient (the
/// synthetic indicatrix's principal indices differ by 0.05 and 0.1).
const BIAXIAL_WAVE_INDICES_ULP_BUDGET: u32 = 64;
const BIAXIAL_WAVE_INDICES_ABS_FLOOR: f32 = 1e-6;

/// The fewest cases every indicatrix (each real material and the synthetic one) contributes, so
/// that a direction filter that removes everything for a material fails loudly instead of
/// leaving it unchecked.
const MIN_CASES_PER_INDICATRIX: usize = 3;

fn build_biaxial_wave_indices_cases() -> Vec<BiaxialWaveIndicesCase> {
    let mut cases = Vec::new();
    for (name, n_alpha, n_beta, n_gamma, gamma_axis) in biaxial_test_indicatrices() {
        // Degenerate wave normals (zero, NaN component) in the gamma-only completion. The CPU
        // normalises with `normalize_or_zero`; whether the GPU agrees is what they pin. The
        // expected behaviour was not known when these were added: the first run decides.
        for wave_normal in [
            Vec3::ZERO,
            Vec3::new(f32::NAN, 0.0, 1.0),
            Vec3::new(0.3, f32::NAN, 0.5),
        ] {
            cases.push(BiaxialWaveIndicesCase {
                n_alpha,
                n_beta,
                n_gamma,
                _pad0: 0.0,
                gamma_axis: gamma_axis.to_array(),
                _pad1: 0.0,
                wave_normal: wave_normal.to_array(),
                _pad2: 0.0,
                a_axis_and_flag: [0.0; 4],
            });
        }
        // The minimum-count guard below counts the regular cases only.
        let before = cases.len();
        // The gamma-only completion (flag 0), then the same indicatrix with its alpha
        // direction turned about gamma (the full crystal frame, `GemMaterial::alpha_axis`):
        // the GPU `biaxial_axes` with the flag set, against
        // `BiaxialIndicatrix::from_oriented_frame`. Each frame filters the directions on its
        // own indicatrix, because turning alpha moves the optic axes. A direction clear of
        // them in the completion can sit next to one in a turned frame.
        let frames = [
            None,
            Some(alpha_axis_from_turn(gamma_axis, 90.0)),
            Some(alpha_axis_from_turn(gamma_axis, 37.0)),
        ];
        for alpha_axis in frames {
            let a_axis_and_flag = alpha_axis.map_or([0.0; 4], |a| [a.x, a.y, a.z, 1.0]);
            for wave_normal in biaxial_test_directions_index_stable(
                n_alpha, n_beta, n_gamma, gamma_axis, alpha_axis,
            ) {
                cases.push(BiaxialWaveIndicesCase {
                    n_alpha,
                    n_beta,
                    n_gamma,
                    _pad0: 0.0,
                    gamma_axis: gamma_axis.to_array(),
                    _pad1: 0.0,
                    wave_normal: wave_normal.to_array(),
                    _pad2: 0.0,
                    a_axis_and_flag,
                });
            }
        }
        assert!(
            cases.len() >= before + MIN_CASES_PER_INDICATRIX,
            "the wave-indices bank holds {} cases for {name}, fewer than {MIN_CASES_PER_INDICATRIX}",
            cases.len() - before
        );
    }
    cases
}

/// Runs the biaxial wave indices check against the CPU reference.
///
/// # Panics
///
/// Panics if the number of cases does not fit in `u32`, which the fixed case table never reaches.
#[must_use]
pub fn run_biaxial_wave_indices(
    ctx: &crate::renderer::gpu::GpuContext,
) -> UlpCheckResult<BiaxialWaveIndicesCase> {
    let cases = build_biaxial_wave_indices_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "biaxial wave indices in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "biaxial wave indices out",
        total * 2,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "biaxial_wave_indices_main",
        SHADER_SRC,
        "biaxial_wave_indices_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "biaxial wave indices bind group",
        &pipeline,
        &[(36, &in_buf), (37, &out_buf)],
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
    );
    let gpu_out: Vec<f32> = compute::readback(&ctx.device, &ctx.queue, &out_buf, total * 2);

    let mut acc = UlpAccumulator::new(
        "BiaxialIndicatrix::wave_indices",
        BIAXIAL_WAVE_INDICES_ULP_BUDGET,
        BIAXIAL_WAVE_INDICES_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        // Expected values come from the CPU twin, never hard-coded: the framed constructor
        // when the flag is set, else the gamma-only completion.
        let framed = case.a_axis_and_flag[3] > 0.5;
        let alpha_axis = framed.then(|| {
            Vec3::new(
                case.a_axis_and_flag[0],
                case.a_axis_and_flag[1],
                case.a_axis_and_flag[2],
            )
        });
        let ind = BiaxialIndicatrix::from_oriented_frame(
            case.n_alpha,
            case.n_beta,
            case.n_gamma,
            Vec3::from_array(case.gamma_axis),
            alpha_axis,
        );
        let (n_slow, n_fast) = ind.wave_indices(Vec3::from_array(case.wave_normal));
        let (gpu_slow, gpu_fast) = (gpu_out[idx * 2], gpu_out[idx * 2 + 1]);
        if is_degenerate_normal(case.wave_normal) {
            // `ulp_distance` reports the maximum for a NaN, so a degenerate normal compares the
            // is-finite flag of each index (0 when CPU and GPU agree, else 1), then the values
            // themselves only where both sides are finite.
            for (name, cpu, gpu) in [("n_slow", n_slow, gpu_slow), ("n_fast", n_fast, gpu_fast)] {
                let mismatch = if cpu.is_finite() == gpu.is_finite() {
                    0.0
                } else {
                    1.0
                };
                acc.record(case, "degenerate_finite", 0.0, mismatch);
                if cpu.is_finite() && gpu.is_finite() {
                    acc.record(case, name, cpu, gpu);
                }
            }
            continue;
        }
        acc.record(case, "n_slow", n_slow, gpu_slow);
        acc.record(case, "n_fast", n_fast, gpu_fast);
    }
    acc.finish()
}

/// True for a wave normal that is the zero vector or has a non-finite component.
fn is_degenerate_normal(wave_normal: [f32; 3]) -> bool {
    wave_normal == [0.0; 3] || wave_normal.iter().any(|c| !c.is_finite())
}
