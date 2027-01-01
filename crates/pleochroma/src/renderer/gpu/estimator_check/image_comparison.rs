//! Tier 3: statistical image equivalence -- Welford mean/M2 on CPU and GPU DISJOINT
//! sample ranges (as production renders would split work), per-pixel z-score, and
//! connected-component clustering of failing pixels (a structured bias clusters; noise
//! salts-and-peppers).
//!
//! The per-material and per-lighting entry points live in the child modules `materials` and
//! `lighting`; this module holds the result type and the shared comparison bodies.

use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, LightingPreset},
    },
    renderer::{
        buffers::{GpuGemMaterial, encode_facet_finishes},
        env_map::EnvironmentMap,
        env_map_gpu::HdrEnvGpuData,
    },
};
use glam::Vec3;

use super::{
    CpuScene, MaterialForDispatch, SceneBuffersForDispatch, TransportPipelines, Welford,
    camera_params_for, cpu_sample_xyz, cpu_samples, dispatch_transport_for_class,
    image_comparison_specialisation::environment_frame_params, round_brilliant_planes, test_camera,
    z_score,
};

use crate::renderer::gpu::{
    frame::classify_material,
    self_check_error::SelfCheck,
    z_stats::{
        NULL_OVER_3_SIGMA_RATE, SIGMA_THRESHOLD, connected_components, count_non_finite,
        is_stochastic, mean_z_within_bound, passes_z_criteria,
    },
};

mod lighting;
mod materials;

pub use lighting::{
    run_image_comparison_aset, run_image_comparison_daylight_dome,
    run_image_comparison_daylight_sun, run_image_comparison_daylight_sun_frosted_girdle,
    run_image_comparison_iso_hemisphere, run_image_comparison_light_tent,
    run_image_comparison_surface_glare, run_image_comparison_tray_mirror,
    run_image_comparison_tray_shadow,
};
pub use materials::{
    run_image_comparison, run_image_comparison_absorption_path_scale,
    run_image_comparison_alexandrite, run_image_comparison_biaxial_scattering,
    run_image_comparison_edge_rounding, run_image_comparison_frosted_girdle,
    run_image_comparison_quartz, run_image_comparison_rutile, run_image_comparison_scattering,
    run_image_comparison_synthetic_moissanite, run_image_comparison_tanzanite,
    run_image_comparison_topaz, run_image_comparison_tourmaline, run_image_comparison_zircon,
    run_image_comparison_zoned,
};

/// Outcome of the image comparison check.
#[derive(Debug, Clone)]
pub struct ImageComparisonResult {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Cpu samples per pixel.
    pub cpu_samples_per_pixel: u32,
    /// Gpu samples per pixel.
    pub gpu_samples_per_pixel: u32,
    /// Image-aggregate mean z (averaged over every pixel's per-pixel z). The per-pixel
    /// statistics below are luminance, or those of X or Z when only that component fails them; a
    /// comparison built by `compute_image_comparison_result` reports the aggregate of whichever
    /// of X, Y and Z is farthest from zero here.
    pub mean_z: f64,
    /// Pixels whose CPU or GPU samples have variance (`z_stats::is_stochastic`) in the component
    /// `mean_z` was taken from: the pixels whose z has unit variance under the null. A flat
    /// backdrop pixel has a z of exactly zero and is not counted.
    pub stochastic_pixels: usize,
    /// `(mean z, stochastic pixels)` of the components that `mean_z` was not taken from. Every one
    /// must pass its own bound ([`ImageComparisonResult::passed`]); empty for a single-component
    /// comparison.
    pub other_channels: Vec<(f64, usize)>,
    /// Over 3 sigma count.
    pub over_3_sigma_count: usize,
    /// Total number of pixels compared.
    pub total_pixels: usize,
    /// Binomial expectation for `|z| > 3` under the null (two-sided): ~0.27%.
    pub over_3_sigma_expected: f64,
    /// Sizes of every connected component (8-connectivity) of `|z| > 3` pixels,
    /// largest first.
    pub cluster_sizes: Vec<usize>,
    /// Max abs z.
    pub max_abs_z: f64,
    /// Max abs z pixel.
    pub max_abs_z_pixel: (u32, u32),
    /// NaN or infinite XYZ components among the CPU and GPU samples; any fails the check.
    pub non_finite_samples: usize,
    /// XYZ components (0 = X, 1 = Y, 2 = Z) whose own comparison fails, in ascending order.
    /// Empty for a passing comparison and for one that could not be computed (non-finite or
    /// incomplete samples).
    pub failing_channels: Vec<usize>,
}

