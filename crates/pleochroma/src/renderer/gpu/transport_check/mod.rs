//! Per-function ULP checks for the small pieces `shaders/spectral_transport.wgsl`'s
//! megakernel inlines -- driven by `shaders/transport_functions.wgsl`.
//!
//! Every case bank is compared against the REAL CPU function it was translated from. The real
//! functions are `optics::raytracer::refraction::{compute_channel_transmission,
//! compute_uniaxial_exit_transmission, context::narrow_compat}` (`exit_splitting`), the four
//! `optics::polarization::MuellerMatrix` constructors plus `StokesVector::apply_matrix`,
//! `optics::raytracer::signed_frame_rotation_psi`, `optics::raytracer::tir_phase_delta`,
//! `optics::dispersion::DispersionModel::evaluate`, `optics::raytracer::spectral_absorption`,
//! `optics::birefringence::{BirefringenceParams::ordinary_eigen_polarization,
//! BirefringenceParams::extraordinary_eigen_polarization}` and the
//! `AbsorptionTensor3::quadratic_form` midpoint of the isotropic absorption.
//!
//! Not covered here: the `r_s`/`r_p`/`t_s`/`t_p` Fresnel amplitudes. They are one function on
//! the CPU (`FresnelAmplitudes::closed_form`, with the table-served `fresnel_amplitudes`), and
//! `optics::tables::gpu_tests` compares the GPU `ot_amplitudes` lookup against both at relative
//! 1e-5: served cases, declined cases and a disabled buffer (the closed-form fallback).
//! `estimator_check`'s furnace anchor and the Tier 3 image comparison exercise them too, with
//! coarser localization.
//!
//! Split into one file per case-bank family; see each submodule's own doc comment for
//! what it owns. This file keeps only what every submodule shares: the generated shader
//! source, the `UlpCheckResult`/`UlpArgmax`/`UlpAccumulator` harness types, the
//! `STOKES_SAMPLES` fixture, and the `run_stokes_case_bank` dispatcher shared by the
//! four Mueller-matrix-and-`StokesVector::apply_matrix` case banks.

use crate::renderer::gpu::{
    compute,
    self_check_error::{InCheck, SelfCheck},
    ulp::{ulp_distance, within_tolerance},
};

mod absorption_pleochroism;
mod bragg;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod crystal_boundary;
mod dispersion;
mod eigenmodes_biaxial;
mod eigenmodes_uniaxial;
mod exit_splitting;
#[cfg(test)]
mod fma_twin_tests;
mod frame_and_tir;
mod fresnel;
mod nee;
mod oriented;
mod scattering;
mod surface;
mod uniaxial_fresnel;

pub use surface::{
    SurfAlbedoCase, SurfGroundCase, SurfLobeCase, SurfTisCase, SurfWordCase, run_surface_albedo,
    run_surface_ground, run_surface_lobe, run_surface_tis, run_surface_word,
};

pub use nee::{
    BalanceHeuristicCase, Dist1dFindBucketCase, Dist2dPdfCase, Dist2dSampleCase, NeeGroundCase,
    NeeHgScatterCase, run_balance_heuristic, run_dist1d_find_bucket, run_dist2d_pdf,
    run_dist2d_sample, run_dist2d_sample_zero_height, run_dist2d_sample_zero_width, run_nee_ground,
    run_nee_hg_scatter,
};

