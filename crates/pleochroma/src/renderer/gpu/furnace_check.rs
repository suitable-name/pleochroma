//! The furnace anchor -- driven by `shaders/furnace.wgsl`.
//!
//! Ties every ported function together (camera ray generation with RNG-derived jitter,
//! the hero-wavelength comb, CIE 1931 CMF integration) into one
//! end-to-end pipeline against a deliberately uniform (direction- and
//! wavelength-independent) constant-radiance environment. Because the environment is
//! uniform, the expected XYZ is analytically computable directly from the CMF
//! integral -- this checks BOTH the CPU reference and the GPU port against that
//! independently-computed TRUTH, not merely against each other, so a porting mistake
//! shared by both translations cannot self-certify. Mirrors
//! `tests/env_map_tests.rs::white_furnace_test_converges_to_the_true_uniform_radiance`'s
//! furnace pattern, applied to this crate's own hero-wavelength/CMF-integration
//! machinery instead of `EnvironmentMap`'s importance sampler.
//!
//! # `intersect_polyhedron(ray, &[])` is not `None`
//!
//! A common intuition for "empty plane list" is "every ray misses". That is not what
//! `optics::raytracer::intersect_polyhedron` actually returns for zero planes: its
//! `t_near`/`t_far` sentinels (`-1e30`/`1e30`) fall through to the "origin is inside
//! the solid" EXIT branch (vacuously true with zero half-space constraints), producing
//! `Some(HitRecord { t: 1e30, normal: Vec3::ZERO, facet_idx: 0 })` -- see
//! [`empty_planes_intersect_returns_the_sentinel_hit_not_a_miss`] below, which pins
//! this down directly against the real function. Functionally this IS "the ray
//! reaches the environment unobstructed" (there is no real geometry at `t = 1e30`),
//! which is exactly the property `shaders/furnace.wgsl`'s "uniform environment,
//! unconditionally sampled, no branching on the intersect result" design relies on.
//! This module does not model `trace_spectral_ray`'s `Option`-branching at all (that
//! belongs to the transport port); it deliberately never calls
//! `intersect_polyhedron` in the per-tuple XYZ estimator for exactly this reason -- see
//! [`cpu_furnace_xyz`].

use crate::{
    color::cie1931::cie_1931_cmf,
    optics::raytracer::{
        Camera, hash_u32, integrate_channels_to_xyz, unit_from_u32, wrapped_hero_wavelengths,
    },
    renderer::{
        buffers::GpuCameraParams,
        gpu::{
            cie_tables::CIE_TABLES_BINDING,
            compute,
            self_check_error::{InCheck, SelfCheck},
            ulp::{UlpTally, ulp_distance},
        },
    },
};
use glam::{DVec3, Vec3};

/// `shaders/furnace.wgsl` with the CIE tables `build.rs` writes in front of it.
const SHADER_SRC: &str = include_str!(concat!(env!("OUT_DIR"), "/furnace.generated.wgsl"));

/// Constant spectral radiance the furnace's uniform "environment" returns for every
/// direction and wavelength. Any nonzero value works for the analytic derivation below;
/// deliberately not `1.0` so a bug that silently dropped the radiance factor entirely
/// (leaving an implicit `1.0`) would still be caught.
const L0: f32 = 3.25;

const WIDTH: u32 = 64;
const HEIGHT: u32 = 64;
const NUM_PIXELS: u32 = WIDTH * HEIGHT; // 4096
const NUM_SAMPLES: u32 = 64;

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct FurnaceExtra {
    l0: f32,
    num_pixels: u32,
    _pad0: u32,
    _pad1: u32,
}

