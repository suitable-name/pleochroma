//! Spectral-space debug comparison, so that a CMF bug cannot masquerade as a transport bug.
//!
//! See [`run_spectral_debug`] for what this does and does not verify.

use crate::{
    optics::raytracer::{
        EnvironmentSource, LightingPreset, apply_von_kries_white_balance,
        environment::environment_white_balance, illuminant_temperature_k,
        integrate_channels_to_xyz_families,
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, transport_env_mode},
        gpu::{environment_check::build_hdr_test_map, frame, self_check_error::SelfCheck},
    },
};
use glam::Vec3;

use super::{
    CpuScene, MaterialForDispatch, SceneBuffersForDispatch, TransportDispatch, TransportPipelines,
    all_polished_finishes, camera_params_for, cpu_sample_xyz, cpu_samples, dispatch_transport,
    dispatch_transport_for_class, round_brilliant_planes, test_camera, tier3_material,
};

/// Outcome of the spectral debug check.
#[derive(Debug, Clone)]
pub struct SpectralDebugResult {
    /// Total number of cases run.
    pub total_cases: usize,
    /// Largest ULP distance among all comparisons, over budget or not. The comparison
    /// re-integrates the GPU's per-channel `(radiance, lambdas, path_pdf)` debug output on the
    /// CPU and is checked against the GPU's own `out_xyz`.
    pub max_self_consistency_ulp: u32,
    /// Number of comparisons that exceeded the budget, plus the tuples whose recombined or
    /// GPU XYZ is not finite.
    pub over_budget_count: usize,
    /// Number of tuples whose GPU XYZ is not all zero.
    pub non_zero_tuples: usize,
    /// Number of the same tuples whose CPU XYZ (the CPU tracer on the same pixels, samples,
    /// camera, stone, material and environment) is not all zero: what `non_zero_tuples` must
    /// match within five standard deviations.
    pub cpu_non_zero_tuples: usize,
}

const SPECTRAL_DEBUG_ULP_BUDGET: u32 = 64;
const SPECTRAL_DEBUG_ABS_FLOOR: f32 = 1e-5;

/// Share of the tuples, as a divisor, that must carry light: an all-zero dispatch recombines to
/// zero against zero, so it would pass the budget on its own. A backstop; the derived gate is
/// the CPU count ([`SpectralDebugResult::cpu_non_zero_tuples`]).
const MIN_NON_ZERO_DIVISOR: usize = 10;

/// The dispatch shape of both halves of [`run_spectral_debug`]: pixels across, pixels down and
/// samples per pixel.
const DEBUG_SHAPE: (u32, u32, u32) = (16, 16, 8);

/// The bounce limit of both halves of [`run_spectral_debug`].
const DEBUG_MAX_BOUNCES: u32 = 10;

/// The number of (pixel, sample) tuples of the shape [`DEBUG_SHAPE`] whose CPU XYZ is not all
/// zero, for the stone and material of the debug dispatches under `environment`.
fn cpu_non_zero_tuples(environment: EnvironmentSource<'_>) -> usize {
    let (width, height, samples) = DEBUG_SHAPE;
    let camera = test_camera();
    let planes = round_brilliant_planes();
    let material = tier3_material();
    let scene = CpuScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: DEBUG_MAX_BOUNCES,
    };
    cpu_samples(width, height, samples, 0, |pixel, sample| {
        cpu_sample_xyz(&scene, pixel, sample, environment)
    })
    .iter()
    .filter(|xyz| **xyz != Vec3::ZERO)
    .count()
}

/// CPU tuples carrying light for the studio half of [`run_spectral_debug`] (the Daylight rig
/// with the same exposure and light pose as its GPU parameters).
fn cpu_non_zero_tuples_studio() -> usize {
    cpu_non_zero_tuples(LightingPreset::Daylight.studio(1.0, 0.0, 0.0))
}

