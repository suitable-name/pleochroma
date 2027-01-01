//! Full uniaxial Fresnel (Lekner 1991): Tier 2 kernel-level equivalence checks.
//!
//! Feeds identical `(k_hat, normal, c_axis, n1/n_mode_inc, n_o, n_e)` inputs to the real CPU
//! `optics::raytracer::uniaxial_fresnel::{entry_solve_pair, internal_solve}` and to the WGSL
//! mirrors in `renderer/shaders/`. Every output field is compared within a ULP budget. The CPU
//! function is always the reference; there is no parallel reimplementation.
//!
//! Both functions solve a 2x2 system (`solve2`) for the two amplitudes the four boundary
//! conditions leave open. The pivoted 4x4 elimination (`solve4`) is the test-only reference of
//! `uniaxial_fresnel::reference`, never part of the render path.
//!
//! The cases mirror the sweeps of `uniaxial_fresnel::tests`: Sapphire- to Rutile-scale
//! birefringence, axis-aligned and oblique optic axes, and angles from near-normal past
//! critical (TIR). They include `k_hat` parallel to `c_axis`, where the bounce dispatch routes
//! around the solve. The solve itself is well-defined there, so this bank tests it raw.

use glam::Vec3;

use crate::{
    optics::raytracer::uniaxial_fresnel::{self, UniaxialFrame},
    renderer::gpu::compute,
};

use super::{InCheck, SHADER_SRC, SelfCheck, UlpAccumulator, UlpCheckResult};

// ---------------------------------------------------------------------------------
// Shared case geometry (both entry_solve_pair and internal_solve cases are built from
// the same (k_hat, normal, c_axis, angle) sweep).
// ---------------------------------------------------------------------------------

/// `(k_hat, normal)` pairs over a spread of incidence angles, with `normal` fixed to `-Z`
/// (as in `uniaxial_fresnel::tests::frame_for`) so `cos_i = (-k_hat).dot(normal)` is the angle.
/// Capped at 80 degrees for `internal_solve`, the limit of the TIR sweep in
/// `uniaxial_fresnel::tests`. Beyond it,
/// at Rutile-scale birefringence with a non-principal optic axis, the internal-solve matrix is
/// ill-conditioned enough that CPU (`libm`) and GPU transcendentals can differ in the 2x2
/// `solve2` determinant and the mode roots. Both results are then valid but differ. `entry_solve_pair` fixes `n1 = 1.0`
/// and stays well-conditioned at 85 degrees, so the cap is specific to `internal_solve`.
fn angle_dirs() -> Vec<(f32, Vec3, Vec3)> {
    dirs_at(&[0.0f32, 10.0, 20.0, 35.0, 45.0, 55.0, 65.0, 80.0])
}

/// The incidence angles past the `internal_solve` cap that only `entry_solve_pair` sweeps.
fn entry_grazing_dirs() -> Vec<(f32, Vec3, Vec3)> {
    dirs_at(&[85.0f32, 89.0])
}

/// The `(angle, k_hat, normal)` triples of the given incidence angles in degrees.
fn dirs_at(angles_deg: &[f32]) -> Vec<(f32, Vec3, Vec3)> {
    angles_deg
        .iter()
        .map(|&ang_deg| {
            let theta = ang_deg.to_radians();
            let (sin_i, cos_i) = theta.sin_cos();
            let k_hat = Vec3::new(sin_i, 0.0, cos_i);
            let normal = Vec3::new(0.0, 0.0, -1.0);
            (ang_deg, k_hat, normal)
        })
        .collect()
}

/// The incidence angles, in degrees, at which a ray inside an ordinary-index medium of each
/// `MATERIAL_INDICES` pair meets the critical angle `asin(1 / n_o)` of the interface to air, and
/// half a degree on either side of it (transmitted mode propagating, and evanescent). The exact
/// critical angle is not a case: one rounding of `1 - n^2 sin^2` decides whether the CPU takes
/// total reflection or the GPU a vanishing transmitted flux, so the two cannot be compared there.
fn critical_angle_dirs() -> Vec<(f32, Vec3, Vec3)> {
    let angles: Vec<f32> = MATERIAL_INDICES
        .iter()
        .flat_map(|&(n_o, _)| {
            let critical = (1.0 / n_o).asin().to_degrees();
            [critical - 0.5, critical + 0.5]
        })
        .collect();
    dirs_at(&angles)
}