pub use absorption_pleochroism::{
    AbsorptionBandGpu, AbsorptionCase, AssignedModeAlphaUniaxialCase, PleochroicCase,
    run_absorption, run_absorption_over_count, run_assigned_mode_alpha_uniaxial,
    run_isotropic_alpha,
};
pub use bragg::{BraggCase, run_bragg};
pub use dispersion::{DispersionCase, run_dispersion};
pub use eigenmodes_biaxial::{
    AssignedModeAlphaBiaxialCase, BiaxialCurvesCase, BiaxialEigenPolarizationCase,
    BiaxialModePoyntingCase, BiaxialResolveEntryModeCase, BiaxialWaveIndicesCase,
    UniaxialAbsorptionBiaxialCase, run_assigned_mode_alpha_biaxial, run_biaxial_curves,
    run_biaxial_eigen_polarization, run_biaxial_mode_poynting, run_biaxial_resolve_entry_mode,
    run_biaxial_wave_indices, run_uniaxial_absorption_biaxial,
};
pub use eigenmodes_uniaxial::{
    EigenPolarizationCase, ThetaCCase, WalkOffCase, run_eigen_polarization, run_theta_c,
    run_walk_off,
};
pub use frame_and_tir::{
    FrameRotationCase, SignedPsiCase, TirPhaseDeltaCase, TirRetardationCase, run_frame_rotation,
    run_signed_psi, run_tir_phase_delta, run_tir_retardation,
};
pub use fresnel::{
    FresnelReflectionCase, FresnelTransmissionCase, run_fresnel_reflection,
    run_fresnel_transmission,
};
pub use oriented::{OrientedCase, run_oriented};
pub use uniaxial_fresnel::{
    EntrySolvePairCase, InternalSolveCase, run_entry_solve_pair, run_internal_solve,
};
pub use exit_splitting::{
    ChannelTransmissionCase, NarrowCompatCase, NarrowCompatResult, UniaxialExitTransmissionCase,
    run_channel_transmission, run_narrow_compat, run_uniaxial_exit_transmission,
};
pub use scattering::{
    HgPhaseCase, HgSampleCase, ScatterOrExtinguishCase, run_hg_phase, run_hg_sample,
    run_scatter_or_extinguish,
};

// `transport_functions.wgsl` relies on the functions of `shaders/transport_physics.wgsl`,
// so `build.rs` concatenates the two into `$OUT_DIR/transport_functions.generated.wgsl`,
// the source compiled here. See `transport_physics.wgsl`'s header comment.
const SHADER_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/transport_functions.generated.wgsl"
));

// ---------------------------------------------------------------------------------
// Shared accumulator. A deliberate duplicate of `environment_check`'s private
// `UlpAccumulator`; see `renderer::gpu::ulp` for why small self-test helpers are
// duplicated rather than shared.
// ---------------------------------------------------------------------------------

/// Outcome of one ULP check.
#[derive(Debug, Clone)]
pub struct UlpCheckResult<Case: Clone> {
    /// Short name of the check.
    pub label: &'static str,
    /// Total number of compared values.
    pub total_comparisons: usize,
    /// Maximum tolerated ULP distance.
    pub budget: u32,
    /// Absolute magnitude below which differences are exempt from the ULP budget.
    pub abs_floor: f32,
    /// Largest ULP distance among non-exempt comparisons.
    pub max_ulp: u32,
    /// Largest ULP distance including exempt comparisons.
    pub max_raw_ulp: u32,
    /// Number of comparisons that exceeded the budget.
    pub over_budget_count: usize,
    /// Number of comparisons exempted by the absolute floor.
    pub exempted_count: usize,
    /// Comparison with the largest ULP distance.
    pub argmax: Option<UlpArgmax<Case>>,
    /// The first eight over-budget comparisons in record order, so a FAIL names every
    /// offender and not only the worst one.
    pub over_budget_samples: Vec<UlpArgmax<Case>>,
}

/// The comparison with the largest error in the ulp check.
#[derive(Debug, Clone)]
pub struct UlpArgmax<Case: Clone> {
    /// Input case that produced this result.
    pub case: Case,
    /// Name of the compared output component.
    pub component: &'static str,
    /// Value produced by the CPU reference.
    pub cpu: f32,
    /// Value produced by the GPU shader.
    pub gpu: f32,
    /// Distance between the CPU and GPU values in units in the last place.
    pub ulp: u32,
}