impl ImageComparisonResult {
    pub(super) const fn invalid(
        width: u32,
        height: u32,
        spp: (u32, u32),
        non_finite_samples: usize,
    ) -> Self {
        Self {
            width,
            height,
            cpu_samples_per_pixel: spp.0,
            gpu_samples_per_pixel: spp.1,
            mean_z: f64::NAN,
            stochastic_pixels: 0,
            other_channels: Vec::new(),
            over_3_sigma_count: 0,
            total_pixels: 0,
            over_3_sigma_expected: NULL_OVER_3_SIGMA_RATE,
            cluster_sizes: Vec::new(),
            max_abs_z: f64::NAN,
            max_abs_z_pixel: (0, 0),
            non_finite_samples,
            failing_channels: Vec::new(),
        }
    }

    /// Passes if the observed `|z|>3` rate is within a generous multiple of its
    /// binomial expectation AND no cluster is larger than a handful of pixels --
    /// see this module's doc comment: a structured bias clusters, noise does not -- AND the
    /// image-aggregate mean z stays within five standard errors of zero, which catches a
    /// uniform bias that no per-pixel rule sees.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.non_finite_samples == 0
            && self.cpu_samples_per_pixel >= 2
            && self.gpu_samples_per_pixel >= 2
            && self.max_abs_z.is_finite()
            && mean_z_within_bound(self.mean_z, self.total_pixels, self.stochastic_pixels)
            && self.other_channels.iter().all(|&(mean_z, stochastic)| {
                mean_z_within_bound(mean_z, self.total_pixels, stochastic)
            })
            && passes_z_criteria(
                self.over_3_sigma_count,
                self.total_pixels,
                self.over_3_sigma_expected,
                &self.cluster_sizes,
            )
    }
}

/// Shared Tier 3 statistical image comparison body, parameterized on `material`.
///
/// The isotropic and uniaxial checks all go through it. `facet_finishes` is `&[]` for
/// callers without a frosted finish, which is exactly all-`Polished` (see
/// [`super::CpuScene::facet_finishes`]); the frosted-girdle check passes its own.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub(super) fn run_image_comparison_for(
    ctx: &crate::renderer::gpu::GpuContext,
    material: &GemMaterial,
    facet_finishes: &[FacetFinish],
    preset: LightingPreset,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_with_backdrop(ctx, material, facet_finishes, preset, (0.0, 1.0))
}

/// [`run_image_comparison_for`] with a backdrop card behind the stone and a
/// surface-glare scale, passed as `(backdrop, surface_glare)` (see
/// `EnvironmentSource::Studio::backdrop`/`surface_glare`), so the camera-ray miss branch
/// and the first-surface reflection are compared too; `(0.0, 1.0)` is the plain
/// environment.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
fn run_image_comparison_with_backdrop(
    ctx: &crate::renderer::gpu::GpuContext,
    material: &GemMaterial,
    facet_finishes: &[FacetFinish],
    preset: LightingPreset,
    backdrop_and_glare: (f32, f32),
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_with_shadow(
        ctx,
        material,
        facet_finishes,
        preset,
        backdrop_and_glare,
        None,
        None,
    )
}