/// The analytically true XYZ this furnace's per-sample estimator converges to.
///
/// `L0 * integral / CIE_1931_Y_INTEGRAL_5NM`, where `integral` is the CMF fit ([`cie_1931_cmf`])
/// integrated over 380..=780nm -- using the SAME 401-point (1nm step) quadrature
/// convention `optics::raytracer::compute_illuminant_white_balance` uses for its own
/// von-Kries integration (calling the real, single-source-of-truth fit function
/// directly, never a reimplementation of it).
///
/// # Derivation
///
/// `integrate_channels_to_xyz`'s `norm_factor` is `(400/8) / CIE_1931_Y_INTEGRAL_5NM`. Its 8-channel
/// comb is systematic sampling (fixed 50nm spacing) with one shared random offset
/// (`hero_rand`) -- a standard unbiased-in-expectation quadrature for ANY integrand,
/// smooth or not: `E[sum_k f(lambda_k)] = (N / period) * integral_period f`. With
/// `N = 8`, `period = 400`: `E[xyz_sample] = norm_factor * L0 * (8/400) * I = L0 * I /
/// CIE_1931_Y_INTEGRAL_5NM`, where `I` is the true integral this function approximates by quadrature.
#[must_use]
fn analytic_target(l0: f32) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for step in 0..=(780 - 380) {
        let lambda = 380.0f32 + step as f32;
        sum += Vec3::from_array(cie_1931_cmf(lambda));
    }
    sum * (l0 / crate::color::cie1931::CIE_1931_Y_INTEGRAL_5NM)
}

/// The hero draw of the furnace estimator for a hash: `unit_from_u32`, in `[0, 1)`, the CPU twin
/// of `unit_from_u32` in `shaders/furnace.wgsl` (the bare quotient `hash / u32::MAX` would reach
/// exactly 1.0).
#[must_use]
const fn hero_draw(hash: u32) -> f32 {
    unit_from_u32(hash)
}

/// The exact CPU reference for one `(pixel, sample)` tuple's furnace XYZ estimate.
/// Calls the real `hash_u32`, `wrapped_hero_wavelengths`, and
/// `integrate_channels_to_xyz` directly -- never a reimplementation. The per-tuple seed and the
/// hero draw (`unit_from_u32(hash_u32(seed))`, in `[0, 1)`) are this check's own
/// derivation, shared with `shaders/furnace.wgsl` and not the production stream salts; the
/// per-tuple comparison pins that pair, and the production streams are covered by `rng_check`
/// and the Tier 3 comparisons. Does not call
/// `Camera::generate_ray`/`intersect_polyhedron` at all: this furnace's environment is
/// direction-independent by construction, so (per this module's own doc comment on why
/// `intersect_polyhedron(ray, &[])` is not a miss) there is nothing for those to
/// meaningfully contribute to the XYZ estimate; `shaders/furnace.wgsl` still computes
/// (and discards) a ray direction for pipeline fidelity, but the value used to seed the
/// CMF integration comes from the RNG/hero-wavelength chain alone.
#[must_use]
fn cpu_furnace_xyz(pixel: u32, sample: u32, l0: f32) -> Vec3 {
    let seed = hash_u32(pixel.wrapping_mul(0x9e37_79b9) ^ sample.wrapping_mul(0x85eb_ca6b));
    let lambdas: [f32; 8] = wrapped_hero_wavelengths(hero_draw(hash_u32(seed)));
    let radiance = [l0; 8];
    let path_pdf = [1.0f32; 8];
    integrate_channels_to_xyz(&radiance, &lambdas, &path_pdf, 0)
}

/// Full furnace-anchor result: per-tuple ULP agreement between CPU and GPU, both sides'
/// convergence against [`analytic_target`], and the two-runs-byte-identical
/// determinism check.
#[derive(Debug, Clone)]
pub struct FurnaceCheckResult {
    /// Total tuples.
    pub total_tuples: usize,
    /// Analytic target.
    pub analytic_target: Vec3,

