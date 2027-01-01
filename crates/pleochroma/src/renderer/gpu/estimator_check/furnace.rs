//! The energy-conservation furnace anchors.
//!
//! A colorless, non-dispersive, non-absorbing
//! cubic gem inside a uniform (direction-independent) environment must return exactly
//! that uniform radiance in expectation, on both CPU and GPU, checked against the analytic
//! target and not merely CPU against GPU. See [`run_furnace`].

use crate::{
    color::cie1931::cie_1931_cmf,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, FacetFinish},
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, encode_facet_finishes, transport_env_mode},
        env_map::{EnvironmentMap, rgb_to_spectral_radiance},
    },
};
use glam::Vec3;

use crate::renderer::gpu::self_check_error::SelfCheck;

use super::{
    CpuScene, MaterialForDispatch, SceneBuffersForDispatch, TransportPipelines, WelfordXyz,
    bruted_girdle_finishes, camera_params_for, cpu_sample_xyz, cpu_samples, dispatch_transport,
    dispatch_transport_for_class, furnace_material, round_brilliant_planes, test_camera, z_score,
};

/// Outcome of the furnace check.
#[derive(Debug, Clone)]
pub struct FurnaceResult {
    /// Analytic target.
    pub analytic_target: Vec3,
    /// Cpu mean.
    pub cpu_mean: Vec3,
    /// Gpu mean.
    pub gpu_mean: Vec3,
    /// Cpu relative error.
    pub cpu_relative_error: f32,
    /// Gpu relative error.
    pub gpu_relative_error: f32,
    /// Standard error of the CPU mean, per XYZ component.
    pub cpu_standard_error: Vec3,
    /// Standard error of the GPU mean, per XYZ component.
    pub gpu_standard_error: Vec3,
    /// Aggregate (pooled over every pixel*sample tuple) CPU-vs-GPU z-score per XYZ
    /// component.
    pub cpu_gpu_z: [f64; 3],
    /// Total cpu samples.
    pub total_cpu_samples: usize,
    /// Total gpu samples.
    pub total_gpu_samples: usize,
    /// Host-only decomposition of existing GPU readback for HDR furnaces. The residual
    /// estimates effective HG-scatter NEE plus CPU/GPU integration roundoff; surface
    /// NEE remains in the reconstructed spectral term.
    pub gpu_components: Option<super::FurnaceComponents>,
}

/// The relative-error-vs-analytic-target tolerance of the polished furnace anchor,
/// [`run_furnace`].
///
/// Measured by `furnace_measurement` (four sample ranges, 614,400 samples per side and run):
/// the bounce cap of 12 drops paths still inside the gem with their energy, so both sides
/// read 1.1 percent low; at cap 256 both agree with the target within a standard error of
/// 0.01 percent. The budget is that truncation loss plus four standard deviations of the
/// noise, rounded up to a multiple of 0.005. A branch mis-weighted by a few percent fails it.
pub(super) const FURNACE_CONVERGENCE_TOLERANCE: f32 = 0.015;
/// Aggregate z-score gate: with tens of thousands of pooled samples per side, a
/// genuine porting bug moves this by many standard errors; `4.0` leaves headroom above
/// the `~3` a single unlucky draw could plausibly produce.
const FURNACE_Z_GATE: f64 = 4.0;

/// The relative-error-vs-analytic-target tolerance for [`run_furnace_frosted_girdle`]
/// and [`run_furnace_nee_equality_frosted`].
///
/// Measured like `FURNACE_CONVERGENCE_TOLERANCE`: the cap-12 bias is -0.0109 on the CPU and
/// -0.0112 to -0.0113 on the GPU, with and without NEE, the noise up to 0.0013, and at cap 256
/// both sides meet the target within a few standard errors. The budget is the cap-12 bias plus
/// four standard deviations of the noise, rounded up to a multiple of 0.005 (0.020).
///
/// The budget must stay this tight: `FURNACE_Z_GATE` compares CPU with GPU only, so it
/// cannot see an energy bias that both sides share against the analytic target.
pub(super) const FROSTED_FURNACE_CONVERGENCE_TOLERANCE: f32 = 0.020;