/// Shared frame comparison with an optional map and mirror held throughout both CPU and GPU
/// sampling.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
fn run_image_comparison_with_shadow(
    ctx: &crate::renderer::gpu::GpuContext,
    material: &GemMaterial,
    facet_finishes: &[FacetFinish],
    preset: LightingPreset,
    backdrop_and_glare: (f32, f32),
    shadow: Option<&crate::optics::raytracer::environment::TrayShadowMap>,
    mirror: Option<crate::optics::raytracer::environment::TrayMirror>,
) -> SelfCheck<ImageComparisonResult> {
    let mut pipelines = TransportPipelines::new(ctx);
    let (backdrop, surface_glare) = backdrop_and_glare;
    let camera = test_camera();
    let (width, height) = (48u32, 48u32);
    let planes = round_brilliant_planes();
    let gpu_material = GpuGemMaterial::encode(material);
    let gpu_finishes = encode_facet_finishes(facet_finishes, planes.len());
    let max_bounces = 10u32;
    let (exposure, light_yaw, light_pitch) = (1.0f32, 0.4f32, 0.35f32);
    let environment = preset
        .studio(exposure, light_yaw, light_pitch)
        .with_backdrop(backdrop)
        .with_surface_glare(surface_glare)
        .with_tray_shadow(shadow)
        .with_tray_mirror(mirror);

    let cpu_samples_per_pixel = 500u32;
    let gpu_samples_per_pixel = 500u32;

    let scene = CpuScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes,
        material,
        max_bounces,
    };
    let cpu_flat = cpu_samples(width, height, cpu_samples_per_pixel, 0, |pixel, sample| {
        cpu_sample_xyz(&scene, pixel, sample, environment)
    });

    let camera_params = camera_params_for(&camera, width, height, gpu_samples_per_pixel);
    // The frame builder of production: a field it sets for a frame is set for this check too,
    // and the debug buffers are off, as Tier 3 reads `out_xyz` only.
    let params = environment_frame_params(
        environment,
        width * height,
        max_bounces,
        cpu_samples_per_pixel,
    );
    let total_gpu = (width * height * gpu_samples_per_pixel) as usize;
    // Dispatch through whichever pipeline `GpuFrameRenderer::accumulate` would actually
    // pick for `material` (via `frame::classify_material`), not the GENERIC one every
    // other check in this module uses -- see `dispatch_transport_for_class`'s doc
    // comment for why Tier 3's image comparisons need the production path.
    let gpu_dispatch = dispatch_transport_for_class(
        &mut pipelines,
        &camera_params,
        &params,
        MaterialForDispatch {
            encoded: &gpu_material,
            class: classify_material(material),
        },
        SceneBuffersForDispatch {
            planes: &planes,
            facet_finishes: &gpu_finishes,
            hdr_env: None,
            tray_shadow: shadow,
            tray_mirror: mirror,
        },
        total_gpu,
    )?;

    Ok(compute_image_comparison_result(
        width,
        height,
        cpu_samples_per_pixel,
        gpu_samples_per_pixel,
        &cpu_flat,
        &gpu_dispatch.xyz,
    ))
}

pub(super) fn synthetic_image_comparison_hdr_map() -> EnvironmentMap {
    let width = 16;
    let height = 8;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let r = (((x * 3 + y * 5) % 7) as f32).mul_add(0.4, 0.1);
            let g = (((x * 2 + y * 3) % 5) as f32).mul_add(0.3, 0.1);
            let b = (((x * 5 + y * 2) % 6) as f32).mul_add(0.5, 0.1);
            pixels.push([r, g, b]);
        }
    }
    EnvironmentMap::from_rgb(width, height, pixels).expect("valid synthetic env map")
}

/// Tier 3 statistical image comparison on a scene under a non-uniform HDR environment
/// map with next-event estimation (NEE) and balance-heuristic MIS active on both CPU and GPU.
///
/// Exercises light importance sampling, Henyey-Greenstein shadow ray probing, exit
/// transmittance, and balance heuristic MIS.
///
/// # Panics
///
/// Panics if `"Ruby"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_hdr_nee(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Ruby")
        .expect("\"Ruby\" is a built-in material in GemMaterial::all_materials()")
        .with_scattering(1.0, 0.3);
    run_image_comparison_hdr_for(ctx, &material)
}

/// [`run_image_comparison_hdr_nee`]'s body for any `material`: the synthetic non-uniform HDR map
/// with NEE and balance-heuristic MIS active on both CPU and GPU, 48 x 48 pixels at 500 samples
/// per backend on disjoint ranges.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub(super) fn run_image_comparison_hdr_for(
    ctx: &crate::renderer::gpu::GpuContext,
    material: &GemMaterial,
) -> SelfCheck<ImageComparisonResult> {
    let mut pipelines = TransportPipelines::new(ctx);
    let camera = test_camera();
    let (width, height) = (48u32, 48u32);
    let planes = round_brilliant_planes();
    let gpu_material = GpuGemMaterial::encode(material);
    let gpu_finishes = encode_facet_finishes(&[], planes.len());
    let max_bounces = 10u32;

    let env_map = synthetic_image_comparison_hdr_map();
    let environment = crate::optics::raytracer::EnvironmentSource::hdr(&env_map);
    let scene = CpuScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces,
    };
    let cpu_samples_per_pixel = 500u32;
    let gpu_samples_per_pixel = 500u32;

    let cpu_flat = cpu_samples(width, height, cpu_samples_per_pixel, 0, |pixel, sample| {
        cpu_sample_xyz(&scene, pixel, sample, environment)
    });

    let camera_params = camera_params_for(&camera, width, height, gpu_samples_per_pixel);
    let params = environment_frame_params(
        environment,
        width * height,
        max_bounces,
        cpu_samples_per_pixel,
    );
    let total_gpu = (width * height * gpu_samples_per_pixel) as usize;
    let gpu_hdr = HdrEnvGpuData::upload(&ctx.device, &env_map)?;
    let gpu_dispatch = dispatch_transport_for_class(
        &mut pipelines,
        &camera_params,
        &params,
        MaterialForDispatch {
            encoded: &gpu_material,
            class: classify_material(material),
        },
        SceneBuffersForDispatch {
            planes: &planes,
            facet_finishes: &gpu_finishes,
            hdr_env: Some(&gpu_hdr),
            tray_shadow: None,
            tray_mirror: None,
        },
        total_gpu,
    )?;

    Ok(compute_image_comparison_result(
        width,
        height,
        cpu_samples_per_pixel,
        gpu_samples_per_pixel,
        &cpu_flat,
        &gpu_dispatch.xyz,
    ))
}