/// `(n_o, n_e)` pairs spanning this crate's built-in birefringence range: Sapphire/
/// Ruby-scale (small, negative), Zircon-scale (large, positive), and a Rutile-like pair
/// (`+0.287`; real Rutile is `+0.2957`), plus the isotropic limit `n_o == n_e`, where the two
/// modes coincide.
const MATERIAL_INDICES: [(f32, f32); 5] = [
    (1.768, 1.760), // Sapphire/Ruby-scale (birefringence_delta ~ -0.008)
    (1.925, 1.984), // Zircon-scale (+0.059)
    (2.616, 2.903), // Rutile-like pair (+0.287; real Rutile is +0.2957)
    (1.544, 1.553), // Quartz-scale (+0.0091, the weakest genuinely birefringent built-in)
    (1.770, 1.770), // isotropic limit (`n_o == n_e`)
];

const AXES: [Vec3; 4] = [Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(0.4, 0.5, 0.767_2)];

// ---------------------------------------------------------------------------------
// entry_solve_pair
// ---------------------------------------------------------------------------------

/// One input case for the entry solve pair check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct EntrySolvePairCase {
    k_hat: [f32; 3],
    _pad0: f32,
    normal: [f32; 3],
    _pad1: f32,
    c_axis: [f32; 3],
    _pad2: f32,
    n1: f32,
    n_o: f32,
    n_e: f32,
    _pad3: f32,
}

const ENTRY_SOLVE_PAIR_ULP_BUDGET: u32 = 4096;
const ENTRY_SOLVE_PAIR_ABS_FLOOR: f32 = 1e-4;

fn build_entry_solve_pair_cases() -> Vec<EntrySolvePairCase> {
    let mut cases = Vec::new();
    // `entry_solve_pair` fixes `n1 = 1.0` and stays well-conditioned at 85 and 89 degrees.
    let dirs = [angle_dirs(), entry_grazing_dirs()].concat();
    for &(_, k_hat, normal) in &dirs {
        for &c_axis in &AXES {
            let c_axis = c_axis.normalize();
            // Includes the k_hat-parallel-to-c_axis case; see the module doc.
            for &(n_o, n_e) in &MATERIAL_INDICES {
                cases.push(EntrySolvePairCase {
                    k_hat: k_hat.to_array(),
                    _pad0: 0.0,
                    normal: normal.to_array(),
                    _pad1: 0.0,
                    c_axis: c_axis.to_array(),
                    _pad2: 0.0,
                    n1: 1.0,
                    n_o,
                    n_e,
                    _pad3: 0.0,
                });
            }
        }
    }
    cases
}