impl<Case: Clone> UlpCheckResult<Case> {
    /// Whether the bank compared at least one value and every compared value stayed within its
    /// budget. A bank that compared nothing (a case lookup that found no case) does not pass.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.total_comparisons > 0 && self.over_budget_count == 0
    }
}

struct UlpAccumulator<Case: Clone> {
    label: &'static str,
    budget: u32,
    abs_floor: f32,
    total: usize,
    max_ulp: u32,
    max_raw_ulp: u32,
    over_budget: usize,
    exempted: usize,
    argmax: Option<UlpArgmax<Case>>,
    samples: Vec<UlpArgmax<Case>>,
}

impl<Case: Clone> UlpAccumulator<Case> {
    const fn new(label: &'static str, budget: u32, abs_floor: f32) -> Self {
        Self {
            label,
            budget,
            abs_floor,
            total: 0,
            max_ulp: 0,
            max_raw_ulp: 0,
            over_budget: 0,
            exempted: 0,
            argmax: None,
            samples: Vec::new(),
        }
    }

    fn record(&mut self, case: &Case, component: &'static str, cpu: f32, gpu: f32) {
        self.record_with_floor(case, component, cpu, gpu, self.abs_floor);
    }

    /// [`Self::record`] with its own absolute floor, for a component whose GPU precision is
    /// bounded absolutely rather than in ULPs (a direction built from WGSL `sin`/`cos`).
    fn record_with_floor(
        &mut self,
        case: &Case,
        component: &'static str,
        cpu: f32,
        gpu: f32,
        abs_floor: f32,
    ) {
        self.total += 1;
        let ulp = ulp_distance(cpu, gpu);
        if ulp > self.max_raw_ulp {
            self.max_raw_ulp = ulp;
        }
        let within = within_tolerance(cpu, gpu, self.budget, abs_floor);
        if within && ulp > self.budget {
            // Over the ULP budget, rescued by the absolute floor.
            self.exempted += 1;
            return;
        }
        // Every non-exempt comparison feeds `max_ulp` (its documented meaning), so a PASS
        // shows how close the check came to its budget; on a FAIL the argmax is still the
        // worst over-budget comparison, since that exceeds every within-budget one.
        if !within {
            self.over_budget += 1;
            if self.samples.len() < 8 {
                self.samples.push(UlpArgmax {
                    case: case.clone(),
                    component,
                    cpu,
                    gpu,
                    ulp,
                });
            }
        }
        if ulp > self.max_ulp {
            self.max_ulp = ulp;
            self.argmax = Some(UlpArgmax {
                case: case.clone(),
                component,
                cpu,
                gpu,
                ulp,
            });
        }
    }

    fn finish(self) -> UlpCheckResult<Case> {
        UlpCheckResult {
            label: self.label,
            total_comparisons: self.total,
            budget: self.budget,
            abs_floor: self.abs_floor,
            max_ulp: self.max_ulp,
            max_raw_ulp: self.max_raw_ulp,
            over_budget_count: self.over_budget,
            exempted_count: self.exempted,
            argmax: self.argmax,
            over_budget_samples: self.samples,
        }
    }
}

/// A handful of representative Stokes states every Mueller-matrix case bank applies its
/// matrix to: fully unpolarized, fully +Q polarized, fully +U (45 degree) polarized,
/// fully +V (right circular) polarized, and one generic partially-polarized state with
/// all four components nonzero -- so a bug that only shows up when a specific component
/// is nonzero (e.g. a swapped row/column) cannot hide behind an all-unpolarized sweep.
const STOKES_SAMPLES: [[f32; 4]; 5] = [
    [1.0, 0.0, 0.0, 0.0],
    [1.0, 1.0, 0.0, 0.0],
    [1.0, 0.0, 1.0, 0.0],
    [1.0, 0.0, 0.0, 1.0],
    [1.0, 0.3, -0.4, 0.2],
];