/// CPU tuples carrying light for the HDR half of [`run_spectral_debug`] (the map of
/// `environment_check::build_hdr_test_map`).
fn cpu_non_zero_tuples_hdr() -> usize {
    let map = build_hdr_test_map();
    cpu_non_zero_tuples(EnvironmentSource::hdr(&map))
}

/// What the comparison loops accumulate.
#[derive(Default)]
struct Tally {
    max_ulp: u32,
    over_budget: usize,
    non_zero_tuples: usize,
}

/// Isolates the integration step from everything upstream, using the GPU's own per-channel
/// debug output (no reimplementation of the bounce loop).
///
/// # Scope
///
/// The CPU tracer has no hook for its internal per-channel `radiance`/`lambdas`/`path_pdf`,
/// so there is no independent CPU per-channel reference. What this does check: the GPU's
/// pre-integration `(radiance, lambdas, path_pdf)`, re-integrated on the CPU through
/// `integrate_channels_to_xyz_families`, must match the GPU's own `out_xyz`. Agreement means
/// any CPU/GPU divergence lies in the transport upstream; disagreement means the integration
/// step is ported wrongly. The per-channel radiance values are not verified here; they are
/// covered only indirectly, by the furnace anchor and Tier 3's final-XYZ comparison.
///
/// Runs twice: against `EnvironmentSource::Studio` (white balance applied, `env_mode ==
/// STUDIO_RIG`) and against `EnvironmentSource::HdrMap` (no white balance on either side,
/// `env_mode == HDR_MAP`), using `environment_check::build_hdr_test_map`. Both runs are pooled
/// into one [`SpectralDebugResult`], since the same integration step is isolated either way.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_spectral_debug(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<SpectralDebugResult> {
    let mut tally = Tally::default();
    let mut total_cases = 0usize;

    let mut pipelines = TransportPipelines::new(ctx);

    let studio_total = run_spectral_debug_studio_case(&mut pipelines, &mut tally)?;
    total_cases += studio_total;
    let hdr_total = run_spectral_debug_hdr_case(&mut pipelines, &mut tally)?;
    total_cases += hdr_total;

    Ok(SpectralDebugResult {
        total_cases,
        max_self_consistency_ulp: tally.max_ulp,
        over_budget_count: tally.over_budget,
        non_zero_tuples: tally.non_zero_tuples,
        cpu_non_zero_tuples: cpu_non_zero_tuples_studio() + cpu_non_zero_tuples_hdr(),
    })
}

/// The `EnvironmentSource::Studio` half of [`run_spectral_debug`] -- white balance
/// applied on both the GPU kernel and the CPU recombination, `env_mode ==
/// STUDIO_RIG`. Returns the number of (pixel, sample) tuples it dispatched, folding its
/// own comparisons into `tally`.
///
/// # Errors
///
/// The failure of the dispatch or of a readback, naming the check.
fn run_spectral_debug_studio_case(
    pipelines: &mut TransportPipelines<'_>,
    tally: &mut Tally,
) -> SelfCheck<usize> {
    let camera = test_camera();
    let (width, height, samples) = DEBUG_SHAPE;
    let planes = round_brilliant_planes();
    let material = tier3_material();
    let gpu_material = GpuGemMaterial::encode(&material);
    let preset = LightingPreset::Daylight;
    let temp_k = illuminant_temperature_k(preset);
    // The production scale (identity for the D65 Daylight rig), exactly as the frame
    // path derives it from the studio environment.
    let wb = environment_white_balance(preset.studio(1.0, 0.0, 0.0));
    let camera_params = camera_params_for(&camera, width, height, samples);
    let params = GpuTransportParams::new(
        width * height,
        DEBUG_MAX_BOUNCES,
        0,
        transport_env_mode::STUDIO_RIG,
        0.0,
        crate::renderer::buffers::StudioLight::new(
            temp_k,
            preset.params().spot_mult,
            1.0,
            0.0,
            0.0,
        ),
        wb.to_array(),
    )
    // The CPU count above uses `preset.studio(..)`, which routes through uses_d65() / model() /
    // the tent; the GPU dispatch must see literally the same environment, as in image_comparison.
    .with_studio_use_d65(preset.uses_d65())
    .with_studio_model(preset.model().gpu_id())
    .with_tent(preset.params().tent);
    let total = (width * height * samples) as usize;
    let finishes = all_polished_finishes(planes.len());
    let dispatch = dispatch_transport(
        pipelines,
        &camera_params,
        &params,
        &gpu_material,
        &planes,
        &finishes,
        total,
    )?;
    accumulate_spectral_debug_case(&dispatch, total, Some(wb), tally);
    Ok(total)
}