/// The relative-error-vs-analytic-target tolerance for [`run_furnace_scattering`] and
/// [`run_furnace_nee_equality_scattering`].
///
/// Measured by `furnace_measurement`, like `FURNACE_CONVERGENCE_TOLERANCE`: at
/// `SCATTERING_FURNACE_MAX_BOUNCES` the truncation loss is below 0.01 percent on both
/// sides, with and without NEE, and the CPU noise is 0.06 percent. The budget is four
/// standard deviations, rounded up to a multiple of 0.005. The noise exceeds the polished furnace's
/// because the scattering estimator has heavier tails; the budget is not widened for it.
pub(super) const SCATTERING_FURNACE_CONVERGENCE_TOLERANCE: f32 = 0.005;

/// The relative-error-vs-analytic-target tolerance for [`run_furnace_edge_rounding`].
///
/// Measured by `furnace_measurement`, like `FURNACE_CONVERGENCE_TOLERANCE`: the cap-12
/// truncation loss is 0.9 percent on both sides, the noise 0.02 percent, and at cap 256 both
/// sides meet the target within a standard error. The loss plus four standard deviations
/// rounds up to a multiple of 0.005, 0.010; the budget is 0.015, the polished anchor's value, for margin.
pub(super) const EDGE_ROUNDING_FURNACE_CONVERGENCE_TOLERANCE: f32 = 0.015;

/// Bounce budget of the furnace anchors other than the lossless-scattering ones.
///
/// Sized against the truncation in `SCATTERING_FURNACE_MAX_BOUNCES`. Separate from
/// `optics::raytracer::DEFAULT_MAX_BOUNCES`: the two are not tied.
pub(super) const FURNACE_DEFAULT_MAX_BOUNCES: u32 = 12;

/// Bounce budget of the lossless-scattering furnace anchors.
///
/// [`run_furnace_scattering`] and [`run_furnace_nee_equality_scattering`] trace
/// `furnace_material().with_scattering(1.2, 0.4)`: `sigma_a == 0.0`, so nothing along a path
/// is absorbed, only redirected. A path stops only at a direct escape or at the bounce cap,
/// so the cap truncates the estimator: at the default cap of 12 about 4 percent of the energy
/// is still inside the stone.
///
/// How much the cap drops depends on the estimator. With next-event estimation a scatter
/// event collects the light of its next step at once, so less is left when the cap ends the
/// path. The CPU side of every anchor traces against the uniform HDR map, which has a
/// light-sampling technique, so it always runs with NEE. The GPU side runs without it in
/// [`run_furnace_scattering`] (the analytic uniform mode has no light sampling) and with it in
/// [`run_furnace_nee_equality_scattering`].
///
/// Measured by `furnace_measurement` (`sigma_s=1.2, g=0.4`, four runs of 614,400
/// samples per side), as the signed relative error against the target:
///
/// | `max_bounces` | CPU (with NEE) | GPU without NEE | GPU with NEE |
/// | --- | --- | --- | --- |
/// | 12 (`FURNACE_DEFAULT_MAX_BOUNCES`) | -0.0401 | -0.0451 | -0.0403 |
/// | 48 (this constant) | +0.0001 | -0.0000 | +0.0001 |
///
/// So the half percent between the two sides of [`run_furnace_scattering`] at cap 12 is the
/// different truncation of two estimators, not a difference in how the engines count a
/// bounce. `run_furnace_scattering_same_estimator_at_the_default_cap` pins that: with NEE
/// on both sides at cap 12 the two means agree within
/// `SCATTERING_FURNACE_CONVERGENCE_TOLERANCE`. 48 (4x the default) leaves the truncation
/// below 0.01 percent for either estimator, so the anchors compare converged means.
pub(super) const SCATTERING_FURNACE_MAX_BOUNCES: u32 = 48;

/// Runs the polished furnace anchor: CPU and GPU means against the analytic target.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_furnace(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<FurnaceResult> {
    run_furnace_for(ctx, &furnace_material(), &[], FURNACE_DEFAULT_MAX_BOUNCES)
}

