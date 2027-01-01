//! Exit-event spectral splitting: kernel-level equivalence checks.
//!
//! The checks cover the three per-channel helpers in
//! `renderer/shaders/transport_physics/08_exit_splitting.wgsl`: `compute_channel_transmission`,
//! `compute_uniaxial_exit_transmission` and `narrow_compat`. Each `cpu_*` function below calls the
//! real CPU function, so the reference cannot drift from the code the tracer runs.

use glam::Vec3;

use crate::{
    optics::{
        polarization::StokesVector,
        raytracer::{
            refraction::{
                ChannelTransmissionInputs, DirectionMatch, compute_channel_transmission,
                compute_uniaxial_exit_transmission, context::narrow_compat, directions_match,
            },
            uniaxial_fresnel::{Cplx, InternalPolarizationSolution},
        },
    },
    renderer::gpu::compute,
};

use super::{InCheck, SHADER_SRC, SelfCheck, UlpAccumulator, UlpCheckResult};

// ---------------------------------------------------------------------------------
// compute_channel_transmission
// (optics::raytracer::refraction::exit_split)
// ---------------------------------------------------------------------------------

/// One input case for the channel transmission check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ChannelTransmissionCase {
    n1k: f32,
    n2k: f32,
    cos_i: f32,
    cos_t_k: f32,
    r_unpol: f32,
    cos_2psi_x: f32,
    sin_2psi_x: f32,
    entering_anisotropic: u32,
    azimuth_valid: u32,
    stokes_i: f32,
    stokes_q: f32,
    stokes_u: f32,
    stokes_v: f32,
}

const CHANNEL_TRANSMISSION_ULP_BUDGET: u32 = 64;
const CHANNEL_TRANSMISSION_ABS_FLOOR: f32 = 1e-6;

fn build_channel_transmission_cases() -> Vec<ChannelTransmissionCase> {
    let mut cases = Vec::new();
    let angles_deg = [10.0f32, 30.0, 50.0, 70.0, 80.0, 85.0, 88.0, 89.0];
    let index_pairs = [
        (1.0f32, 1.5f32),
        (1.5, 1.0),
        (1.0, 2.616),
        (2.616, 1.0),
        (1.925, 1.0),
    ];
    let stokes_samples = [
        (1.0f32, 0.0f32, 0.0f32, 0.0f32),
        (1.0, 0.3, -0.4, 0.2),
        (1.0, 1.0, 0.0, 0.0),
    ];
    for &ang in &angles_deg {
        let cos_i = ang.to_radians().cos();
        for &(n1k, n2k) in &index_pairs {
            let eta = n1k / n2k;
            let sin2_t_k = eta * eta * cos_i.mul_add(-cos_i, 1.0);
            if sin2_t_k > 1.0 {
                continue;
            }
            let cos_t_k = (1.0 - sin2_t_k).max(0.0).sqrt();
            // `r_unpol` is the hero's own Fresnel reflectance at (n1k, n2k, cos_i), as in a
            // real bounce dispatch, so every case stays physically self-consistent. An
            // independent sweep could reach r_unpol near 0.02 or 0.98 at geometries no trace
            // produces. Those amplify `1 / (1 - r_unpol)` and the near-normal cancellation in
            // `MuellerMatrix::fresnel_transmission`.
            let r_s =
                f32::mul_add(n1k, -cos_i, n2k * cos_t_k) / f32::mul_add(n1k, cos_i, n2k * cos_t_k);
            let r_p =
                f32::mul_add(n2k, -cos_i, n1k * cos_t_k) / f32::mul_add(n2k, cos_i, n1k * cos_t_k);
            let r_unpol = (0.5 * f32::mul_add(r_s, r_s, r_p * r_p)).clamp(0.02, 0.98);
            for entering_anisotropic in [false, true] {
                for azimuth_valid in [false, true] {
                    for &(si, sq, su, sv) in &stokes_samples {
                        cases.push(ChannelTransmissionCase {
                            n1k,
                            n2k,
                            cos_i,
                            cos_t_k,
                            r_unpol,
                            cos_2psi_x: 0.6,
                            sin_2psi_x: 0.8,
                            entering_anisotropic: u32::from(entering_anisotropic),
                            azimuth_valid: u32::from(azimuth_valid),
                            stokes_i: si,
                            stokes_q: sq,
                            stokes_u: su,
                            stokes_v: sv,
                        });
                    }
                }
            }
        }
    }
    push_total_internal_reflection_channel_cases(&mut cases, &stokes_samples);
    cases
}