/// Bundles a Mueller-matrix case bank's fixed dispatch/tolerance configuration, purely
/// to keep [`run_stokes_case_bank`]'s argument count within clippy's
/// `too_many_arguments` limit -- every field is a compile-time-known constant at each
/// of the four call sites, never data.
struct StokesCaseBankConfig {
    entry_point: &'static str,
    in_binding: u32,
    out_binding: u32,
    budget: u32,
    abs_floor: f32,
}

/// Shared dispatch for the four Mueller-matrix case banks above: upload `cases` to
/// `config.in_binding`, dispatch `config.entry_point`, read back 4 floats/case from
/// `config.out_binding`, and compare against `cpu_fn` under a hybrid ULP/abs-floor
/// accumulator.
fn run_stokes_case_bank<C: bytemuck::Pod + Clone + std::fmt::Debug>(
    ctx: &crate::renderer::gpu::GpuContext,
    config: &StokesCaseBankConfig,
    cases: &[C],
    cpu_fn: impl Fn(&C) -> [f32; 4],
) -> SelfCheck<UlpCheckResult<C>> {
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "transport case in",
        cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "transport case out",
        total * 4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        config.entry_point,
        SHADER_SRC,
        config.entry_point,
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "transport case bind group",
        &pipeline,
        &[(config.in_binding, &in_buf), (config.out_binding, &out_buf)],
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
    .in_check(config.entry_point)?;
    let gpu_out: Vec<f32> = ctx.checked_readback(&out_buf, total * 4, config.entry_point)?;

    let mut acc = UlpAccumulator::new(
        entry_point_label(config.entry_point),
        config.budget,
        config.abs_floor,
    );
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_fn(case);
        for (c_idx, comp) in ["i", "q", "u", "v"].iter().enumerate() {
            acc.record(case, comp, cpu[c_idx], gpu_out[idx * 4 + c_idx]);
        }
    }
    Ok(acc.finish())
}

const fn entry_point_label(entry_point: &str) -> &'static str {
    match entry_point.as_bytes() {
        b"frame_rotation_main" => "frame_rotation",
        b"fresnel_reflection_main" => "fresnel_reflection",
        b"fresnel_transmission_main" => "fresnel_transmission",
        b"tir_retardation_main" => "tir_retardation",
        _ => "unknown",
    }
}