/// Same energy-conservation furnace anchor as [`run_furnace`], but with the girdle
/// band bruted.
///
/// GPU mirror of `tests/raytracer_tests/material_equivalence_finish.rs`'s
/// `frosted_girdle_white_furnace_energy_conservation_still_holds`. The frosted split in
/// `apply_frosted_bounce` (`r_unpol` and `1 - r_unpol`) carries the same energy as the
/// polished Fresnel formula, only redirected diffusely, so this checks the GPU energy
/// against the analytic target.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_furnace_frosted_girdle(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<FurnaceResult> {
    let num_planes = round_brilliant_planes().len();
    run_furnace_for(
        ctx,
        &furnace_material(),
        &bruted_girdle_finishes(num_planes),
        FURNACE_DEFAULT_MAX_BOUNCES,
    )
}

/// Same furnace anchor as [`run_furnace`], but with a lossless scattering medium
/// (`sigma_a == 0`, `sigma_s > 0` via [`furnace_material`]).
///
/// GPU mirror of the CPU test `lossless_scattering_white_furnace_energy_conservation_holds`
/// (`tests/raytracer_tests/white_furnace_stone_anchors.rs`):
/// scattering redirects energy via the free-path sampler's albedo and unity-survival
/// identities (`maybe_scatter_or_extinguish`), but must never create or destroy it, on
/// either engine.
///
/// Uses `SCATTERING_FURNACE_MAX_BOUNCES`, not `FURNACE_DEFAULT_MAX_BOUNCES`: a lossless
/// medium needs the wider bounce budget to converge within `FURNACE_Z_GATE` on either engine.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_furnace_scattering(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<FurnaceResult> {
    let material = furnace_material().with_scattering(1.2, 0.4);
    run_furnace_for(ctx, &material, &[], SCATTERING_FURNACE_MAX_BOUNCES)
}

/// Same furnace anchor as [`run_furnace`], but with a nonzero `edge_rounding_radius`.
///
/// GPU mirror of `edge_rounding_white_furnace_energy_conservation_holds` in
/// `tests/raytracer_tests/white_furnace_stone_anchors.rs`. Edge rounding only perturbs the
/// shading normal fed into the energy-conserving Fresnel reflect/transmit split, so it must not create or destroy energy.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_furnace_edge_rounding(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<FurnaceResult> {
    let material = furnace_material().with_edge_rounding(0.03);
    run_furnace_for(ctx, &material, &[], FURNACE_DEFAULT_MAX_BOUNCES)
}

/// Same furnace anchor as [`run_furnace_scattering`] with NEE explicitly enabled.
///
/// Dispatched on the GPU (`env_mode = HDR_MAP`) against a uniform HDR environment map. It
/// checks that next-event estimation with balance-heuristic MIS preserves energy on
/// scattering media.
///
/// Uses `SCATTERING_FURNACE_MAX_BOUNCES`: NEE adds a direct-light estimate beside the
/// phase-sampled continuation and does not change how many bounces the continuation needs.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_furnace_nee_equality_scattering(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<FurnaceResult> {
    let material = furnace_material().with_scattering(1.2, 0.4);
    run_furnace_for_env(ctx, &material, &[], true, SCATTERING_FURNACE_MAX_BOUNCES)
}

/// The lossless-scattering furnace at the default bounce cap, with NEE on both sides.
///
/// The CPU side always runs NEE (its uniform HDR map has a light-sampling technique); here the
/// GPU side runs it too (`env_mode = HDR_MAP`), so both estimators truncate alike at cap 12 and
/// their means must agree even though both read about 4 percent low against the analytic
/// target. Judge it with [`FurnaceResult::passed_same_estimator`], not against the target.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_furnace_scattering_same_estimator_at_the_default_cap(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<FurnaceResult> {
    let material = furnace_material().with_scattering(1.2, 0.4);
    run_furnace_for_env(ctx, &material, &[], true, FURNACE_DEFAULT_MAX_BOUNCES)
}

/// Same furnace anchor as [`run_furnace_frosted_girdle`] with NEE explicitly enabled.
///
/// Dispatched on the GPU (`env_mode = HDR_MAP`) against a uniform HDR environment map. It
/// checks that next-event estimation with balance-heuristic MIS preserves energy on
/// frosted-facet boundaries.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_furnace_nee_equality_frosted(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<FurnaceResult> {
    let num_planes = round_brilliant_planes().len();
    run_furnace_for_env(
        ctx,
        &furnace_material(),
        &bruted_girdle_finishes(num_planes),
        true,
        FURNACE_DEFAULT_MAX_BOUNCES,
    )
}