fn cpu_entry_solve_pair(case: &EntrySolvePairCase) -> [f32; 32] {
    let k_hat = Vec3::from(case.k_hat);
    let normal = Vec3::from(case.normal);
    let c_axis = Vec3::from(case.c_axis);
    let cos_i = (-k_hat).dot(normal).clamp(0.0, 1.0);
    let frame = UniaxialFrame::build(k_hat, normal, c_axis, cos_i);
    let (s_sol, p_sol) =
        uniaxial_fresnel::entry_solve_pair(case.n1, case.n_o, case.n_e, c_axis, &frame);
    let flatten = |sol: &uniaxial_fresnel::EntryPolarizationSolution| -> [f32; 16] {
        [
            sol.r_s.re,
            sol.r_s.im,
            sol.r_p.re,
            sol.r_p.im,
            sol.t_o.re,
            sol.t_o.im,
            sol.t_e.re,
            sol.t_e.im,
            sol.flux_o,
            sol.flux_e,
            sol.o_hat.x,
            sol.o_hat.y,
            sol.o_hat.z,
            sol.e_hat.x,
            sol.e_hat.y,
            sol.e_hat.z,
        ]
    };
    let s16 = flatten(&s_sol);
    let p16 = flatten(&p_sol);
    let mut out = [0.0f32; 32];
    out[..16].copy_from_slice(&s16);
    out[16..].copy_from_slice(&p16);
    out
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn wgsl_pole_frame_matches_wide_precision_and_cpu_roots()
-> Result<(), crate::renderer::gpu::self_check_error::SelfCheckError> {
    use crate::renderer::gpu::merge_tests::renderer_or_skip;
    use uniaxial_fresnel::{
        frame::uniaxial_q_roots,
        pole_tests::{pole_cases, reference_axes},
    };

    let Some(renderer) = renderer_or_skip("wgsl_pole_frame_matches_wide_precision_and_cpu_roots")
    else {
        return Ok(());
    };
    let ctx = renderer.context();
    let cases: Vec<_> = pole_cases()
        .into_iter()
        .map(|(k, n, c)| EntrySolvePairCase {
            k_hat: k.to_array(),
            normal: n.to_array(),
            c_axis: c.to_array(),
            n1: 1.0,
            n_o: 1.925,
            n_e: 1.984,
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
            _pad3: 0.0,
        })
        .collect();
    let input = compute::upload(
        &ctx.device,
        "pole frames input",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let output = compute::upload(
        &ctx.device,
        "pole frames output",
        &vec![f32::NAN; cases.len() * 15],
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let entry = "uniaxial_pole_frame_main";
    let pipeline = compute::create_compute_pipeline(&ctx.device, entry, SHADER_SRC, entry);
    let bind = compute::bind_buffers(
        &ctx.device,
        "pole frame bindings",
        &pipeline,
        &[(46, &input), (47, &output)],
    );
    let groups = u32::try_from(cases.len())
        .expect("pole case count")
        .div_ceil(64);
    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind, (groups, 1, 1))
        .in_check(entry)?;
    let gpu: Vec<f32> = ctx.checked_readback(&output, cases.len() * 15, entry)?;
    for (case, values) in cases.iter().zip(gpu.as_chunks::<15>().0) {
        let wave = Vec3::from_array(case.k_hat);
        let normal = Vec3::from_array(case.normal);
        let c_dir = Vec3::from_array(case.c_axis);
        let (tan_ref, side_ref, sine) = reference_axes(wave, normal);
        assert!(
            values.iter().all(|value| value.is_finite()),
            "{case:?} {values:?}"
        );
        assert!((Vec3::from_slice(&values[..3]).as_dvec3() - tan_ref).length() < 3e-6);
        assert!((Vec3::from_slice(&values[3..6]).as_dvec3() - side_ref).length() < 3e-6);
        assert!((f64::from(values[6]) - sine).abs() <= 3e-6 * sine);
        let axis = c_dir.as_dvec3();
        for (gpu, oracle) in values[7..10].iter().zip([
            axis.dot(tan_ref),
            axis.dot(side_ref),
            axis.dot(-normal.as_dvec3()),
        ]) {
            assert!((f64::from(*gpu) - oracle).abs() < 3e-6);
        }
        let frame = UniaxialFrame::build(wave, normal, c_dir, (-wave).dot(normal).clamp(0.0, 1.0));
        let roots = uniaxial_q_roots(case.n_o, case.n_e, &frame, frame.sin_i);
        for (gpu, oracle) in values[10..14].iter().zip([
            roots.qo_plus.re,
            roots.qo_minus.re,
            roots.qe_plus.re,
            roots.qe_minus.re,
        ]) {
            assert!((gpu - oracle).abs() < 3e-6);
        }
        let mut pole = *case;
        pole.k_hat = (-normal).to_array();
        let cpu = cpu_entry_solve_pair(&pole);
        let expected = 0.5
            * cpu[0].mul_add(
                cpu[0],
                cpu[2].mul_add(cpu[2], cpu[16].mul_add(cpu[16], cpu[18] * cpu[18])),
            );
        assert!((values[14] - expected).abs() < 3e-6, "{case:?} {values:?}");
    }
    Ok(())
}

const ENTRY_SOLVE_PAIR_COMPONENT_NAMES: [&str; 16] = [
    "s.r_s.re",
    "s.r_s.im",
    "s.r_p.re",
    "s.r_p.im",
    "s.t_o.re",
    "s.t_o.im",
    "s.t_e.re",
    "s.t_e.im",
    "s.flux_o",
    "s.flux_e",
    "s.o_hat.x",
    "s.o_hat.y",
    "s.o_hat.z",
    "s.e_hat.x",
    "s.e_hat.y",
    "s.e_hat.z",
];
const ENTRY_SOLVE_PAIR_COMPONENT_NAMES_P: [&str; 16] = [
    "p.r_s.re",
    "p.r_s.im",
    "p.r_p.re",
    "p.r_p.im",
    "p.t_o.re",
    "p.t_o.im",
    "p.t_e.re",
    "p.t_e.im",
    "p.flux_o",
    "p.flux_e",
    "p.o_hat.x",
    "p.o_hat.y",
    "p.o_hat.z",
    "p.e_hat.x",
    "p.e_hat.y",
    "p.e_hat.z",
];

/// Runs the entry solve pair check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_entry_solve_pair(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<EntrySolvePairCase>> {
    let cases = build_entry_solve_pair_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "entry_solve_pair in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "entry_solve_pair out",
        total * 32,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "entry_solve_pair_main",
        SHADER_SRC,
        "entry_solve_pair_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "entry_solve_pair bind group",
        &pipeline,
        &[(46, &in_buf), (47, &out_buf)],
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
    .in_check("uniaxial_fresnel::run")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total * 32, "uniaxial_fresnel::run")?;

    let mut acc = UlpAccumulator::new(
        "entry_solve_pair",
        ENTRY_SOLVE_PAIR_ULP_BUDGET,
        ENTRY_SOLVE_PAIR_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_entry_solve_pair(case);
        for c_idx in 0..16usize {
            acc.record(
                case,
                ENTRY_SOLVE_PAIR_COMPONENT_NAMES[c_idx],
                cpu[c_idx],
                gpu_out[idx * 32 + c_idx],
            );
        }
        for c_idx in 0..16usize {
            acc.record(
                case,
                ENTRY_SOLVE_PAIR_COMPONENT_NAMES_P[c_idx],
                cpu[16 + c_idx],
                gpu_out[idx * 32 + 16 + c_idx],
            );
        }
    }
    Ok(acc.finish())
}

