//! Tier 2 check for `BiaxialIndicatrix::resolve_entry_mode`.

use glam::Vec3;

use crate::renderer::gpu::{
    compute,
    self_check_error::{InCheck, SelfCheck},
    transport_check::{SHADER_SRC, UlpAccumulator, UlpCheckResult},
};

use super::{alpha_axis_flag, biaxial_test_frames, biaxial_test_indicatrices, case_indicatrix};

/// One input case for the biaxial resolve entry mode check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BiaxialResolveEntryModeCase {
    n_alpha: f32,
    n_beta: f32,
    n_gamma: f32,
    _pad0: f32,
    gamma_axis: [f32; 3],
    _pad1: f32,
    incident_dir: [f32; 3],
    _pad2: f32,
    normal: [f32; 3],
    _pad3: f32,
    cos_i: f32,
    n_seed: f32,
    want_slow: u32,
    _pad4: f32,
    /// `.xyz` the requested alpha direction, `.w` 1.0 when set; all zero is the gamma-only
    /// completion.
    a_axis_and_flag: [f32; 4],
}

/// Historical comparison budget for weakly biaxial Alexandrite. Its two-step
/// air-to-crystal solve exercises the distinct-index quadratic at a small index gap.
const BIAXIAL_RESOLVE_ENTRY_MODE_ULP_BUDGET: u32 = 4096;
const BIAXIAL_RESOLVE_ENTRY_MODE_ABS_FLOOR: f32 = 1e-5;

fn build_biaxial_resolve_entry_mode_cases() -> Vec<BiaxialResolveEntryModeCase> {
    let mut cases = Vec::new();
    // Representative (incident_dir, normal) pairs spanning a range of incidence angles, from
    // grazing (`cos_i` 0.02) to normal incidence (`cos_i` 1), on the +Y normal and on two other
    // normals (the facet normals of a stone are never all +Y), mirroring the geometric setup
    // `theta_c_for_bounce`'s own iteration is exercised against.
    let normals = [
        Vec3::Y,
        Vec3::new(0.6, 0.0, 0.8),
        Vec3::new(-0.3, 0.5, -0.81).normalize(),
    ];
    let cos_values = [
        0.02f32, 0.05, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95, 0.99, 1.0,
    ];
    let mut incidences: Vec<(Vec3, Vec3, f32)> = Vec::new();
    for normal in normals {
        let tangent = normal.any_orthonormal_vector();
        for cos_i in cos_values {
            let sin_i = cos_i.mul_add(-cos_i, 1.0).max(0.0).sqrt();
            let incident_dir = (tangent * sin_i - normal * cos_i).normalize();
            incidences.push((incident_dir, normal, cos_i));
        }
    }
    for (_, n_alpha, n_beta, n_gamma, gamma_axis) in biaxial_test_indicatrices() {
        // The gamma-only completion and the turned frames of the full crystal frame.
        for alpha_axis in biaxial_test_frames(gamma_axis) {
            for &(incident_dir, normal, cos_i) in &incidences {
                for want_slow in [false, true] {
                    cases.push(BiaxialResolveEntryModeCase {
                        n_alpha,
                        n_beta,
                        n_gamma,
                        _pad0: 0.0,
                        gamma_axis: gamma_axis.to_array(),
                        _pad1: 0.0,
                        incident_dir: incident_dir.to_array(),
                        _pad2: 0.0,
                        normal: normal.to_array(),
                        _pad3: 0.0,
                        cos_i,
                        n_seed: n_beta,
                        want_slow: u32::from(want_slow),
                        _pad4: 0.0,
                        a_axis_and_flag: alpha_axis_flag(alpha_axis),
                    });
                }
            }
        }
    }
    cases
}

/// Runs the biaxial resolve entry mode check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_biaxial_resolve_entry_mode(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<BiaxialResolveEntryModeCase>> {
    let cases = build_biaxial_resolve_entry_mode_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "biaxial resolve entry mode in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "biaxial resolve entry mode out",
        total * 4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "biaxial_resolve_entry_mode_main",
        SHADER_SRC,
        "biaxial_resolve_entry_mode_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "biaxial resolve entry mode bind group",
        &pipeline,
        &[(42, &in_buf), (43, &out_buf)],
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
    .in_check("eigenmodes_biaxial::resolve_entry_mode")?;
    let gpu_out: Vec<f32> = ctx.checked_readback(
        &out_buf,
        total * 4,
        "eigenmodes_biaxial::resolve_entry_mode",
    )?;

    let mut acc = UlpAccumulator::new(
        "BiaxialIndicatrix::resolve_entry_mode",
        BIAXIAL_RESOLVE_ENTRY_MODE_ULP_BUDGET,
        BIAXIAL_RESOLVE_ENTRY_MODE_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let ind = case_indicatrix(
            (case.n_alpha, case.n_beta, case.n_gamma),
            case.gamma_axis,
            case.a_axis_and_flag,
        );
        let (n, wave_dir) = ind.resolve_entry_mode(
            Vec3::from_array(case.incident_dir),
            Vec3::from_array(case.normal),
            case.cos_i,
            case.n_seed,
            case.want_slow != 0,
        );
        acc.record(case, "n", n, gpu_out[idx * 4]);
        for (c_idx, comp) in ["wave_dir_x", "wave_dir_y", "wave_dir_z"]
            .iter()
            .enumerate()
        {
            acc.record(
                case,
                comp,
                wave_dir.to_array()[c_idx],
                gpu_out[idx * 4 + 1 + c_idx],
            );
        }
    }
    Ok(acc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The entry-mode bank spans grazing (0.02) to normal (1.0) incidence on
    /// normals other than +Y, for both the slow and the fast mode, on every biaxial indicatrix.
    #[test]
    fn the_entry_mode_bank_spans_incidence_and_normals() {
        let cases = build_biaxial_resolve_entry_mode_cases();
        assert!(cases.iter().any(|c| c.cos_i <= 0.02));
        assert!(cases.iter().any(|c| c.cos_i >= 1.0));
        assert!(cases.iter().any(|c| c.normal != Vec3::Y.to_array()));
        assert!(cases.iter().any(|c| c.want_slow == 1) && cases.iter().any(|c| c.want_slow == 0));
        assert_eq!(
            cases.len(),
            biaxial_test_indicatrices().len() * 3 * 3 * 14 * 2
        );
    }

    /// The framed (alpha-axis) frame is in the entry-mode, eigen-polarization and
    /// mode-Poynting banks, for every indicatrix, next to the gamma-only completion.
    #[test]
    fn the_biaxial_banks_hold_the_framed_alpha_axis_cases() {
        let entry = build_biaxial_resolve_entry_mode_cases();
        let framed = entry.iter().filter(|c| c.a_axis_and_flag[3] > 0.5).count();
        assert_eq!(
            framed * 3,
            entry.len() * 2,
            "two of the three frames are turned"
        );
        assert!(entry.iter().any(|c| c.a_axis_and_flag == [0.0; 4]));
        assert!(
            entry
                .iter()
                .filter(|c| c.a_axis_and_flag[3] > 0.5)
                .all(|c| {
                    let a = Vec3::new(
                        c.a_axis_and_flag[0],
                        c.a_axis_and_flag[1],
                        c.a_axis_and_flag[2],
                    );
                    (a.length() - 1.0).abs() < 1e-4
                })
        );
    }
}