    /// Per-tuple CPU-vs-GPU ULP agreement (the `furnace_samples_main` dispatch). Uses
    /// the same hybrid ULP-OR-absolute-floor rule as `environment_check` (see
    /// [`crate::renderer::gpu::ulp::within_tolerance`]).
    pub per_tuple_ulp_budget: u32,
    /// Per tuple abs floor.
    pub per_tuple_abs_floor: f32,
    /// Per tuple max ulp.
    pub per_tuple_max_ulp: u32,
    /// Component comparisons the per-tuple check made (three per tuple: x, y and z).
    pub per_tuple_comparisons: usize,
    /// Per tuple over budget count.
    pub per_tuple_over_budget_count: usize,
    /// Maximum ULP over the components the absolute floor did not exempt.
    pub per_tuple_max_genuine_ulp: u32,
    /// Maximum ULP over every component, exempted or not.
    pub per_tuple_max_raw_ulp: u32,
    /// Components outside the ULP budget that only the absolute floor accepted.
    pub per_tuple_exempted_count: usize,
    /// Per tuple argmax.
    pub per_tuple_argmax: Option<FurnaceUlpArgmax>,

    /// Mean over every tuple of the CPU reference estimator, vs [`analytic_target`].
    pub cpu_mean: Vec3,
    /// Mean over every sample of the GPU accumulate kernel (its per-pixel sums, divided by the
    /// total sample count), vs [`analytic_target`].
    pub gpu_mean: Vec3,
    /// Relative error (`|mean - target| / |target|`, componentwise max) each side's
    /// mean has from the analytic target.
    pub cpu_relative_error: f32,
    /// Gpu relative error.
    pub gpu_relative_error: f32,

    /// Two independent dispatches of `furnace_accumulate_main` against identical
    /// input, compared byte-for-byte.
    pub determinism_mismatches: usize,
    /// Number of `f32` pixel-sum values compared by the determinism check (three per pixel), not a
    /// sample count.
    pub determinism_value_count: usize,
}

/// The comparison with the largest error in the furnace ulp check.
#[derive(Debug, Clone, Copy)]
pub struct FurnaceUlpArgmax {
    /// Index of the pixel.
    pub pixel: u32,
    /// Index of the sample within the pixel.
    pub sample: u32,
    /// Name of the compared output component.
    pub component: &'static str,
    /// Value produced by the CPU reference.
    pub cpu: f32,
    /// Value produced by the GPU shader.
    pub gpu: f32,
    /// Distance between the CPU and GPU values in units in the last place.
    pub ulp: u32,
}

/// ULP budget for the per-tuple furnace estimate.
///
/// Chains `hash_u32` (bit-exact) into `wrapped_hero_wavelengths` (already
/// budgeted at 4 ULP by `rng_check::FLOAT_ULP_BUDGET`) into `cie_1931_cmf` (budgeted at
/// `environment_check::CMF_ULP_BUDGET` = 32 ULP, evaluated 8 times and summed) --
/// accumulated rounding across all of that justifies a wider budget than any single
/// stage alone.
pub const FURNACE_ULP_BUDGET: u32 = 256;

/// Absolute-difference floor for per-tuple furnace comparisons.
///
/// See [`crate::renderer::gpu::ulp::within_tolerance`]'s general rationale. Each channel's
/// contribution is `cie_1931_cmf(lambda) * L0 * norm_factor`; with `L0 = 3.25` this
/// stays comfortably above `1e-4` for any wavelength `wrapped_hero_wavelengths` can
/// actually produce (always within `[380, 780]`, never the near-zero ends of the CMF table
/// `environment_check::CMF_ABS_FLOOR` exists for), so this floor exists only to absorb
/// the same kind of near-zero rounding-direction noise `camera_check` measured, not to
/// mask a real divergence.
pub const FURNACE_ABS_FLOOR: f32 = 1e-4;

/// A converged Monte-Carlo mean's relative error from the analytic target must fall
/// under this bound.
///
/// Relative error bound for the converged mean. Per-sample variance is low because
/// `wrapped_hero_wavelengths` is systematic (fixed 50 nm spacing) rather than random.
pub const CONVERGENCE_RELATIVE_TOLERANCE: f32 = 0.01;