/// Appends the channels that are totally internally reflected at an exit the hero channel
/// passes: `sin2_t_k > 1`, so the caller hands `compute_channel_transmission` `cos_t_k = 0`.
/// The hero's own reflectance `r_unpol` stays a physical value of its own (the hero transmits).
fn push_total_internal_reflection_channel_cases(
    cases: &mut Vec<ChannelTransmissionCase>,
    stokes_samples: &[(f32, f32, f32, f32)],
) {
    for &ang in &[50.0f32, 70.0, 80.0, 85.0] {
        let cos_i = ang.to_radians().cos();
        for &(n1k, n2k) in &[(1.5f32, 1.0f32), (2.616, 1.0), (1.925, 1.0)] {
            let sin2_t_k = (n1k / n2k) * (n1k / n2k) * cos_i.mul_add(-cos_i, 1.0);
            if sin2_t_k <= 1.0 {
                continue;
            }
            for entering_anisotropic in [false, true] {
                for &(si, sq, su, sv) in stokes_samples {
                    cases.push(ChannelTransmissionCase {
                        n1k,
                        n2k,
                        cos_i,
                        cos_t_k: 0.0,
                        r_unpol: 0.3,
                        cos_2psi_x: 0.6,
                        sin_2psi_x: 0.8,
                        entering_anisotropic: u32::from(entering_anisotropic),
                        azimuth_valid: 1,
                        stokes_i: si,
                        stokes_q: sq,
                        stokes_u: su,
                        stokes_v: sv,
                    });
                }
            }
        }
    }
}

/// The real `refraction::compute_channel_transmission` on one case, with no lookup tables (the
/// closed Fresnel forms, which the kernel mirrors).
fn cpu_compute_channel_transmission(c: &ChannelTransmissionCase) -> [f32; 5] {
    let inputs = ChannelTransmissionInputs {
        n1k: c.n1k,
        n2k: c.n2k,
        cos_i: c.cos_i,
        cos_t_k: c.cos_t_k,
        r_unpol: c.r_unpol,
        entering_anisotropic: c.entering_anisotropic != 0,
        entry_mode_azimuth2: (c.azimuth_valid != 0).then_some((c.cos_2psi_x, c.sin_2psi_x)),
        incident_stokes_k: StokesVector::new(c.stokes_i, c.stokes_q, c.stokes_u, c.stokes_v),
    };
    let (transmitted, r_unpol_k) = compute_channel_transmission(&inputs, None);
    [
        transmitted.i,
        transmitted.q,
        transmitted.u,
        transmitted.v,
        r_unpol_k,
    ]
}

const CHANNEL_TRANSMISSION_COMPONENT_NAMES: [&str; 5] = [
    "transmitted.i",
    "transmitted.q",
    "transmitted.u",
    "transmitted.v",
    "r_unpol_k",
];

/// Runs the channel transmission check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_channel_transmission(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<ChannelTransmissionCase>> {
    let cases = build_channel_transmission_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "channel_transmission in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "channel_transmission out",
        total * 5,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "channel_transmission_main",
        SHADER_SRC,
        "channel_transmission_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "channel_transmission bind group",
        &pipeline,
        &[(50, &in_buf), (51, &out_buf)],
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
    .in_check("exit_splitting::run_channel_transmission")?;
    let gpu_out: Vec<f32> = ctx.checked_readback(
        &out_buf,
        total * 5,
        "exit_splitting::run_channel_transmission",
    )?;

    let mut acc = UlpAccumulator::new(
        "compute_channel_transmission",
        CHANNEL_TRANSMISSION_ULP_BUDGET,
        CHANNEL_TRANSMISSION_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_compute_channel_transmission(case);
        for c_idx in 0..5usize {
            acc.record(
                case,
                CHANNEL_TRANSMISSION_COMPONENT_NAMES[c_idx],
                cpu[c_idx],
                gpu_out[idx * 5 + c_idx],
            );
        }
    }
    Ok(acc.finish())
}

// ---------------------------------------------------------------------------------
// compute_uniaxial_exit_transmission
// (optics::raytracer::refraction::uniaxial_internal)
// ---------------------------------------------------------------------------------

/// One input case for the uniaxial exit transmission check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UniaxialExitTransmissionCase {
    t_s_re: f32,
    t_s_im: f32,
    t_p_re: f32,
    t_p_im: f32,
    flux_ts: f32,
    flux_tp: f32,
    flux_inc: f32,
    r_branch: f32,
    incident_i: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

const UNIAXIAL_EXIT_TRANSMISSION_ULP_BUDGET: u32 = 64;
const UNIAXIAL_EXIT_TRANSMISSION_ABS_FLOOR: f32 = 1e-6;