fn run_furnace_for(
    ctx: &crate::renderer::gpu::GpuContext,
    material: &GemMaterial,
    facet_finishes: &[FacetFinish],
    max_bounces: u32,
) -> SelfCheck<FurnaceResult> {
    run_furnace_for_env(ctx, material, facet_finishes, false, max_bounces)
}

fn run_furnace_for_env(
    ctx: &crate::renderer::gpu::GpuContext,
    material: &GemMaterial,
    facet_finishes: &[FacetFinish],
    use_hdr_nee: bool,
    max_bounces: u32,
) -> SelfCheck<FurnaceResult> {
    run_furnace_for_run(ctx, material, facet_finishes, use_hdr_nee, max_bounces, 0)
}

/// One furnace run over the independent sample range `run`: per pixel, the CPU side
/// traces the 600 samples starting at `1200 * run` and the GPU side the 600 after them,
/// so runs with different indices share no sample. The anchors themselves are run 0.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub(super) fn run_furnace_for_run(
    ctx: &crate::renderer::gpu::GpuContext,
    material: &GemMaterial,
    facet_finishes: &[FacetFinish],
    use_hdr_nee: bool,
    max_bounces: u32,
    run: u32,
) -> SelfCheck<FurnaceResult> {
    let mut pipelines = TransportPipelines::new(ctx);
    let camera = test_camera();
    let (width, height) = (32u32, 32u32);
    let planes = round_brilliant_planes();
    let gpu_material = GpuGemMaterial::encode(material);
    let gpu_finishes = encode_facet_finishes(facet_finishes, planes.len());
    let l0 = 2.5f32;
    let cpu_samples_per_pixel = 600u32;
    let gpu_samples_per_pixel = 600u32;
    let cpu_sample_offset = run * (cpu_samples_per_pixel + gpu_samples_per_pixel);
    let gpu_sample_offset = cpu_sample_offset + cpu_samples_per_pixel;

    let env_map = EnvironmentMap::uniform(4, 4, [l0, l0, l0]);
    let environment = EnvironmentSource::hdr(&env_map);
    let scene = CpuScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes,
        material,
        max_bounces,
    };
    let cpu_flat = cpu_samples(
        width,
        height,
        cpu_samples_per_pixel,
        cpu_sample_offset,
        |pixel, sample| cpu_sample_xyz(&scene, pixel, sample, environment),
    );

    let camera_params = camera_params_for(&camera, width, height, gpu_samples_per_pixel);
    let mode = if use_hdr_nee {
        transport_env_mode::HDR_MAP
    } else {
        transport_env_mode::UNIFORM_FURNACE
    };
    let params = GpuTransportParams::new(
        width * height,
        max_bounces,
        gpu_sample_offset,
        mode,
        l0,
        crate::renderer::buffers::StudioLight::new(6500.0, 1.0, 1.0, 0.0, 0.0),
        [1.0, 1.0, 1.0],
    );
    let total_gpu = (width * height * gpu_samples_per_pixel) as usize;
    let gpu_dispatch = if use_hdr_nee {
        let gpu_hdr = crate::renderer::env_map_gpu::HdrEnvGpuData::upload(&ctx.device, &env_map)?;
        dispatch_transport_for_class(
            &mut pipelines,
            &camera_params,
            &params,
            MaterialForDispatch {
                encoded: &gpu_material,
                class: crate::renderer::gpu::frame::material_class::GENERIC,
            },
            SceneBuffersForDispatch {
                planes: &planes,
                facet_finishes: &gpu_finishes,
                hdr_env: Some(&gpu_hdr),
                tray_shadow: None,
                tray_mirror: None,
            },
            total_gpu,
        )?
    } else {
        dispatch_transport(
            &mut pipelines,
            &camera_params,
            &params,
            &gpu_material,
            &planes,
            &gpu_finishes,
            total_gpu,
        )?
    };

    let mut result = summarise(&cpu_flat, &gpu_dispatch.xyz, l0)?;
    if use_hdr_nee {
        result.gpu_components = Some(super::furnace_components::decompose(
            &gpu_dispatch,
            total_gpu,
            gpu_samples_per_pixel,
            gpu_sample_offset,
            0,
        ));
    }
    Ok(result)
}