/// How far a component's `(mean z, stochastic pixels)` is from its own mean z bound: its `|mean z|`
/// over the bound, so `1.0` is the limit. A non-finite mean z, or a nonzero one with no
/// stochastic pixel, is infinitely far.
fn bound_ratio((mean_z, stochastic): (f64, usize), total_pixels: usize) -> f64 {
    let bound = crate::renderer::gpu::z_stats::mean_z_bound(total_pixels, stochastic);
    if !mean_z.is_finite() {
        f64::INFINITY
    } else if bound > 0.0 {
        mean_z.abs() / bound
    } else if mean_z == 0.0 {
        0.0
    } else {
        f64::INFINITY
    }
}

/// The comparison of two sample sets on luminance (Y), with the aggregate rule over X, Y and Z.
///
/// The per-pixel statistics (failing count, clusters, maximum) are those of Y, unless Y passes the
/// per-pixel criteria and X or Z does not: then that component's statistics are reported, so a
/// color error that is zero-mean over the image still fails. The reported `mean_z` is the
/// image-aggregate mean z of the component farthest from its own bound (`|mean z|` over
/// `mean_z_bound` of its stochastic pixels), and `passed` checks every component against its own
/// bound, so a uniform factor error or a color shift that leaves Y alone fails. A non-finite mean
/// z of any component wins.
#[must_use]
pub fn compute_image_comparison_result(
    width: u32,
    height: u32,
    cpu_samples_per_pixel: u32,
    gpu_samples_per_pixel: u32,
    cpu_flat: &[Vec3],
    gpu_xyz: &[f32],
) -> ImageComparisonResult {
    let component = |channel: usize| {
        compute_image_comparison_result_channel(
            width,
            height,
            (cpu_samples_per_pixel, gpu_samples_per_pixel),
            (cpu_flat, gpu_xyz),
            channel,
        )
    };
    let per_pixel_passes = |r: &ImageComparisonResult| {
        passes_z_criteria(
            r.over_3_sigma_count,
            r.total_pixels,
            r.over_3_sigma_expected,
            &r.cluster_sizes,
        )
    };
    let mut result = component(1);
    let others: Vec<ImageComparisonResult> = [0, 2].into_iter().map(component).collect();
    let mut failing_channels: Vec<usize> = others
        .iter()
        .chain(std::iter::once(&result))
        .flat_map(|r| r.failing_channels.iter().copied())
        .collect();
    failing_channels.sort_unstable();
    // Every component must pass its own bound (`passed` checks the ones not reported). The
    // reported one is the component farthest from its bound.
    let mut reported = (result.mean_z, result.stochastic_pixels);
    let mut rest = Vec::new();
    for other in &others {
        let candidate = (other.mean_z, other.stochastic_pixels);
        if bound_ratio(candidate, result.total_pixels) > bound_ratio(reported, result.total_pixels)
        {
            rest.push(reported);
            reported = candidate;
        } else {
            rest.push(candidate);
        }
    }
    (result.mean_z, result.stochastic_pixels) = reported;
    result.other_channels = rest;
    result.failing_channels = failing_channels;
    for other in others {
        // A color-only error that is zero-mean over the image (X high on one half and low on the
        // other) passes the aggregate and Y: its per-pixel failures and clusters must fail.
        if per_pixel_passes(&result) && !per_pixel_passes(&other) {
            result.over_3_sigma_count = other.over_3_sigma_count;
            result.cluster_sizes = other.cluster_sizes;
            result.max_abs_z = other.max_abs_z;
            result.max_abs_z_pixel = other.max_abs_z_pixel;
        }
    }
    result
}