fn build_uniaxial_exit_transmission_cases() -> Vec<UniaxialExitTransmissionCase> {
    let mut cases = Vec::new();
    let amps = [0.0f32, 0.3, 0.7, 1.0, -0.2];
    let fluxes = [0.2f32, 0.6, 1.0, 1.8];
    let r_branch_vals = [0.02f32, 0.3, 0.6, 0.98];
    let incident_i_vals = [0.0f32, 0.5, 1.0, 3.5];
    for &t_s_re in &amps {
        for &t_p_re in &amps {
            for &flux_ts in &fluxes {
                for &flux_inc in &fluxes {
                    for &r_branch in &r_branch_vals {
                        for &incident_i in &incident_i_vals {
                            cases.push(UniaxialExitTransmissionCase {
                                t_s_re,
                                t_s_im: 0.1 * t_p_re,
                                t_p_re,
                                t_p_im: -0.15 * t_s_re,
                                flux_ts,
                                flux_tp: flux_ts.mul_add(0.7, 0.1),
                                flux_inc,
                                r_branch,
                                incident_i,
                                _pad0: 0.0,
                                _pad1: 0.0,
                                _pad2: 0.0,
                            });
                        }
                    }
                }
            }
        }
    }
    cases
}

/// The real `refraction::compute_uniaxial_exit_transmission` on one case. The solution carries
/// only the fields the function reads (`t_s`, `t_p` and their fluxes); the reflected-mode
/// fields are zero.
fn cpu_compute_uniaxial_exit_transmission(c: &UniaxialExitTransmissionCase) -> [f32; 5] {
    let zero = Cplx { re: 0.0, im: 0.0 };
    let solution = InternalPolarizationSolution {
        r_o: zero,
        r_e: zero,
        t_s: Cplx {
            re: c.t_s_re,
            im: c.t_s_im,
        },
        t_p: Cplx {
            re: c.t_p_re,
            im: c.t_p_im,
        },
        flux_ro: 0.0,
        flux_re: 0.0,
        flux_ts: c.flux_ts,
        flux_tp: c.flux_tp,
        flux_inc: c.flux_inc,
        o_hat: Vec3::ZERO,
        e_hat: Vec3::ZERO,
    };
    let (transmitted, i_unit) =
        compute_uniaxial_exit_transmission(solution, c.r_branch, c.incident_i);
    [
        transmitted.i,
        transmitted.q,
        transmitted.u,
        transmitted.v,
        i_unit,
    ]
}

const UNIAXIAL_EXIT_TRANSMISSION_COMPONENT_NAMES: [&str; 5] = [
    "transmitted.i",
    "transmitted.q",
    "transmitted.u",
    "transmitted.v",
    "i_unit",
];

/// Runs the uniaxial exit transmission check against the CPU reference.
///
/// # Errors
///
/// As [`run_channel_transmission`].
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_uniaxial_exit_transmission(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<UniaxialExitTransmissionCase>> {
    let cases = build_uniaxial_exit_transmission_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "uniaxial_exit_transmission in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "uniaxial_exit_transmission out",
        total * 5,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "uniaxial_exit_transmission_main",
        SHADER_SRC,
        "uniaxial_exit_transmission_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "uniaxial_exit_transmission bind group",
        &pipeline,
        &[(52, &in_buf), (53, &out_buf)],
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
    .in_check("exit_splitting::run_exit_splitting")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total * 5, "exit_splitting::run_exit_splitting")?;

    let mut acc = UlpAccumulator::new(
        "compute_uniaxial_exit_transmission",
        UNIAXIAL_EXIT_TRANSMISSION_ULP_BUDGET,
        UNIAXIAL_EXIT_TRANSMISSION_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_compute_uniaxial_exit_transmission(case);
        for c_idx in 0..5usize {
            acc.record(
                case,
                UNIAXIAL_EXIT_TRANSMISSION_COMPONENT_NAMES[c_idx],
                cpu[c_idx],
                gpu_out[idx * 5 + c_idx],
            );
        }
    }
    Ok(acc.finish())
}

// ---------------------------------------------------------------------------------
// narrow_compat (optics::raytracer::refraction::context) -- exact u32 equality, not a ULP
// comparison, because the output is an integer bitmask. So it uses its own result type
// rather than `UlpCheckResult`.
// ---------------------------------------------------------------------------------

/// One input case for the narrow compat check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct NarrowCompatCase {
    dirs: [[f32; 4]; 8],
    hero_match_mask: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

#[derive(Debug, Clone, Copy)]
struct NarrowCompatMismatch {
    case_index: usize,
    channel: usize,
    cpu: u32,
    gpu: u32,
}

