//! Tier 2 check for `BiaxialIndicatrix::mode_poynting_dir`.

use glam::Vec3;

use crate::renderer::gpu::{
    compute,
    self_check_error::{InCheck, SelfCheck},
    transport_check::{SHADER_SRC, UlpAccumulator, UlpCheckResult},
};

use super::{
    alpha_axis_flag, biaxial_test_directions_in_frame, biaxial_test_frames,
    biaxial_test_indicatrices, case_indicatrix,
};

/// One input case for the biaxial mode poynting check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BiaxialModePoyntingCase {
    n_alpha: f32,
    n_beta: f32,
    n_gamma: f32,
    _pad0: f32,
    gamma_axis: [f32; 3],
    _pad1: f32,
    wave_normal: [f32; 3],
    want_slow: u32,
    /// `.xyz` the requested alpha direction, `.w` 1.0 when set; all zero is the gamma-only
    /// completion.
    a_axis_and_flag: [f32; 4],
}

const BIAXIAL_MODE_POYNTING_ULP_BUDGET: u32 = 48;
const BIAXIAL_MODE_POYNTING_ABS_FLOOR: f32 = 1e-5;

fn build_biaxial_mode_poynting_cases() -> Vec<BiaxialModePoyntingCase> {
    let mut cases = Vec::new();
    for (_, n_alpha, n_beta, n_gamma, gamma_axis) in biaxial_test_indicatrices() {
        // Each crystal frame has its own principal and optic axis directions.
        for alpha_axis in biaxial_test_frames(gamma_axis) {
            for wave_normal in
                biaxial_test_directions_in_frame((n_alpha, n_beta, n_gamma), gamma_axis, alpha_axis)
            {
                for want_slow in [false, true] {
                    cases.push(BiaxialModePoyntingCase {
                        n_alpha,
                        n_beta,
                        n_gamma,
                        _pad0: 0.0,
                        gamma_axis: gamma_axis.to_array(),
                        _pad1: 0.0,
                        wave_normal: wave_normal.to_array(),
                        want_slow: u32::from(want_slow),
                        a_axis_and_flag: alpha_axis_flag(alpha_axis),
                    });
                }
            }
        }
    }
    cases
}

/// Runs the biaxial mode poynting check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_biaxial_mode_poynting(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<BiaxialModePoyntingCase>> {
    let cases = build_biaxial_mode_poynting_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "biaxial mode poynting in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "biaxial mode poynting out",
        total * 3,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "biaxial_mode_poynting_main",
        SHADER_SRC,
        "biaxial_mode_poynting_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "biaxial mode poynting bind group",
        &pipeline,
        &[(40, &in_buf), (41, &out_buf)],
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
    .in_check("eigenmodes_biaxial::mode_poynting")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total * 3, "eigenmodes_biaxial::mode_poynting")?;

    let mut acc = UlpAccumulator::new(
        "BiaxialIndicatrix::mode_poynting_dir",
        BIAXIAL_MODE_POYNTING_ULP_BUDGET,
        BIAXIAL_MODE_POYNTING_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let ind = case_indicatrix(
            (case.n_alpha, case.n_beta, case.n_gamma),
            case.gamma_axis,
            case.a_axis_and_flag,
        );
        let dir = ind.mode_poynting_dir(Vec3::from_array(case.wave_normal), case.want_slow != 0);
        for (c_idx, comp) in ["x", "y", "z"].iter().enumerate() {
            acc.record(case, comp, dir.to_array()[c_idx], gpu_out[idx * 3 + c_idx]);
        }
    }
    Ok(acc.finish())
}

#[cfg(test)]
mod tests {
    use super::{
        super::required_cases::{BankRow, assert_bank_holds_every_case},
        build_biaxial_mode_poynting_cases,
    };

    /// The mode-Poynting bank holds every tensor, identified
    /// by all three indices, gamma and the actual alpha axis, unframed and framed, for the slow
    /// and for the fast mode. Fails when the bank drops the framed or the unframed rows of one
    /// repeated-index tensor, or marks an identity frame as turned.
    #[test]
    fn the_mode_poynting_bank_holds_every_tensor_in_every_frame() {
        let cases = build_biaxial_mode_poynting_cases();
        for want_slow in [0, 1] {
            let rows: Vec<BankRow> = cases
                .iter()
                .filter(|case| case.want_slow == want_slow)
                .map(|case| BankRow {
                    indices: [case.n_alpha, case.n_beta, case.n_gamma],
                    gamma_axis: case.gamma_axis,
                    a_axis_and_flag: case.a_axis_and_flag,
                    wave_normal: case.wave_normal,
                })
                .collect();
            assert_bank_holds_every_case(&rows);
        }
    }
}