/// One `#[test]` per case bank, so `cargo test` runs every bank, not only the harness example.
///
/// Each test runs its bank on a real adapter and requires every compared value inside the
/// bank's budget. It skips with a reported skip when no adapter exists (`PLEOCHROMA_REQUIRE_GPU=1`
/// turns that into a failure), like the other hardware tests. A bank is one line of the table
/// below; add or delete the line together with the bank.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod bank_tests {
    use crate::renderer::gpu::{merge_tests::renderer_or_skip, self_check_error::SelfCheckError};

    /// Declares one test per `name => bank` line: `bank` is the bank's `run_*` function, which
    /// takes the context and returns a result with `passed()`, or the error of a check that could
    /// not run (which fails the test with the check's name in its text).
    macro_rules! bank_tests {
        ($($test:ident => $run:path,)+) => {
            $(
                #[test]
                fn $test() -> Result<(), SelfCheckError> {
                    let Some(renderer) = renderer_or_skip(stringify!($test)) else {
                        return Ok(());
                    };
                    let result = $run(renderer.context())?;
                    assert!(result.passed(), "{}: {result:#?}", stringify!($run));
                    Ok(())
                }
            )+
        };
    }

    bank_tests! {
        absorption_bank_passes => super::run_absorption,
        absorption_band_count_above_eight_passes => super::run_absorption_over_count,
        isotropic_alpha_bank_passes => super::run_isotropic_alpha,
        assigned_mode_alpha_uniaxial_bank_passes => super::run_assigned_mode_alpha_uniaxial,
        bragg_bank_passes => super::run_bragg,
        dispersion_bank_passes => super::run_dispersion,
        assigned_mode_alpha_biaxial_bank_passes => super::run_assigned_mode_alpha_biaxial,
        biaxial_curves_bank_passes => super::run_biaxial_curves,
        biaxial_eigen_polarization_bank_passes => super::run_biaxial_eigen_polarization,
        biaxial_mode_poynting_bank_passes => super::run_biaxial_mode_poynting,
        biaxial_resolve_entry_mode_bank_passes => super::run_biaxial_resolve_entry_mode,
        uniaxial_absorption_biaxial_bank_passes => super::run_uniaxial_absorption_biaxial,
        biaxial_wave_indices_bank_passes => super::run_biaxial_wave_indices,
        eigen_polarization_bank_passes => super::run_eigen_polarization,
        theta_c_bank_passes => super::run_theta_c,
        walk_off_bank_passes => super::run_walk_off,
        frame_rotation_bank_passes => super::run_frame_rotation,
        tir_retardation_bank_passes => super::run_tir_retardation,
        signed_psi_bank_passes => super::run_signed_psi,
        tir_phase_delta_bank_passes => super::run_tir_phase_delta,
        fresnel_reflection_bank_passes => super::run_fresnel_reflection,
        fresnel_transmission_bank_passes => super::run_fresnel_transmission,
        balance_heuristic_bank_passes => super::run_balance_heuristic,
        dist1d_find_bucket_bank_passes => super::run_dist1d_find_bucket,
        dist2d_pdf_bank_passes => super::run_dist2d_pdf,
        dist2d_sample_bank_passes => super::run_dist2d_sample,
        // The shipped HDR column wrap (`hdr_wrap_x`) with a map of width 0 in the dims buffer.
        dist2d_sample_zero_width_bank_passes => super::run_dist2d_sample_zero_width,
        dist2d_sample_zero_height_bank_passes => super::run_dist2d_sample_zero_height,
        nee_hg_scatter_bank_passes => super::run_nee_hg_scatter,
        // The shipped `nee_contribution_ground` of the frosted arm.
        nee_ground_bank_passes => super::run_nee_ground,
        oriented_bank_passes => super::run_oriented,
        entry_solve_pair_bank_passes => super::run_entry_solve_pair,
        internal_solve_bank_passes => super::run_internal_solve,
        // The three exit-splitting banks compare the GPU with the tracer's own functions
        // (`compute_channel_transmission`, `compute_uniaxial_exit_transmission`, `narrow_compat`).
        channel_transmission_bank_passes => super::run_channel_transmission,
        uniaxial_exit_transmission_bank_passes => super::run_uniaxial_exit_transmission,
        narrow_compat_bank_passes => super::run_narrow_compat,
        hg_phase_bank_passes => super::run_hg_phase,
        hg_sample_bank_passes => super::run_hg_sample,
        scatter_or_extinguish_bank_passes => super::run_scatter_or_extinguish,
        surface_lobe_bank_passes => super::run_surface_lobe,
        surface_tis_bank_passes => super::run_surface_tis,
        surface_word_bank_passes => super::run_surface_word,
        surface_albedo_bank_passes => super::run_surface_albedo,
        surface_ground_bank_passes => super::run_surface_ground,
    }
}

#[cfg(test)]
mod verdict_tests {
    use super::UlpAccumulator;

    /// A bank that compared nothing (a renamed material drops its cases) does
    /// not pass; the same bank with one comparison inside the budget does, and one outside the
    /// budget does not.
    #[test]
    fn a_bank_with_zero_comparisons_does_not_pass() {
        let empty = UlpAccumulator::<u8>::new("empty", 8, 1e-6).finish();
        assert_eq!(empty.total_comparisons, 0);
        assert!(!empty.passed(), "zero comparisons must not pass");

        let mut acc = UlpAccumulator::<u8>::new("one", 8, 1e-6);
        acc.record(&0, "x", 1.0, 1.0);
        assert!(acc.finish().passed());

        let mut acc = UlpAccumulator::<u8>::new("off", 8, 1e-6);
        acc.record(&0, "x", 1.0, 2.0);
        assert!(!acc.finish().passed());
    }
}