/// Outcome of the narrow compat check.
#[derive(Debug, Clone)]
pub struct NarrowCompatResult {
    /// Total number of cases run.
    pub total_cases: usize,
    /// Mismatches found.
    pub mismatches: usize,
    first_mismatch: Option<NarrowCompatMismatch>,
}

impl NarrowCompatResult {
    /// Whether at least one case ran and every compared value matched (a run of no cases
    /// proves nothing).
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.total_cases > 0 && self.mismatches == 0
    }

    /// Human-readable description of the first mismatch.
    #[must_use]
    pub fn describe_first_mismatch(&self) -> String {
        self.first_mismatch.map_or_else(
            || "none".to_string(),
            |m| {
                format!(
                    "case {} channel {}: cpu=0x{:02x} gpu=0x{:02x}",
                    m.case_index, m.channel, m.cpu, m.gpu
                )
            },
        )
    }
}

fn build_narrow_compat_cases() -> Vec<NarrowCompatCase> {
    let mut cases = Vec::new();
    // A grid of direction sets. The hero (channel 0) direction is +Z. Each other channel is
    // exactly +Z (a match), a small perturbation inside the match tolerance (a match) or a
    // large one (a mismatch). Channel 4 always has `.w` = 0, which exercises the CPU `None`
    // path. `hero_match_mask` bit `j` is set when `directions_match` holds between channel `j`
    // and the hero, as a bounce-dispatch call site derives it.
    let hero_dir = Vec3::new(0.0, 0.0, 1.0);
    // 1 mrad off the hero, well inside the match tolerance, so CPU and kernel agree on it.
    let close = Vec3::new(0.001, 0.0, 1.0).normalize();
    let far = Vec3::new(0.6, 0.4, 0.6).normalize();
    // A second direction off the hero and off `far`: two channels that both left the hero do not
    // all agree with each other (channel 7 included, as it is in every pattern of the grid).
    let far_other = Vec3::new(-0.5, 0.7, 0.5).normalize();
    let variants = [hero_dir, close, far, far_other];
    for pattern in 0..variants.len().pow(7) {
        let mut p = pattern;
        let mut dirs = [[0.0f32; 4]; 8];
        dirs[0] = [hero_dir.x, hero_dir.y, hero_dir.z, 1.0];
        let mut hero_match_mask = 0u32;
        for (ch, slot) in dirs.iter_mut().enumerate().skip(1) {
            let variant = p % variants.len();
            p /= variants.len();
            let valid = ch % 4 != 0; // channel 4 always invalid, exercising Option::None
            let d = variants[variant];
            *slot = [d.x, d.y, d.z, f32::from(u8::from(valid))];
            if directions_match(d, hero_dir) {
                hero_match_mask |= 1 << ch;
            }
        }
        cases.push(NarrowCompatCase {
            dirs,
            hero_match_mask,
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        });
    }
    cases
}

/// The real `refraction::context::narrow_compat` on one case, with hero index 0 as in the WGSL
/// mirror and the exact-bound direction rule (`directions_match`) the kernel applies.
fn cpu_narrow_compat(case: &NarrowCompatCase) -> [u32; 8] {
    let dirs: [Option<Vec3>; 8] = std::array::from_fn(|k| {
        let d = case.dirs[k];
        (d[3] > 0.5).then(|| Vec3::new(d[0], d[1], d[2]))
    });
    let hero_match: [bool; 8] = std::array::from_fn(|k| (case.hero_match_mask >> k) & 1 != 0);
    let mut compat = [u8::MAX; 8];
    narrow_compat(&mut compat, &dirs, 0, hero_match, DirectionMatch::Exact);
    compat.map(u32::from)
}