/// The figures of one furnace run: means, relative errors, standard errors and the
/// CPU-vs-GPU z-scores of `cpu_flat` (one XYZ per sample) and `gpu_xyz` (three floats
/// per sample) against the analytic target of radiance `l0`.
fn summarise(cpu_flat: &[Vec3], gpu_xyz: &[f32], l0: f32) -> SelfCheck<FurnaceResult> {
    use crate::renderer::gpu::self_check_error::SelfCheckError;
    let (gpu_samples, remainder) = gpu_xyz.as_chunks::<3>();
    if cpu_flat.len() < 2 || gpu_samples.len() < 2 || !remainder.is_empty() || !l0.is_finite() {
        return Err(SelfCheckError::new(
            "estimator furnace: malformed or insufficient sample populations",
        ));
    }
    for (sample, xyz) in cpu_flat.iter().enumerate() {
        if let Some(component) = xyz.to_array().iter().position(|v| !v.is_finite()) {
            return Err(SelfCheckError::new(format!(
                "estimator furnace: CPU sample {sample}, component {component} is non-finite"
            )));
        }
    }
    if let Some(index) = gpu_xyz.iter().position(|v| !v.is_finite()) {
        return Err(SelfCheckError::new(format!(
            "estimator furnace: GPU sample {}, component {} is non-finite",
            index / 3,
            index % 3
        )));
    }
    let mut cpu_acc = WelfordXyz::default();
    for v in cpu_flat {
        cpu_acc.update(*v);
    }
    let mut gpu_acc = WelfordXyz::default();
    for chunk in gpu_samples {
        gpu_acc.update(Vec3::new(chunk[0], chunk[1], chunk[2]));
    }

    let target = analytic_furnace_target(l0);
    let cpu_mean = cpu_acc.mean();
    let gpu_mean = gpu_acc.mean();

    Ok(FurnaceResult {
        analytic_target: target,
        cpu_mean,
        gpu_mean,
        cpu_relative_error: componentwise_relative_error(cpu_mean, target),
        gpu_relative_error: componentwise_relative_error(gpu_mean, target),
        cpu_standard_error: standard_error(&cpu_acc),
        gpu_standard_error: standard_error(&gpu_acc),
        cpu_gpu_z: [
            z_score(&cpu_acc.x, &gpu_acc.x),
            z_score(&cpu_acc.y, &gpu_acc.y),
            z_score(&cpu_acc.z, &gpu_acc.z),
        ],
        total_cpu_samples: cpu_flat.len(),
        total_gpu_samples: gpu_samples.len(),
        gpu_components: None,
    })
}

/// Standard error of the mean of `acc`, per component.
///
/// f32 is the estimator's comparison precision; a standard error is in the normal float range.
fn standard_error(acc: &WelfordXyz) -> Vec3 {
    Vec3::new(
        crate::cast::f64_to_f32(acc.x.standard_error_sq().sqrt()),
        crate::cast::f64_to_f32(acc.y.standard_error_sq().sqrt()),
        crate::cast::f64_to_f32(acc.z.standard_error_sq().sqrt()),
    )
}