/// The `EnvironmentSource::HdrMap` half of [`run_spectral_debug`] -- NO
/// white balance on either side (`env_mode == HDR_MAP` skips it in the kernel the same
/// way `trace_spectral_ray_inner`'s `EnvironmentSource::HdrMap { .. } => xyz` no-op does on
/// the CPU), so the recombination below applies none either. Otherwise identical in
/// shape to [`run_spectral_debug_studio_case`]; see that function's doc comment.
///
/// # Errors
///
/// The failure of the dispatch or of a readback, naming the check.
fn run_spectral_debug_hdr_case(
    pipelines: &mut TransportPipelines<'_>,
    tally: &mut Tally,
) -> SelfCheck<usize> {
    let ctx = pipelines.ctx();
    let camera = test_camera();
    let (width, height, samples) = DEBUG_SHAPE;
    let planes = round_brilliant_planes();
    let material = tier3_material();
    let gpu_material = GpuGemMaterial::encode(&material);
    let camera_params = camera_params_for(&camera, width, height, samples);
    // The `Studio`-only fields (`studio_*`, `white_balance`) are never read once
    // `env_mode == HDR_MAP`, so they are placeholders, as in the other HDR map dispatches.
    let params = GpuTransportParams::new(
        width * height,
        DEBUG_MAX_BOUNCES,
        0,
        transport_env_mode::HDR_MAP,
        0.0,
        crate::renderer::buffers::StudioLight::new(0.0, 1.0, 1.0, 0.0, 0.0),
        Vec3::ONE.to_array(),
    );
    let total = (width * height * samples) as usize;
    let finishes = all_polished_finishes(planes.len());
    let map = build_hdr_test_map();
    let hdr_env = crate::renderer::env_map_gpu::HdrEnvGpuData::upload(&ctx.device, &map)?;
    let dispatch = dispatch_transport_for_class(
        pipelines,
        &camera_params,
        &params,
        MaterialForDispatch {
            encoded: &gpu_material,
            class: frame::material_class::GENERIC,
        },
        SceneBuffersForDispatch {
            planes: &planes,
            facet_finishes: &finishes,
            hdr_env: Some(&hdr_env),
            tray_shadow: None,
            tray_mirror: None,
        },
        total,
    )?;
    accumulate_spectral_debug_case(&dispatch, total, None, tally);
    Ok(total)
}