/// Runs the furnace-anchor self-test against a live GPU.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when a dispatch or a readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// On `wgpu` API misuse (see [`crate::renderer::gpu::layout_check::run`]'s doc comment for the
/// same rationale).
pub fn run(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<FurnaceCheckResult> {
    let camera = Camera::new(0.4, 0.3, 5.0, 40.0).expect("a fixed pose is a valid camera");
    let camera_params = GpuCameraParams {
        origin: camera.origin.to_array(),
        fov_tan: camera.fov_tan,
        forward: camera.forward.to_array(),
        width: WIDTH as f32,
        right: camera.right.to_array(),
        height: HEIGHT as f32,
        up: camera.up.to_array(),
        num_samples: NUM_SAMPLES,
    };
    let extra = FurnaceExtra {
        l0: L0,
        num_pixels: NUM_PIXELS,
        _pad0: 0,
        _pad1: 0,
    };

    let total_tuples = (NUM_PIXELS as usize) * (NUM_SAMPLES as usize);

    let camera_buf = compute::upload(
        &ctx.device,
        "furnace camera",
        std::slice::from_ref(&camera_params),
        wgpu::BufferUsages::UNIFORM,
    );
    let extra_buf = compute::upload(
        &ctx.device,
        "furnace extra",
        std::slice::from_ref(&extra),
        wgpu::BufferUsages::UNIFORM,
    );

    let gpu_persample = dispatch_furnace_samples(ctx, &camera_buf, &extra_buf, total_tuples)?;
    validate_xyz("per-tuple GPU", &gpu_persample, total_tuples)?;
    let (per_tuple_max_ulp, tally, per_tuple_argmax, cpu_mean) =
        compare_per_tuple(&gpu_persample, total_tuples)?;

    let (run1, run2) = dispatch_furnace_accumulate_twice(ctx, &camera_buf, &extra_buf)?;
    validate_xyz("first GPU sum", &run1, NUM_PIXELS as usize)?;
    validate_xyz("second GPU sum", &run2, NUM_PIXELS as usize)?;
    let determinism_mismatches = run1
        .iter()
        .zip(run2.iter())
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();

    let gpu_mean = mean_of_interleaved_component(&run1, NUM_PIXELS * NUM_SAMPLES);

    let target = analytic_target(L0);
    let cpu_relative_error = componentwise_relative_error("CPU mean", cpu_mean, target)?;
    let gpu_relative_error = componentwise_relative_error("GPU mean", gpu_mean, target)?;

    Ok(FurnaceCheckResult {
        total_tuples,
        analytic_target: target,
        per_tuple_ulp_budget: FURNACE_ULP_BUDGET,
        per_tuple_abs_floor: FURNACE_ABS_FLOOR,
        per_tuple_max_ulp,
        per_tuple_comparisons: tally.comparisons,
        per_tuple_over_budget_count: tally.over_budget,
        per_tuple_max_genuine_ulp: tally.max_genuine_ulp,
        per_tuple_max_raw_ulp: tally.max_raw_ulp,
        per_tuple_exempted_count: tally.exempted,
        per_tuple_argmax,
        cpu_mean,
        gpu_mean,
        cpu_relative_error,
        gpu_relative_error,
        determinism_mismatches,
        determinism_value_count: run1.len(),
    })
}

/// Dispatches `furnace_samples_main` once (one thread per `(pixel, sample)` tuple,
/// each writing its own independent XYZ slot) and reads back the flat
/// `[x0,y0,z0,x1,y1,z1,...]` per-tuple result buffer.
///
/// `furnace_samples_main` only references bindings 0/1/2 (it never writes
/// `out_pixel_sum`) -- `wgpu`'s auto-inferred bind group layout (`layout: None`) is
/// scoped to exactly the bindings the chosen entry point's body reaches, so the bind
/// group here must match that exactly (unlike [`dispatch_furnace_accumulate_twice`],
/// which references 0/1/3 instead -- neither entry point touches all four).
fn dispatch_furnace_samples(
    ctx: &crate::renderer::gpu::GpuContext,
    camera_buf: &wgpu::Buffer,
    extra_buf: &wgpu::Buffer,
    total_tuples: usize,
) -> SelfCheck<Vec<f32>> {
    let persample_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "furnace persample",
        total_tuples * 3,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let samples_pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "furnace_samples",
        SHADER_SRC,
        "furnace_samples_main",
    );
    let samples_bind_group = compute::bind_buffers(
        &ctx.device,
        "furnace samples bind group",
        &samples_pipeline,
        &[
            (0, camera_buf),
            (1, extra_buf),
            (2, &persample_buf),
            (CIE_TABLES_BINDING, &ctx.cie_tables),
        ],
    );
    let samples_workgroups = u32::try_from(total_tuples)
        .expect("pixels times samples is small")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &samples_pipeline,
        &samples_bind_group,
        (samples_workgroups, 1, 1),
    )
    .in_check("furnace_check::run")?;
    ctx.checked_readback(&persample_buf, total_tuples * 3, "furnace_check::run")
}