impl FurnaceResult {
    /// Whether every compared value stayed within its budget, at the polished anchor's relative
    /// error tolerance (`FURNACE_CONVERGENCE_TOLERANCE`).
    ///
    /// A result does not know which anchor produced it: for the lossless-scattering anchors,
    /// whose budget is `SCATTERING_FURNACE_CONVERGENCE_TOLERANCE` (a third of this one), use
    /// [`Self::passed_scattering`], or [`Self::passed_with_tolerance`] with the anchor's own
    /// budget.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.passed_with_tolerance(FURNACE_CONVERGENCE_TOLERANCE)
    }

    /// Like [`Self::passed`], against an explicit relative-error tolerance, such as one of
    /// the per-anchor budgets above. The CPU-vs-GPU z-score gate is unaffected: it is always
    /// `FURNACE_Z_GATE`.
    #[must_use]
    pub fn passed_with_tolerance(&self, relative_error_tolerance: f32) -> bool {
        self.valid_observations()
            && relative_error_tolerance.is_finite()
            && relative_error_tolerance >= 0.0
            && self.cpu_relative_error <= relative_error_tolerance
            && self.gpu_relative_error <= relative_error_tolerance
    }

    /// The check for a run whose two sides use the same estimator at a truncating bounce cap
    /// ([`run_furnace_scattering_same_estimator_at_the_default_cap`]): the CPU-vs-GPU z-score
    /// gate holds and the two means differ by at most
    /// `SCATTERING_FURNACE_CONVERGENCE_TOLERANCE` of the target. The means are not compared with
    /// the analytic target: the cap drops energy on both sides alike.
    #[must_use]
    pub fn passed_same_estimator(&self) -> bool {
        if !self.valid_observations() {
            return false;
        }
        let relative = (self.gpu_mean - self.cpu_mean).abs()
            / self.analytic_target.abs().max(Vec3::splat(1e-6));
        relative.is_finite() && relative.max_element() <= SCATTERING_FURNACE_CONVERGENCE_TOLERANCE
    }

    fn valid_observations(&self) -> bool {
        self.total_cpu_samples >= 2
            && self.total_gpu_samples >= 2
            && [
                self.gpu_mean,
                self.cpu_mean,
                self.analytic_target,
                self.cpu_standard_error,
                self.gpu_standard_error,
            ]
            .iter()
            .all(|xyz| xyz.is_finite())
            && self.cpu_relative_error.is_finite()
            && self.gpu_relative_error.is_finite()
            && self.cpu_relative_error >= 0.0
            && self.gpu_relative_error >= 0.0
            && self.cpu_gpu_z.iter().all(|z| z.abs() <= FURNACE_Z_GATE)
            && self
                .gpu_components
                .as_ref()
                .is_none_or(super::FurnaceComponents::valid)
    }

    /// [`Self::passed_with_tolerance`] against `FROSTED_FURNACE_CONVERGENCE_TOLERANCE`,
    /// the check for [`run_furnace_frosted_girdle`]'s result.
    #[must_use]
    pub fn passed_frosted_girdle(&self) -> bool {
        self.passed_with_tolerance(FROSTED_FURNACE_CONVERGENCE_TOLERANCE)
    }

    /// [`Self::passed_with_tolerance`] against `SCATTERING_FURNACE_CONVERGENCE_TOLERANCE`,
    /// the check for [`run_furnace_scattering`]'s result.
    #[must_use]
    pub fn passed_scattering(&self) -> bool {
        self.passed_with_tolerance(SCATTERING_FURNACE_CONVERGENCE_TOLERANCE)
    }

    /// [`Self::passed_with_tolerance`] against
    /// `EDGE_ROUNDING_FURNACE_CONVERGENCE_TOLERANCE`, the check for
    /// [`run_furnace_edge_rounding`]'s result.
    #[must_use]
    pub fn passed_edge_rounding(&self) -> bool {
        self.passed_with_tolerance(EDGE_ROUNDING_FURNACE_CONVERGENCE_TOLERANCE)
    }
}

/// Analytic furnace target: `EnvironmentMap::uniform(_, _, [l0,l0,l0])`'s spectral
/// reconstruction (`rgb_to_spectral_radiance`), integrated against the CIE 1931 CMF
/// over 380..=780nm at 1nm steps (same quadrature convention as
/// `compute_illuminant_white_balance`). With environment radiance independent of
/// direction, every unbiased path has expectation exactly this value regardless of
/// pixel or bounce count -- see this module's doc comment.
fn analytic_furnace_target(l0: f32) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for step in 0..=(780 - 380) {
        let lambda = 380.0f32 + step as f32;
        let spec = rgb_to_spectral_radiance([l0, l0, l0], lambda);
        sum += Vec3::from_array(cie_1931_cmf(lambda)) * spec;
    }
    sum / crate::color::cie1931::CIE_1931_Y_INTEGRAL_5NM
}

