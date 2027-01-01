//! Frame rotation and signed psi; TIR retardation and phase delta.
//!
//! `frame_rotation` and `tir_retardation` both run through the shared
//! [`super::run_stokes_case_bank`] Mueller-matrix-and-`StokesVector::apply_matrix`
//! harness; `signed_psi` and `tir_phase_delta` are scalar functions dispatched directly.

use crate::{
    optics::{
        polarization::{MuellerMatrix, StokesVector},
        raytracer::{signed_frame_rotation_psi, tir_phase_delta},
    },
    renderer::gpu::compute,
};
use glam::Vec3;

use super::{
    InCheck, SHADER_SRC, STOKES_SAMPLES, SelfCheck, StokesCaseBankConfig, UlpAccumulator,
    UlpCheckResult, run_stokes_case_bank,
};

// ---------------------------------------------------------------------------------
// frame_rotation
// ---------------------------------------------------------------------------------

/// One input case for the frame rotation check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FrameRotationCase {
    psi: f32,
    si: f32,
    sq: f32,
    su: f32,
    sv: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

/// ULP budget for `frame_rotation` + `apply_matrix`: one `sin`/`cos` pair and a 4x4
/// matrix-vector multiply, widened modestly for the multiply-accumulate chain.
const FRAME_ROTATION_ULP_BUDGET: u32 = 16;
/// Absolute floor of the same check.
///
/// WGSL bounds `sin`/`cos` only absolutely (2^-11, and only inside `[-PI, PI]`), and the
/// sweep's `2 * psi` reaches `+-4 PI`. Measured
/// differences stay below 9.3e-6, while a wrong matrix (a transposed rotation, a swapped
/// sign) is off by up to `2 * |sin(2 * psi)|`, far above this floor.
///
/// The 9.3e-6 figure is a measurement on one adapter and driver (not recorded here; the owner
/// notes it with the next measurement). The sweep is kept at `+-2 PI` because production psi
/// comes from `atan2` and reaches `|2 * psi| <= 2 PI`. A failure on a new driver means
/// re-measuring this floor, not a bug in the matrix.
const FRAME_ROTATION_ABS_FLOOR: f32 = 1e-5;

fn build_frame_rotation_cases() -> Vec<FrameRotationCase> {
    let mut cases = Vec::new();
    let steps = 400;
    for i in 0..=steps {
        let psi = (i as f32 / steps as f32)
            .mul_add(4.0 * std::f32::consts::PI, -2.0 * std::f32::consts::PI);
        for s in STOKES_SAMPLES {
            cases.push(FrameRotationCase {
                psi,
                si: s[0],
                sq: s[1],
                su: s[2],
                sv: s[3],
                _pad0: 0.0,
                _pad1: 0.0,
                _pad2: 0.0,
            });
        }
    }
    // Adversarial: exact multiples of pi/2 (cos(2*psi)/sin(2*psi) land on -1/0/1 exactly).
    for &psi in &[
        0.0f32,
        std::f32::consts::FRAC_PI_2,
        std::f32::consts::PI,
        3.0 * std::f32::consts::FRAC_PI_2,
    ] {
        for s in STOKES_SAMPLES {
            cases.push(FrameRotationCase {
                psi,
                si: s[0],
                sq: s[1],
                su: s[2],
                sv: s[3],
                _pad0: 0.0,
                _pad1: 0.0,
                _pad2: 0.0,
            });
        }
    }
    cases
}

fn cpu_frame_rotation(c: &FrameRotationCase) -> [f32; 4] {
    let m = MuellerMatrix::frame_rotation(c.psi);
    let s = StokesVector::new(c.si, c.sq, c.su, c.sv);
    s.apply_matrix(&m).to_vec4().to_array()
}