/// [`compute_image_comparison_result`] on one XYZ component, `channel` 0 = X, 1 = Y (the
/// luminance every other check reads), 2 = Z. A color-only error (an index error that moves the
/// hue and leaves Y alone) shows in X or Z, so a check that must catch it runs all three.
///
/// `samples_per_pixel` and `samples` are `(cpu, gpu)` pairs.
pub(super) fn compute_image_comparison_result_channel(
    width: u32,
    height: u32,
    samples_per_pixel: (u32, u32),
    samples: (&[Vec3], &[f32]),
    channel: usize,
) -> ImageComparisonResult {
    assert!(channel < 3, "XYZ has three components, not {channel}");
    let (cpu_samples_per_pixel, gpu_samples_per_pixel) = samples_per_pixel;
    let (cpu_flat, gpu_xyz) = samples;
    let num_pixels = width.checked_mul(height).unwrap_or(0) as usize;
    let cpu_count = num_pixels.checked_mul(cpu_samples_per_pixel as usize);
    let gpu_count = num_pixels
        .checked_mul(gpu_samples_per_pixel as usize)
        .and_then(|n| n.checked_mul(3));
    let non_finite_samples = cpu_flat
        .iter()
        .map(|xyz| count_non_finite(&xyz.to_array()))
        .sum::<usize>()
        + count_non_finite(gpu_xyz);
    if num_pixels == 0
        || cpu_samples_per_pixel < 2
        || gpu_samples_per_pixel < 2
        || cpu_count != Some(cpu_flat.len())
        || gpu_count != Some(gpu_xyz.len())
        || non_finite_samples != 0
    {
        return ImageComparisonResult::invalid(
            width,
            height,
            samples_per_pixel,
            non_finite_samples,
        );
    }
    let mut z_grid = vec![0.0f64; num_pixels];
    let mut mean_z_sum = 0.0f64;
    let mut stochastic_pixels = 0usize;
    let mut max_abs_z = 0.0f64;
    let mut max_abs_z_pixel = (0u32, 0u32);

    for pixel in 0..num_pixels {
        let mut cpu_acc = Welford::default();
        for s in 0..cpu_samples_per_pixel as usize {
            let v = cpu_flat[pixel * cpu_samples_per_pixel as usize + s];
            cpu_acc.update(f64::from(v[channel]));
        }
        let mut gpu_acc = Welford::default();
        for s in 0..gpu_samples_per_pixel as usize {
            let idx = (pixel * gpu_samples_per_pixel as usize + s) * 3;
            gpu_acc.update(f64::from(gpu_xyz[idx + channel]));
        }
        let z = z_score(&cpu_acc, &gpu_acc);
        z_grid[pixel] = z;
        mean_z_sum += z;
        stochastic_pixels += usize::from(is_stochastic(&cpu_acc, &gpu_acc));
        if z.abs() > max_abs_z {
            max_abs_z = z.abs();
            let pixel = u32::try_from(pixel).expect("the grid has width * height u32 pixels");
            max_abs_z_pixel = (pixel % width, pixel / width);
        }
    }

    let over_3_sigma_count = z_grid.iter().filter(|z| z.abs() > SIGMA_THRESHOLD).count();
    let cluster_sizes = connected_components(&z_grid, width, height, SIGMA_THRESHOLD);

    let mut result = ImageComparisonResult {
        width,
        height,
        cpu_samples_per_pixel,
        gpu_samples_per_pixel,
        mean_z: mean_z_sum / num_pixels as f64,
        stochastic_pixels,
        other_channels: Vec::new(),
        over_3_sigma_count,
        total_pixels: num_pixels,
        over_3_sigma_expected: NULL_OVER_3_SIGMA_RATE,
        cluster_sizes,
        max_abs_z,
        max_abs_z_pixel,
        non_finite_samples,
        failing_channels: Vec::new(),
    };
    if !result.passed() {
        result.failing_channels.push(channel);
    }
    result
}

#[cfg(test)]
mod aggregate_tests;

#[cfg(test)]
mod tray_shadow_tests;