fn componentwise_relative_error(value: Vec3, target: Vec3) -> f32 {
    if !value.is_finite() || !target.is_finite() {
        return f32::INFINITY;
    }
    let relative = (value - target).abs() / target.abs().max(Vec3::splat(1e-6));
    if relative.is_finite() {
        relative.max_element()
    } else {
        f32::INFINITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_furnace_samples_and_each_result_channel_are_required() {
        let target = analytic_furnace_target(2.5);
        let mut good = summarise(&[target; 2], &target.to_array().repeat(2), 2.5).unwrap();
        assert!(good.passed() && good.passed_same_estimator());
        for component in 0..3 {
            let mut bad = target;
            bad[component] = f32::NAN;
            let error = summarise(&[bad; 2], &bad.to_array().repeat(2), 2.5).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("component {component}"))
            );
            assert!(summarise(&[target; 2], &bad.to_array().repeat(2), 2.5).is_err());
            good.gpu_mean = bad;
            assert!(!good.passed() && !good.passed_same_estimator());
        }
    }

    #[test]
    fn malformed_components_refuse_an_otherwise_perfect_anchor() {
        let target = analytic_furnace_target(2.5);
        let mut result = summarise(&[target; 2], &target.to_array().repeat(2), 2.5).unwrap();
        assert!(result.passed());
        let empty = super::super::TransportDispatch {
            xyz: Vec::new(),
            radiance: Vec::new(),
            lambdas: Vec::new(),
            path_pdf: Vec::new(),
            compat: Vec::new(),
            submitted: Vec::new(),
        };
        result.gpu_components = Some(super::super::furnace_components::decompose(
            &empty, 2, 1, 0, 0,
        ));
        assert!(!result.passed());
        assert!(!result.passed_scattering());
    }

    /// `passed()` is the polished anchor's budget, three times the scattering anchors', as the
    /// docs say: a result 1 percent off the target passes `passed()` and fails
    /// `passed_scattering()`, so the lossless-scattering anchors must use their own rule.
    #[test]
    fn the_default_pass_rule_is_three_times_looser_than_the_scattering_budget() {
        let target = analytic_furnace_target(2.5);
        let mut result = summarise(&[target; 2], &target.to_array().repeat(2), 2.5).unwrap();
        result.cpu_relative_error = 0.01;
        result.gpu_relative_error = 0.01;
        assert!(result.passed());
        assert!(!result.passed_scattering());
        let triple_scattering_tolerance = 3.0 * SCATTERING_FURNACE_CONVERGENCE_TOLERANCE;
        assert!((FURNACE_CONVERGENCE_TOLERANCE - triple_scattering_tolerance).abs() < 1e-6);
    }

    /// The same-estimator rule compares the two means with each other, not with the
    /// target: both 4 percent low and equal passes; means 1 percent apart fail; a z-score beyond
    /// the gate fails.
    #[test]
    fn the_same_estimator_rule_compares_the_two_means_with_each_other() {
        let target = analytic_furnace_target(2.5);
        let low = target * 0.96;
        let mut result = summarise(&[low; 2], &low.to_array().repeat(2), 2.5).unwrap();
        assert!(result.passed_same_estimator());
        assert!(!result.passed_scattering(), "4 percent below the target");
        result.gpu_mean = low * 1.01;
        assert!(!result.passed_same_estimator());
        result.gpu_mean = low;
        result.cpu_gpu_z = [FURNACE_Z_GATE + 1.0, 0.0, 0.0];
        assert!(!result.passed_same_estimator());
    }

    /// With NEE on both sides at cap 12 the CPU and GPU estimators truncate alike, so their
    /// means agree within the scattering budget (the earlier check set CPU with NEE against GPU
    /// without it and read the half percent between them as an engine difference).
    #[test]
    fn the_cap_12_scattering_furnace_agrees_between_cpu_and_gpu_with_nee_on_both() {
        let Some(ctx) = crate::renderer::gpu::merge_tests::context_or_skip(
            "the_cap_12_scattering_furnace_agrees_between_cpu_and_gpu_with_nee_on_both",
        ) else {
            return;
        };
        let result = run_furnace_scattering_same_estimator_at_the_default_cap(&ctx)
            .expect("the cap-12 scattering furnace ran");
        ctx.check_no_failure("the cap-12 scattering furnace")
            .expect("the cap-12 scattering furnace recorded no GPU failure");
        assert!(
            result.passed_same_estimator(),
            "cpu mean {:?}, gpu mean {:?}, z {:?}",
            result.cpu_mean,
            result.gpu_mean,
            result.cpu_gpu_z
        );
    }
}