/// Runs the frame rotation check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the bank
/// when its dispatch or readback fails or the context recorded a GPU failure.
pub fn run_frame_rotation(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<FrameRotationCase>> {
    let cases = build_frame_rotation_cases();
    let config = StokesCaseBankConfig {
        entry_point: "frame_rotation_main",
        in_binding: 0,
        out_binding: 1,
        budget: FRAME_ROTATION_ULP_BUDGET,
        abs_floor: FRAME_ROTATION_ABS_FLOOR,
    };
    run_stokes_case_bank(ctx, &config, &cases, cpu_frame_rotation)
}

// ---------------------------------------------------------------------------------
// tir_retardation
// ---------------------------------------------------------------------------------

/// One input case for the tir retardation check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TirRetardationCase {
    delta: f32,
    si: f32,
    sq: f32,
    su: f32,
    sv: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

const TIR_RETARDATION_ULP_BUDGET: u32 = 16;
const TIR_RETARDATION_ABS_FLOOR: f32 = 1e-6;

fn build_tir_retardation_cases() -> Vec<TirRetardationCase> {
    let mut cases = Vec::new();
    let steps = 200;
    for i in 0..=steps {
        let delta = (i as f32 / steps as f32) * 2.0 * std::f32::consts::PI;
        for s in STOKES_SAMPLES {
            cases.push(TirRetardationCase {
                delta,
                si: s[0],
                sq: s[1],
                su: s[2],
                sv: s[3],
                _pad0: 0.0,
                _pad1: 0.0,
                _pad2: 0.0,
            });
        }
    }
    cases
}

fn cpu_tir_retardation(c: &TirRetardationCase) -> [f32; 4] {
    let m = MuellerMatrix::tir_retardation(c.delta);
    let s = StokesVector::new(c.si, c.sq, c.su, c.sv);
    s.apply_matrix(&m).to_vec4().to_array()
}

/// Runs the tir retardation check against the CPU reference.
///
/// # Errors
///
/// As [`run_frame_rotation`].
pub fn run_tir_retardation(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<TirRetardationCase>> {
    let cases = build_tir_retardation_cases();
    let config = StokesCaseBankConfig {
        entry_point: "tir_retardation_main",
        in_binding: 6,
        out_binding: 7,
        budget: TIR_RETARDATION_ULP_BUDGET,
        abs_floor: TIR_RETARDATION_ABS_FLOOR,
    };
    run_stokes_case_bank(ctx, &config, &cases, cpu_tir_retardation)
}

// ---------------------------------------------------------------------------------
// signed_frame_rotation_psi
// ---------------------------------------------------------------------------------

/// One input case for the signed psi check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SignedPsiCase {
    prev: [f32; 3],
    _pad0: f32,
    curr: [f32; 3],
    _pad1: f32,
    axis: [f32; 3],
    _pad2: f32,
}

const SIGNED_PSI_ULP_BUDGET: u32 = 32;
const SIGNED_PSI_ABS_FLOOR: f32 = 1e-5;

fn build_signed_psi_cases() -> Vec<SignedPsiCase> {
    let mut cases = Vec::new();
    let dirs: Vec<Vec3> = (0..24)
        .map(|i| {
            let theta = (i as f32 / 24.0) * std::f32::consts::PI;
            let phi = (i as f32 * 2.399_963) % (2.0 * std::f32::consts::PI);
            Vec3::new(
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            )
        })
        .collect();
    for &prev in &dirs {
        for &curr in &dirs {
            for &axis in &[Vec3::X, Vec3::Y, Vec3::Z] {
                cases.push(SignedPsiCase {
                    prev: prev.to_array(),
                    _pad0: 0.0,
                    curr: curr.to_array(),
                    _pad1: 0.0,
                    axis: axis.to_array(),
                    _pad2: 0.0,
                });
            }
        }
    }
    // Adversarial: prev == curr (psi should be exactly/near 0), prev == -curr
    // (antiparallel, psi near +-pi), axis nearly perpendicular to both (sin_psi near 0
    // from the OTHER factor).
    for &(prev, curr, axis) in &[
        (Vec3::X, Vec3::X, Vec3::Y),
        (Vec3::X, -Vec3::X, Vec3::Y),
        (Vec3::X, Vec3::new(1.0, 1e-6, 0.0).normalize(), Vec3::Z),
    ] {
        cases.push(SignedPsiCase {
            prev: prev.to_array(),
            _pad0: 0.0,
            curr: curr.to_array(),
            _pad1: 0.0,
            axis: axis.to_array(),
            _pad2: 0.0,
        });
    }
    cases
}

fn cpu_signed_psi(c: &SignedPsiCase) -> f32 {
    signed_frame_rotation_psi(
        Vec3::from_array(c.prev),
        Vec3::from_array(c.curr),
        Vec3::from_array(c.axis),
    )
}

/// Runs the signed psi check against the CPU reference.
///
/// # Errors
///
/// As [`run_frame_rotation`].
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_signed_psi(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<SignedPsiCase>> {
    let cases = build_signed_psi_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "signed psi in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "signed psi out",
        total,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "signed_psi_main",
        SHADER_SRC,
        "signed_psi_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "signed psi bind group",
        &pipeline,
        &[(8, &in_buf), (9, &out_buf)],
    );
    let workgroups = u32::try_from(total)
        .expect("the dispatched case count fits in u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("frame_and_tir::run_signed_psi")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total, "frame_and_tir::run_signed_psi")?;

    let mut acc = UlpAccumulator::new(
        "signed_frame_rotation_psi",
        SIGNED_PSI_ULP_BUDGET,
        SIGNED_PSI_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        acc.record(case, "psi", cpu_signed_psi(case), gpu_out[idx]);
    }
    Ok(acc.finish())
}

// ---------------------------------------------------------------------------------
// tir_phase_delta
// ---------------------------------------------------------------------------------

/// One input case for the tir phase delta check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TirPhaseDeltaCase {
    n1k: f32,
    cos_i: f32,
    sin_i: f32,
    _pad0: f32,
}

const TIR_PHASE_DELTA_ULP_BUDGET: u32 = 32;
/// Absolute floor of the phase-delta check away from the critical angle: only values far below
/// real TIR retardation (0.1 to 3 rad) are exempt.
const TIR_PHASE_DELTA_ABS_FLOOR: f32 = 1e-5;

/// Absolute floor of the phase-delta check at the critical angle.
///
/// There `tir_phase_delta`'s `sqrt(max(n1k^2 sin_i^2 - 1, 0))` term has an infinite slope. A
/// sub-ULP difference in the shared input can therefore give `delta = 0` on one side and about
/// 4e-4 rad on the other. That is negligible next to real TIR retardation, and 2e-3 covers it.
const TIR_PHASE_DELTA_CRITICAL_ABS_FLOOR: f32 = 2e-3;

/// Width of the critical-angle zone in `n1k^2 sin_i^2 - 1`, inside which
/// [`TIR_PHASE_DELTA_CRITICAL_ABS_FLOOR`] applies.
const TIR_PHASE_DELTA_CRITICAL_ZONE: f32 = 1e-4;

/// The absolute floor a case is compared under.
fn tir_phase_delta_floor(case: &TirPhaseDeltaCase) -> f32 {
    let radicand = (case.n1k * case.n1k * case.sin_i).mul_add(case.sin_i, -1.0);
    if radicand.abs() < TIR_PHASE_DELTA_CRITICAL_ZONE {
        TIR_PHASE_DELTA_CRITICAL_ABS_FLOOR
    } else {
        TIR_PHASE_DELTA_ABS_FLOOR
    }
}

fn build_tir_phase_delta_cases() -> Vec<TirPhaseDeltaCase> {
    let mut cases = Vec::new();
    let n_vals = [1.3f32, 1.5, 1.77, 2.0, 2.42];
    let steps = 60;
    for &n1k in &n_vals {
        // Sweep from grazing incidence past the critical angle, covering both regions.
        let sin_c = (1.0 / n1k).min(1.0);
        let theta_c = sin_c.asin();
        for i in 0..=steps {
            let theta = (i as f32 / steps as f32) * (std::f32::consts::FRAC_PI_2);
            let cos_i = theta.cos();
            let sin_i = theta.sin();
            cases.push(TirPhaseDeltaCase {
                n1k,
                cos_i,
                sin_i,
                _pad0: 0.0,
            });
        }
        // Exactly at, just below, and just above the critical angle.
        for delta_theta in [-1e-3f32, 0.0, 1e-3, 1e-5, -1e-5] {
            let theta = theta_c + delta_theta;
            cases.push(TirPhaseDeltaCase {
                n1k,
                cos_i: theta.cos(),
                sin_i: theta.sin(),
                _pad0: 0.0,
            });
        }
    }
    cases
}

fn cpu_tir_phase_delta(c: &TirPhaseDeltaCase) -> f32 {
    tir_phase_delta(c.n1k, c.cos_i, c.sin_i)
}

/// Runs the tir phase delta check against the CPU reference.
///
/// # Errors
///
/// As [`run_frame_rotation`].
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_tir_phase_delta(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<TirPhaseDeltaCase>> {
    let cases = build_tir_phase_delta_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "tir phase delta in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "tir phase delta out",
        total,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "tir_phase_delta_main",
        SHADER_SRC,
        "tir_phase_delta_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "tir phase delta bind group",
        &pipeline,
        &[(10, &in_buf), (11, &out_buf)],
    );
    let workgroups = u32::try_from(total)
        .expect("the dispatched case count fits in u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("frame_and_tir::run_tir_phase_delta")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total, "frame_and_tir::run_tir_phase_delta")?;

    let mut acc = UlpAccumulator::new(
        "tir_phase_delta",
        TIR_PHASE_DELTA_ULP_BUDGET,
        TIR_PHASE_DELTA_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        acc.record_with_floor(
            case,
            "delta",
            cpu_tir_phase_delta(case),
            gpu_out[idx],
            tir_phase_delta_floor(case),
        );
    }
    Ok(acc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wide 2e-3 rad floor of `tir_phase_delta` applies only inside the
    /// critical-angle zone (a handful of the bank's cases); every other case, the grazing sweep
    /// included, is compared under the 1e-5 floor, so a phase error of 1e-3 rad away from the
    /// critical angle fails.
    #[test]
    fn the_wide_tir_phase_floor_is_confined_to_the_critical_zone() {
        let cases = build_tir_phase_delta_cases();
        let wide: Vec<&TirPhaseDeltaCase> = cases
            .iter()
            .filter(|c| tir_phase_delta_floor(c) > TIR_PHASE_DELTA_ABS_FLOOR)
            .collect();
        assert!(!wide.is_empty(), "the critical zone is not in the bank");
        assert!(
            wide.len() * 10 < cases.len(),
            "{} of {}",
            wide.len(),
            cases.len()
        );
        let ordinary = cases
            .iter()
            .find(|c| tir_phase_delta_floor(c) <= TIR_PHASE_DELTA_ABS_FLOOR && c.sin_i > 0.99)
            .expect("the bank holds a TIR case away from the critical angle");
        let delta = cpu_tir_phase_delta(ordinary);
        let mut acc =
            UlpAccumulator::new("tir", TIR_PHASE_DELTA_ULP_BUDGET, TIR_PHASE_DELTA_ABS_FLOOR);
        acc.record_with_floor(
            ordinary,
            "delta",
            delta,
            delta + 1e-3,
            tir_phase_delta_floor(ordinary),
        );
        assert!(!acc.finish().passed());
    }
}