/// Shared per-(pixel, sample) comparison loop for both [`run_spectral_debug_studio_case`]
/// and [`run_spectral_debug_hdr_case`] -- recombines the GPU's own pre-integration debug
/// output through the real CPU integration (plus white balance, when `wb` is `Some`) and
/// records each channel's ULP distance against the GPU's own `out_xyz`.
fn accumulate_spectral_debug_case(
    dispatch: &TransportDispatch,
    total: usize,
    wb: Option<Vec3>,
    tally: &mut Tally,
) {
    for idx in 0..total {
        let mut radiance = [0.0f32; 8];
        let mut lambdas = [0.0f32; 8];
        let mut path_pdf = [0.0f32; 8];
        let mut compat = [0u8; 8];
        radiance.copy_from_slice(&dispatch.radiance[idx * 8..idx * 8 + 8]);
        lambdas.copy_from_slice(&dispatch.lambdas[idx * 8..idx * 8 + 8]);
        path_pdf.copy_from_slice(&dispatch.path_pdf[idx * 8..idx * 8 + 8]);
        let mut compat_fits = true;
        for (c, &raw) in compat
            .iter_mut()
            .zip(&dispatch.compat[idx * 8..idx * 8 + 8])
        {
            // The kernel's compat flags are small bit sets; a wider word is a GPU fault, which
            // fails the check instead of panicking the harness.
            if let Ok(flag) = u8::try_from(raw) {
                *c = flag;
            } else {
                compat_fits = false;
                break;
            }
        }
        if !compat_fits {
            tally.over_budget += 1;
            continue;
        }

        // `wb` is the kernel's white balance, applied as a Bradford (von Kries) transform so
        // the recombination matches `out_xyz`; the `HdrMap` case passes `None`, as the kernel
        // skips it there.
        //
        // The kernel integrates with `integrate_channels_to_xyz_families` (per-channel family
        // weights), so the recombination uses it too. `dispatch.compat` is the kernel's own
        // `compat[]` mask. The clamp mirrors `trace_spectral_ray_inner`: a narrow sample whose
        // Bradford round trip dips below zero would otherwise compare `-4.9e-4` against `0`.
        let integrated =
            integrate_channels_to_xyz_families(&radiance, &lambdas, &path_pdf, 0, compat);
        let unclamped = wb.map_or(integrated, |wb| {
            apply_von_kries_white_balance(integrated, wb)
        });
        let gpu_xyz = Vec3::new(
            dispatch.xyz[idx * 3],
            dispatch.xyz[idx * 3 + 1],
            dispatch.xyz[idx * 3 + 2],
        );
        // The clamp turns a NaN into 0, so a non-finite recombination (or GPU value) is counted
        // before it.
        if !unclamped.is_finite() || !gpu_xyz.is_finite() {
            tally.over_budget += 1;
        }
        if gpu_xyz != Vec3::ZERO {
            tally.non_zero_tuples += 1;
        }
        let recombined = unclamped.max(Vec3::ZERO);

        for (cpu, gpu) in [
            (recombined.x, gpu_xyz.x),
            (recombined.y, gpu_xyz.y),
            (recombined.z, gpu_xyz.z),
        ] {
            let ulp = crate::renderer::gpu::ulp::ulp_distance(cpu, gpu);
            tally.max_ulp = tally.max_ulp.max(ulp);
            if !crate::renderer::gpu::ulp::within_tolerance(
                cpu,
                gpu,
                SPECTRAL_DEBUG_ULP_BUDGET,
                SPECTRAL_DEBUG_ABS_FLOOR,
            ) {
                tally.over_budget += 1;
            }
        }
    }
}