/// Compares every `(pixel, sample)` tuple's GPU result against
/// [`cpu_furnace_xyz`], returning `(max_over_budget_ulp, tally, argmax, cpu_mean)`; the tally
/// carries the genuine and raw maxima and the exempted count. Pulled out of [`run`] to keep that function's line count down.
///
/// The CPU mean is accumulated in `f64`, like [`mean_of_interleaved_component`].
fn compare_per_tuple(
    gpu_persample: &[f32],
    total_tuples: usize,
) -> SelfCheck<(u32, UlpTally, Option<FurnaceUlpArgmax>, Vec3)> {
    let mut max_ulp = 0u32;
    let mut argmax = None;
    let mut tally = UlpTally::default();
    let mut cpu_sum = DVec3::ZERO;
    for idx in 0..total_tuples {
        let tuple = u32::try_from(idx).expect("pixels times samples is small");
        let pixel = tuple / NUM_SAMPLES;
        let sample = tuple % NUM_SAMPLES;
        let cpu_xyz = cpu_furnace_xyz(pixel, sample, L0);
        validate_components("CPU sample", idx, cpu_xyz.to_array())?;
        cpu_sum += cpu_xyz.as_dvec3();
        let gpu_xyz = Vec3::new(
            gpu_persample[idx * 3],
            gpu_persample[idx * 3 + 1],
            gpu_persample[idx * 3 + 2],
        );
        for (component, cpu, gpu) in [
            ("x", cpu_xyz.x, gpu_xyz.x),
            ("y", cpu_xyz.y, gpu_xyz.y),
            ("z", cpu_xyz.z, gpu_xyz.z),
        ] {
            let ulp = ulp_distance(cpu, gpu);
            if !tally.add(cpu, gpu, FURNACE_ULP_BUDGET, FURNACE_ABS_FLOOR) {
                continue;
            }
            if ulp > max_ulp {
                max_ulp = ulp;
                argmax = Some(FurnaceUlpArgmax {
                    pixel,
                    sample,
                    component,
                    cpu,
                    gpu,
                    ulp,
                });
            }
        }
    }
    let cpu_mean = (cpu_sum / total_tuples as f64).as_vec3();
    Ok((max_ulp, tally, argmax, cpu_mean))
}