// ---------------------------------------------------------------------------------
// internal_solve
// ---------------------------------------------------------------------------------

/// One input case for the internal solve check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct InternalSolveCase {
    k_hat: [f32; 3],
    _pad0: f32,
    normal: [f32; 3],
    _pad1: f32,
    c_axis: [f32; 3],
    _pad2: f32,
    n_mode_inc: f32,
    n_o: f32,
    n_e: f32,
    incident_is_ordinary: u32,
}

const INTERNAL_SOLVE_ULP_BUDGET: u32 = 4096;
const INTERNAL_SOLVE_ABS_FLOOR: f32 = 1e-4;

fn build_internal_solve_cases() -> Vec<InternalSolveCase> {
    let mut cases = Vec::new();
    // The sweep, then the critical angle of each index pair (a ray at the edge of total
    // internal reflection, where the transmitted mode turns evanescent).
    let dirs = [angle_dirs(), critical_angle_dirs()].concat();
    for &(_, k_hat, normal) in &dirs {
        for &c_axis in &AXES {
            let c_axis = c_axis.normalize();
            for &(n_o, n_e) in &MATERIAL_INDICES {
                for incident_is_ordinary in [true, false] {
                    // `n_mode_inc`: `n_o` for an ordinary incident mode, else the
                    // direction-dependent extraordinary index, as in
                    // `uniaxial_fresnel::tests`' TIR energy test.
                    let cos_i = (-k_hat).dot(normal).clamp(0.0, 1.0);
                    let frame = UniaxialFrame::build(k_hat, normal, c_axis, cos_i);
                    let n_mode_inc = if incident_is_ordinary {
                        n_o
                    } else {
                        let cos_kc = frame.gamma.mul_add(frame.cos_i, frame.alpha * frame.sin_i);
                        let sin2 = cos_kc.mul_add(-cos_kc, 1.0).max(0.0);
                        1.0 / (cos_kc * cos_kc / (n_o * n_o) + sin2 / (n_e * n_e)).sqrt()
                    };
                    cases.push(InternalSolveCase {
                        k_hat: k_hat.to_array(),
                        _pad0: 0.0,
                        normal: normal.to_array(),
                        _pad1: 0.0,
                        c_axis: c_axis.to_array(),
                        _pad2: 0.0,
                        n_mode_inc,
                        n_o,
                        n_e,
                        incident_is_ordinary: u32::from(incident_is_ordinary),
                    });
                }
            }
        }
    }
    cases
}