/// Runs the narrow compat check against the CPU reference.
///
/// # Errors
///
/// As [`run_channel_transmission`].
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_narrow_compat(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<NarrowCompatResult> {
    let cases = build_narrow_compat_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "narrow_compat in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<u32>(
        &ctx.device,
        "narrow_compat out",
        total * 8,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "narrow_compat_main",
        SHADER_SRC,
        "narrow_compat_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "narrow_compat bind group",
        &pipeline,
        &[(54, &in_buf), (55, &out_buf)],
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
    .in_check("exit_splitting::run_modes")?;
    let gpu_out: Vec<u32> =
        ctx.checked_readback(&out_buf, total * 8, "exit_splitting::run_modes")?;

    let mut mismatches = 0usize;
    let mut first_mismatch = None;
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_narrow_compat(case);
        for ch in 0..8usize {
            let gpu = gpu_out[idx * 8 + ch];
            if cpu[ch] != gpu {
                mismatches += 1;
                if first_mismatch.is_none() {
                    first_mismatch = Some(NarrowCompatMismatch {
                        case_index: idx,
                        channel: ch,
                        cpu: cpu[ch],
                        gpu,
                    });
                }
            }
        }
    }

    Ok(NarrowCompatResult {
        total_cases: total,
        mismatches,
        first_mismatch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The channel-transmission bank reaches grazing exits (89 degrees) and the
    /// total-internal-reflection branch (`cos_t_k = 0`), and the narrow-compat bank holds every
    /// pattern of the four directions over channels 1 to 7 (not a capped subset), so channel 7
    /// is sometimes off the hero direction.
    #[test]
    fn the_exit_splitting_banks_reach_tir_grazing_and_every_compat_pattern() {
        let channel = build_channel_transmission_cases();
        assert!(
            channel.iter().any(|c| c.cos_i < 0.02),
            "no exit at 89 degrees"
        );
        assert!(
            channel.iter().any(|c| c.cos_t_k == 0.0),
            "no TIR channel case"
        );
        let compat = build_narrow_compat_cases();
        assert_eq!(compat.len(), 4usize.pow(7));
        assert!(compat.iter().any(|c| c.hero_match_mask & (1 << 7) == 0));
        assert!(compat.iter().any(|c| c.hero_match_mask & (1 << 7) != 0));
    }

    /// The CPU references of the three exit-splitting banks are the tracer's own
    /// functions, not transcriptions: on every case of each bank they equal, bit for bit, a direct
    /// call of `compute_channel_transmission`, `compute_uniaxial_exit_transmission` and
    /// `context::narrow_compat` on inputs built here from the case fields. A reference that
    /// drifts from the tracer (a transcribed formula) breaks the equality.
    #[test]
    fn the_exit_splitting_references_are_the_tracer_functions() {
        for c in &build_channel_transmission_cases() {
            let inputs = ChannelTransmissionInputs {
                n1k: c.n1k,
                n2k: c.n2k,
                cos_i: c.cos_i,
                cos_t_k: c.cos_t_k,
                r_unpol: c.r_unpol,
                entering_anisotropic: c.entering_anisotropic != 0,
                entry_mode_azimuth2: (c.azimuth_valid != 0).then_some((c.cos_2psi_x, c.sin_2psi_x)),
                incident_stokes_k: StokesVector::new(
                    c.stokes_i, c.stokes_q, c.stokes_u, c.stokes_v,
                ),
            };
            let (t, r) = compute_channel_transmission(&inputs, None);
            assert_eq!(
                cpu_compute_channel_transmission(c).map(f32::to_bits),
                [t.i, t.q, t.u, t.v, r].map(f32::to_bits),
                "{c:?}"
            );
        }
        for c in &build_uniaxial_exit_transmission_cases() {
            let cplx = |re, im| Cplx { re, im };
            let solution = InternalPolarizationSolution {
                r_o: cplx(0.0, 0.0),
                r_e: cplx(0.0, 0.0),
                t_s: cplx(c.t_s_re, c.t_s_im),
                t_p: cplx(c.t_p_re, c.t_p_im),
                flux_ro: 0.0,
                flux_re: 0.0,
                flux_ts: c.flux_ts,
                flux_tp: c.flux_tp,
                flux_inc: c.flux_inc,
                o_hat: Vec3::ZERO,
                e_hat: Vec3::ZERO,
            };
            let (t, unit) = compute_uniaxial_exit_transmission(solution, c.r_branch, c.incident_i);
            assert_eq!(
                cpu_compute_uniaxial_exit_transmission(c).map(f32::to_bits),
                [t.i, t.q, t.u, t.v, unit].map(f32::to_bits),
                "{c:?}"
            );
        }
        for case in &build_narrow_compat_cases() {
            let dirs: [Option<Vec3>; 8] = std::array::from_fn(|k| {
                let d = case.dirs[k];
                (d[3] > 0.5).then(|| Vec3::new(d[0], d[1], d[2]))
            });
            let hero_match: [bool; 8] =
                std::array::from_fn(|k| (case.hero_match_mask >> k) & 1 != 0);
            let mut compat = [u8::MAX; 8];
            narrow_compat(&mut compat, &dirs, 0, hero_match, DirectionMatch::Exact);
            assert_eq!(cpu_narrow_compat(case), compat.map(u32::from));
        }
    }

    /// A narrow-compat run of no cases does not pass.
    #[test]
    fn a_narrow_compat_run_of_no_cases_does_not_pass() {
        let empty = NarrowCompatResult {
            total_cases: 0,
            mismatches: 0,
            first_mismatch: None,
        };
        assert!(!empty.passed());
    }
}