/// Dispatches `furnace_accumulate_main` twice against identical input -- the
/// two-runs-byte-identical determinism check -- and returns both runs' flat
/// `[x0,y0,z0,...]` per-pixel sum buffers.
///
/// `furnace_accumulate_main` references bindings 0/1/3 (never `out_persample` at
/// binding 2) -- see [`dispatch_furnace_samples`]'s doc comment for why the two
/// pipelines need different binding sets.
fn dispatch_furnace_accumulate_twice(
    ctx: &crate::renderer::gpu::GpuContext,
    camera_buf: &wgpu::Buffer,
    extra_buf: &wgpu::Buffer,
) -> SelfCheck<(Vec<f32>, Vec<f32>)> {
    let accumulate_pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "furnace_accumulate",
        SHADER_SRC,
        "furnace_accumulate_main",
    );
    let pixel_workgroups = NUM_PIXELS.div_ceil(64);

    // Each run writes its own zero-initialised buffer: a second dispatch that never ran must not
    // read back the first run's sums as its own.
    let run = || -> SelfCheck<Vec<f32>> {
        let pixel_sum_buf = compute::zeroed_buffer::<f32>(
            &ctx.device,
            "furnace pixel sum",
            (NUM_PIXELS as usize) * 3,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let accumulate_bind_group = compute::bind_buffers(
            &ctx.device,
            "furnace accumulate bind group",
            &accumulate_pipeline,
            &[
                (0, camera_buf),
                (1, extra_buf),
                (3, &pixel_sum_buf),
                (CIE_TABLES_BINDING, &ctx.cie_tables),
            ],
        );
        compute::dispatch_and_wait(
            &ctx.device,
            &ctx.queue,
            &accumulate_pipeline,
            &accumulate_bind_group,
            (pixel_workgroups, 1, 1),
        )
        .in_check("furnace_check::run")?;
        ctx.checked_readback(
            &pixel_sum_buf,
            (NUM_PIXELS as usize) * 3,
            "furnace_check::run",
        )
    };
    let run1 = run()?;
    let run2 = run()?;

    Ok((run1, run2))
}

/// Mean XYZ over `total_samples` samples, from a flat `[x0,y0,z0,x1,y1,z1,...]`
/// per-pixel sum buffer, accumulated in `f64` to avoid the mean itself introducing
/// extra rounding on top of what's being measured.
fn mean_of_interleaved_component(flat_xyz: &[f32], total_samples: u32) -> Vec3 {
    let mut sum = DVec3::ZERO;
    for chunk in flat_xyz.as_chunks::<3>().0 {
        sum += Vec3::from_array(*chunk).as_dvec3();
    }
    (sum / f64::from(total_samples)).as_vec3()
}

fn validate_components(label: &str, tuple: usize, xyz: [f32; 3]) -> SelfCheck<()> {
    for (component, value) in xyz.into_iter().enumerate() {
        if !value.is_finite() {
            return Err(crate::renderer::gpu::self_check_error::SelfCheckError::new(
                format!("furnace {label}: tuple {tuple}, component {component} is non-finite"),
            ));
        }
    }
    Ok(())
}

fn validate_xyz(label: &str, values: &[f32], tuples: usize) -> SelfCheck<()> {
    if tuples == 0 || values.len() != tuples * 3 {
        return Err(crate::renderer::gpu::self_check_error::SelfCheckError::new(
            format!(
                "furnace {label}: expected {tuples} XYZ tuples, got {} values",
                values.len()
            ),
        ));
    }
    for (tuple, &xyz) in values.as_chunks::<3>().0.iter().enumerate() {
        validate_components(label, tuple, xyz)?;
    }
    Ok(())
}

fn componentwise_relative_error(label: &str, value: Vec3, target: Vec3) -> SelfCheck<f32> {
    validate_components(label, 0, value.to_array())?;
    validate_components("analytic target", 0, target.to_array())?;
    let relative = (value - target).abs() / target.abs().max(Vec3::splat(1e-6));
    validate_components("relative error", 0, relative.to_array())?;
    Ok(relative.max_element())
}