impl SpectralDebugResult {
    /// Whether every compared value stayed within its budget, at least a tenth of the tuples
    /// carry light, and the count of tuples carrying light agrees with the CPU's within five
    /// standard deviations (`sqrt(N / 2)` for `N` tuples: a count of independent tuples that
    /// both sides draw from the same distribution differs by at most that scale).
    #[must_use]
    pub fn passed(&self) -> bool {
        let spread = 5.0 * (self.total_cases as f64 / 2.0).sqrt();
        self.over_budget_count == 0
            && self.non_zero_tuples * MIN_NON_ZERO_DIVISOR >= self.total_cases
            && self.non_zero_tuples.abs_diff(self.cpu_non_zero_tuples) as f64 <= spread
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dispatch of `tuples` (pixel, sample) tuples with zero radiance, a flat spectrum of
    /// wavelengths, unit path pdfs, every channel compatible and the given GPU `xyz`.
    fn dispatch(tuples: usize, xyz: Vec<f32>) -> TransportDispatch {
        TransportDispatch {
            xyz,
            radiance: vec![0.0; tuples * 8],
            lambdas: vec![550.0; tuples * 8],
            path_pdf: vec![1.0; tuples * 8],
            compat: vec![0xFF; tuples * 8],
            submitted: Vec::new(),
        }
    }

    fn result(tally: &Tally, total_cases: usize) -> SpectralDebugResult {
        SpectralDebugResult {
            total_cases,
            max_self_consistency_ulp: tally.max_ulp,
            over_budget_count: tally.over_budget,
            non_zero_tuples: tally.non_zero_tuples,
            cpu_non_zero_tuples: tally.non_zero_tuples,
        }
    }

    /// The CPU tracer carries light in more than a fifth of the tuples of both
    /// dispatches, so the gate against its count is not a gate against an empty reference.
    /// CPU only; the counts are printed.
    #[test]
    fn the_cpu_reference_carries_light_in_more_than_a_fifth_of_the_tuples() {
        let (width, height, samples) = DEBUG_SHAPE;
        let per_half = (width * height * samples) as usize;
        let (studio, hdr) = (cpu_non_zero_tuples_studio(), cpu_non_zero_tuples_hdr());
        eprintln!("CPU tuples carrying light: studio {studio}, hdr {hdr} of {per_half} each");
        assert!(studio * 5 > per_half, "studio: {studio} of {per_half}");
        assert!(hdr * 5 > per_half, "hdr: {hdr} of {per_half}");
    }

    /// A dispatch that loses half its light stays above a tenth of the tuples and still
    /// fails, because its count is far from the CPU's.
    #[test]
    fn a_dispatch_that_loses_half_its_light_does_not_pass() {
        let total_cases = 4096;
        let cpu = 2000;
        let mut tally = Tally {
            non_zero_tuples: cpu,
            ..Tally::default()
        };
        let agreeing = SpectralDebugResult {
            cpu_non_zero_tuples: cpu,
            ..result(&tally, total_cases)
        };
        assert!(agreeing.passed());
        tally.non_zero_tuples = cpu / 2;
        let halved = SpectralDebugResult {
            cpu_non_zero_tuples: cpu,
            ..result(&tally, total_cases)
        };
        assert!(halved.non_zero_tuples * MIN_NON_ZERO_DIVISOR >= total_cases);
        assert!(!halved.passed());
    }

    /// An all-zero dispatch recombines to zero against zero, so it has no comparison over
    /// budget, and still fails because no tuple carries light.
    #[test]
    fn an_all_zero_dispatch_does_not_pass() {
        let mut tally = Tally::default();
        accumulate_spectral_debug_case(&dispatch(4, vec![0.0; 12]), 4, None, &mut tally);
        assert_eq!(tally.over_budget, 0);
        assert_eq!(tally.non_zero_tuples, 0);
        assert!(!result(&tally, 4).passed());
    }

    /// A non-finite GPU value is counted before the clamp turns it into zero.
    #[test]
    fn a_non_finite_gpu_value_is_over_budget() {
        let mut tally = Tally::default();
        let mut xyz = vec![0.0; 3];
        xyz[1] = f32::NAN;
        accumulate_spectral_debug_case(&dispatch(1, xyz), 1, None, &mut tally);
        assert!(tally.over_budget > 0);
        assert!(!result(&tally, 1).passed());
    }

    /// The worst ULP distance is reported for values within budget too: a GPU value below
    /// the absolute floor passes and still shows its distance in `max_self_consistency_ulp`.
    #[test]
    fn the_worst_ulp_is_reported_for_a_passing_run() {
        let mut tally = Tally::default();
        accumulate_spectral_debug_case(&dispatch(1, vec![1e-7, 0.0, 0.0]), 1, None, &mut tally);
        assert_eq!(tally.over_budget, 0);
        assert!(tally.max_ulp > 0);
        let result = result(&tally, 1);
        assert!(result.passed());
        assert!(result.max_self_consistency_ulp > 0);
    }
}
