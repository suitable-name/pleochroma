//! Tier 2 check for `BiaxialIndicatrix::eigen_polarizations`.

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

/// One input case for the biaxial eigen polarization check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BiaxialEigenPolarizationCase {
    n_alpha: f32,
    n_beta: f32,
    n_gamma: f32,
    _pad0: f32,
    gamma_axis: [f32; 3],
    _pad1: f32,
    wave_normal: [f32; 3],
    _pad2: f32,
    /// `.xyz` the requested alpha direction, `.w` 1.0 when set; all zero is the gamma-only
    /// completion.
    a_axis_and_flag: [f32; 4],
}

const BIAXIAL_EIGEN_POLARIZATION_ULP_BUDGET: u32 = 48;
/// Absolute floor of the check.
///
/// The remaining differences are last-few-ULP f32 rounding on eigenvector components that
/// are small or cross zero. The worst case is `wave_normal = (0, 0, 1)`,
/// where the CPU gives an exact `0.0` by symmetry and the GPU lands a few ULP off zero.
/// The measured worst case is `3.5e-5`, so `5e-5` leaves headroom. A real bug shows up as a
/// large fraction of a unit vector's magnitude, not a few times `1e-5`.
const BIAXIAL_EIGEN_POLARIZATION_ABS_FLOOR: f32 = 5e-5;

fn build_biaxial_eigen_polarization_cases() -> Vec<BiaxialEigenPolarizationCase> {
    let mut cases = Vec::new();
    for (_, n_alpha, n_beta, n_gamma, gamma_axis) in biaxial_test_indicatrices() {
        // Each crystal frame has its own principal and optic axis directions.
        for alpha_axis in biaxial_test_frames(gamma_axis) {
            for wave_normal in
                biaxial_test_directions_in_frame((n_alpha, n_beta, n_gamma), gamma_axis, alpha_axis)
            {
                cases.push(BiaxialEigenPolarizationCase {
                    n_alpha,
                    n_beta,
                    n_gamma,
                    _pad0: 0.0,
                    gamma_axis: gamma_axis.to_array(),
                    _pad1: 0.0,
                    wave_normal: wave_normal.to_array(),
                    _pad2: 0.0,
                    a_axis_and_flag: alpha_axis_flag(alpha_axis),
                });
            }
        }
    }
    cases
}

/// Runs the biaxial eigen polarization check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_biaxial_eigen_polarization(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<BiaxialEigenPolarizationCase>> {
    let cases = build_biaxial_eigen_polarization_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "biaxial eigen polarization in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "biaxial eigen polarization out",
        total * 6,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "biaxial_eigen_polarization_main",
        SHADER_SRC,
        "biaxial_eigen_polarization_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "biaxial eigen polarization bind group",
        &pipeline,
        &[(38, &in_buf), (39, &out_buf)],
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
    .in_check("eigenmodes_biaxial::eigen_polarization")?;
    let gpu_out: Vec<f32> = ctx.checked_readback(
        &out_buf,
        total * 6,
        "eigenmodes_biaxial::eigen_polarization",
    )?;

    let mut acc = UlpAccumulator::new(
        "BiaxialIndicatrix::eigen_polarizations",
        BIAXIAL_EIGEN_POLARIZATION_ULP_BUDGET,
        BIAXIAL_EIGEN_POLARIZATION_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let ind = case_indicatrix(
            (case.n_alpha, case.n_beta, case.n_gamma),
            case.gamma_axis,
            case.a_axis_and_flag,
        );
        let wave_normal = Vec3::from_array(case.wave_normal);
        let cpu_modes: [Vec3; 2] = ind.eigen_polarizations(wave_normal).into();
        let d_gpu = [
            Vec3::from_slice(&gpu_out[idx * 6..]),
            Vec3::from_slice(&gpu_out[idx * 6 + 3..]),
        ];
        let (n_slow, n_fast) = ind.wave_indices(wave_normal);
        record_projectors(
            &mut acc,
            case,
            cpu_modes,
            d_gpu,
            n_slow - n_fast,
            wave_normal,
        );
    }
    Ok(acc.finish())
}

fn record_projectors(
    acc: &mut UlpAccumulator<BiaxialEigenPolarizationCase>,
    case: &BiaxialEigenPolarizationCase,
    cpu: [Vec3; 2],
    gpu: [Vec3; 2],
    gap: f32,
    wave_normal: Vec3,
) {
    for mode in gpu {
        acc.record(case, "D transverse", 0.0, mode.dot(wave_normal));
        acc.record(case, "D unit", 1.0, mode.length_squared());
    }
    acc.record(case, "D orthogonal", 0.0, gpu[0].dot(gpu[1]));
    for i in 0..3 {
        for j in i..3 {
            if gap <= 1e-6 {
                // At a repeated root a pair represents the entire transverse plane.
                let k = wave_normal.normalize();
                let expected = (-k[i]).mul_add(k[j], f32::from(u8::from(i == j)));
                let projected = gpu[0][i].mul_add(gpu[0][j], gpu[1][i] * gpu[1][j]);
                acc.record(case, "repeated transverse projector", expected, projected);
            } else {
                for (e, g) in cpu.into_iter().zip(gpu) {
                    acc.record(case, "simple mode projector", e[i] * e[j], g[i] * g[j]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::required_cases::{BankRow, assert_bank_holds_every_case},
        build_biaxial_eigen_polarization_cases,
    };

    /// The eigen-polarization bank holds every tensor,
    /// identified by all three indices, gamma and the actual alpha axis, unframed and framed.
    /// Fails when the bank drops the framed or the unframed rows of one repeated-index tensor, or
    /// marks an identity frame as turned.
    #[test]
    fn the_eigen_polarization_bank_holds_every_tensor_in_every_frame() {
        let rows: Vec<BankRow> = build_biaxial_eigen_polarization_cases()
            .iter()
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