impl FurnaceCheckResult {
    /// Whether every compared value stayed within its budget.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.total_tuples > 0
            && self.determinism_value_count > 0
            && self.analytic_target.is_finite()
            && self.cpu_mean.is_finite()
            && self.gpu_mean.is_finite()
            && self.cpu_relative_error.is_finite()
            && self.gpu_relative_error.is_finite()
            && self.per_tuple_over_budget_count == 0
            && self.cpu_relative_error <= CONVERGENCE_RELATIVE_TOLERANCE
            && self.gpu_relative_error <= CONVERGENCE_RELATIVE_TOLERANCE
            && self.determinism_mismatches == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::plane::GpuFacetPlane,
        optics::raytracer::{HitRecord, Ray, intersect_polyhedron},
    };

    #[test]
    fn furnace_rejects_invalid_xyz_before_relative_error_and_determinism() {
        let target = Vec3::ONE;
        assert_eq!(
            componentwise_relative_error("reference", target, target).unwrap(),
            0.0
        );
        for component in 0..3 {
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut bad = target;
                bad[component] = value;
                for (a, b) in [(target, bad), (bad, target), (bad, bad)] {
                    let error = componentwise_relative_error("reference", a, b).unwrap_err();
                    assert!(
                        error
                            .to_string()
                            .contains(&format!("component {component}"))
                    );
                }
                assert!(validate_xyz("second GPU sum", &bad.to_array(), 1).is_err());
            }
        }
    }

    /// Pins the exact, mildly surprising CPU behavior this module's design relies on:
    /// with zero facet planes, `intersect_polyhedron` returns a `Some` sentinel hit at
    /// `t = 1e30`, never `None`. See this module's own doc comment.
    #[test]
    fn empty_planes_intersect_returns_the_sentinel_hit_not_a_miss() {
        let ray = Ray {
            origin: Vec3::ZERO,
            dir: Vec3::new(0.3, 0.5, 0.8).normalize(),
        };
        let planes: [GpuFacetPlane; 0] = [];
        let hit = intersect_polyhedron(ray, &planes);
        let hit: HitRecord =
            hit.expect("zero planes should still produce the vacuous sentinel Some(..), not None");
        assert!(
            (hit.t - 1e30).abs() < 1.0,
            "expected t == 1e30 sentinel, got {}",
            hit.t
        );
        assert_eq!(hit.normal, Vec3::ZERO);
        assert_eq!(hit.facet_idx, 0);
    }

    /// The furnace hero draw goes through `unit_from_u32`, so even the largest hash gives
    /// a draw below one and a comb that stays inside the spectrum; the shader twin takes the
    /// same helper and holds no bare `/ 4294967295.0` hash quotient outside it.
    #[test]
    fn the_furnace_hero_draw_never_reaches_one_on_either_side() {
        let draw = hero_draw(u32::MAX);
        assert!(draw < 1.0, "the draw for the largest hash is {draw}");
        assert!(hero_draw(0) >= 0.0);
        for lambda in wrapped_hero_wavelengths::<8>(draw) {
            assert!(
                (380.0..=780.0).contains(&lambda),
                "lambda {lambda} left the spectrum"
            );
        }
        let quotients = SHADER_SRC.matches("/ 4294967295.0").count();
        assert_eq!(quotients, 1, "only the helper may divide by u32::MAX");
        assert!(SHADER_SRC.contains("let hero_rand = unit_from_u32(hero_hash);"));
    }

    /// Sanity check on [`analytic_target`]'s derivation: a furnace with `L0 = 0` must
    /// integrate to exactly zero (no illuminant, no radiance, regardless of the CMF
    /// shape).
    #[test]
    fn analytic_target_is_zero_for_zero_radiance() {
        assert_eq!(analytic_target(0.0), Vec3::ZERO);
    }

    /// [`cpu_furnace_xyz`]'s mean over many samples should already converge to
    /// [`analytic_target`] on the CPU side alone, independent of any GPU dispatch --
    /// this is the same claim [`run`] verifies against the GPU, checked here without
    /// needing a live adapter (this test runs under plain `cargo test`, no `gpu`
    /// feature GPU dependency beyond the feature gate itself).
    #[test]
    fn cpu_furnace_estimator_converges_to_the_analytic_target() {
        let l0 = 3.25;
        let total = 200_000u32;
        let mut sum = Vec3::ZERO;
        for idx in 0..total {
            let pixel = idx / 64;
            let sample = idx % 64;
            sum += cpu_furnace_xyz(pixel, sample, l0);
        }
        let mean = sum / (total as f32);
        let target = analytic_target(l0);
        let rel_err =
            componentwise_relative_error("CPU anchor", mean, target).expect("finite furnace");
        assert!(
            rel_err < CONVERGENCE_RELATIVE_TOLERANCE,
            "CPU furnace estimator mean {mean:?} should converge to analytic target {target:?} \
             (relative error {rel_err:.6}, tolerance {CONVERGENCE_RELATIVE_TOLERANCE})"
        );
    }
}