fn cpu_internal_solve(case: &InternalSolveCase) -> [f32; 19] {
    let k_hat = Vec3::from(case.k_hat);
    let normal = Vec3::from(case.normal);
    let c_axis = Vec3::from(case.c_axis);
    let cos_i = (-k_hat).dot(normal).clamp(0.0, 1.0);
    let frame = UniaxialFrame::build(k_hat, normal, c_axis, cos_i);
    let sol = uniaxial_fresnel::internal_solve(
        case.n_mode_inc,
        case.n_o,
        case.n_e,
        c_axis,
        &frame,
        case.incident_is_ordinary != 0,
    );
    [
        sol.r_o.re,
        sol.r_o.im,
        sol.r_e.re,
        sol.r_e.im,
        sol.t_s.re,
        sol.t_s.im,
        sol.t_p.re,
        sol.t_p.im,
        sol.flux_ro,
        sol.flux_re,
        sol.flux_ts,
        sol.flux_tp,
        sol.flux_inc,
        sol.o_hat.x,
        sol.o_hat.y,
        sol.o_hat.z,
        sol.e_hat.x,
        sol.e_hat.y,
        sol.e_hat.z,
    ]
}

const INTERNAL_SOLVE_COMPONENT_NAMES: [&str; 19] = [
    "r_o.re", "r_o.im", "r_e.re", "r_e.im", "t_s.re", "t_s.im", "t_p.re", "t_p.im", "flux_ro",
    "flux_re", "flux_ts", "flux_tp", "flux_inc", "o_hat.x", "o_hat.y", "o_hat.z", "e_hat.x",
    "e_hat.y", "e_hat.z",
];

/// Runs the internal solve check against the CPU reference.
///
/// # Errors
///
/// As [`run_entry_solve_pair`].
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_internal_solve(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<InternalSolveCase>> {
    let cases = build_internal_solve_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "internal_solve in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "internal_solve out",
        total * 19,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "internal_solve_main",
        SHADER_SRC,
        "internal_solve_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "internal_solve bind group",
        &pipeline,
        &[(48, &in_buf), (49, &out_buf)],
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
    .in_check("uniaxial_fresnel::run_modes")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total * 19, "uniaxial_fresnel::run_modes")?;

    let mut acc = UlpAccumulator::new(
        "internal_solve",
        INTERNAL_SOLVE_ULP_BUDGET,
        INTERNAL_SOLVE_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_internal_solve(case);
        for c_idx in 0..19usize {
            acc.record(
                case,
                INTERNAL_SOLVE_COMPONENT_NAMES[c_idx],
                cpu[c_idx],
                gpu_out[idx * 19 + c_idx],
            );
        }
    }
    Ok(acc.finish())
}

#[cfg(test)]
mod corner_tests {
    use super::*;

    /// The entry solve is compared out to 89 degrees, the internal solve at both
    /// sides of each pair's critical angle (and across the sweep), and both banks hold the
    /// isotropic pair `n_o == n_e`.
    #[test]
    fn the_uniaxial_fresnel_banks_reach_grazing_critical_and_isotropic_corners() {
        let entry = build_entry_solve_pair_cases();
        let internal = build_internal_solve_cases();
        assert!(
            entry.iter().any(|c| (-c.k_hat[2]).abs() < 0.02),
            "no entry case at 89 degrees"
        );
        assert!(entry.iter().any(|c| c.n_o == c.n_e));
        assert!(internal.iter().any(|c| c.n_o == c.n_e));
        // Past the critical angle of the ordinary index the transmitted mode is evanescent;
        // one case on each side of it is in the bank.
        let cos_of = |c: &InternalSolveCase| c.k_hat[2];
        let sides = |sign: f32| {
            internal.iter().any(|c| {
                let sin_i = cos_of(c).mul_add(-cos_of(c), 1.0).max(0.0).sqrt();
                let scaled_sin = sin_i * c.n_o;
                let excess = scaled_sin - 1.0;
                excess * sign > 0.0 && excess.abs() < 0.05
            })
        };
        assert!(sides(1.0), "no internal case just past the critical angle");
        assert!(
            sides(-1.0),
            "no internal case just below the critical angle"
        );
    }
}
