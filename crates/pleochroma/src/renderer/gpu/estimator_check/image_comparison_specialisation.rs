//! Tier 3: the GENERIC-vs-specialised statistical image comparison.
//!
//! Two different things are checked here, and they are separate functions on purpose:
//!
//! - [`run_specialisation_image_comparison`]: the KIND of the specialised pipeline
//!   (isotropic, uniaxial, biaxial). Its GENERIC side already compiles the material's own
//!   feature bits in (`dispatch_transport_for_class` derives them from the uploaded
//!   material), so it cannot see a wrong feature bit.
//! - [`run_specialisation_feature_image_comparison`]: the FEATURE bits
//!   (`NO_ORIENTED`, `NO_ZONED_ORIENTED`, `NO_SCATTER_NEE`, `NO_EXTRAORDINARY_DISPERSION`).
//!   Its GENERIC side is the pipeline with every feature compiled in, the `override`
//!   defaults, so a bit that wrongly compiles out something the material needs shows as a
//!   difference between the two images.

use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{LightingPreset, environment::environment_white_balance},
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, encode_facet_finishes},
        env_map_gpu::HdrEnvGpuData,
        gpu::{
            frame::{self, FrameParamInputs, classify_material, frame_params},
            self_check_error::SelfCheck,
            z_stats::{
                NULL_OVER_3_SIGMA_RATE, SIGMA_THRESHOLD, connected_components, count_non_finite,
                is_stochastic,
            },
        },
    },
};

use super::{
    MaterialForDispatch, SceneBuffersForDispatch, TransportPipelines, Welford, camera_params_for,
    dispatch_transport_for_class, dispatch_transport_with_pipeline_class,
    image_comparison::{ImageComparisonResult, synthetic_image_comparison_hdr_map},
    image_comparison_oriented::with_preset,
    quartz_material, round_brilliant_planes, test_camera, z_score,
};

/// The GENERIC-vs-specialised correctness gate for the pipeline KIND.
///
/// The GENERIC and specialised pipelines need not be byte-identical on the same input:
/// dead-code elimination can flip a stochastic-branch threshold by 1 ULP (see
/// `renderer::gpu::frame::run_specialisation_equivalence`). That divergence is tolerated
/// statistically, as between the CPU and GPU estimators. So two GPU dispatches of `material`
/// over DISJOINT sample ranges are compared: one through the GENERIC pipeline, one through the
/// specialised pipeline [`classify_material`] picks. A wrong specialisation guard biases the
/// whole image rather than flipping isolated pixels, so [`ImageComparisonResult::passed`]'s
/// criteria apply unchanged.
///
/// The GENERIC side carries the material's own feature bits, so a wrong FEATURE bit is
/// [`run_specialisation_feature_image_comparison`]'s to catch, not this function's.
///
/// # Panics
///
/// Panics if a pixel index does not fit `u32`, which `width * height` in `u32` rules out.
/// `material` must be GPU-supported (`gpu_supported()`); this is not checked.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_specialisation_image_comparison(
    ctx: &crate::renderer::gpu::GpuContext,
    material: &GemMaterial,
) -> SelfCheck<[ImageComparisonResult; 3]> {
    let comparison = SpecialisationComparison {
        material,
        hdr: false,
        generic_has_every_feature: false,
    };
    comparison.run_all_components(ctx)
}

/// The materials [`run_specialisation_feature_image_comparison`] checks: one per compile-time
/// feature of the `transport_main` pipelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialisationFeatureCase {
    /// Quartz: a genuine extraordinary-ray dispersion curve (`EXTRAORDINARY_DISPERSION`),
    /// and no inclusions or zones (so `ORIENTED_INCLUSIONS` and `ZONED_ORIENTED` are off).
    ///
    /// The all-features GENERIC side compiles the reachable oriented code, which has broken
    /// uniaxial stones on some drivers (AMD RADV). A failure on such a driver is that fault
    /// rather than a feature bit; confirm on another adapter.
    ExtraordinaryCurve,
    /// Ruby with Star Silk under an HDR map: the scattering-point next-event estimate
    /// (`SCATTER_NEE`) and the oriented estimator are needed, only `ZONED_ORIENTED` is off.
    ScatterNee,
    /// The zoned dichroic rim with Star Silk under an HDR map: the zoned oriented estimator is
    /// needed, and `SCATTER_NEE` is compiled out because such a host never takes that estimate.
    ZonedOriented,
}

impl SpecialisationFeatureCase {
    /// Every case.
    pub const ALL: [Self; 3] = [
        Self::ExtraordinaryCurve,
        Self::ScatterNee,
        Self::ZonedOriented,
    ];

    /// The label the harness prints.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ExtraordinaryCurve => "Quartz, extraordinary curve (studio)",
            Self::ScatterNee => "Ruby, Star Silk, scattering NEE (HDR map)",
            Self::ZonedOriented => "zoned dichroic rim, Star Silk, zoned oriented (HDR map)",
        }
    }

    /// Whether the case renders under the HDR map (else the Daylight studio rig).
    const fn hdr(self) -> bool {
        !matches!(self, Self::ExtraordinaryCurve)
    }

    /// The case's material.
    ///
    /// # Panics
    ///
    /// Panics if `"Ruby"` or a corundum `"Star Silk"` preset is ever removed.
    #[must_use]
    pub fn material(self) -> GemMaterial {
        match self {
            Self::ExtraordinaryCurve => quartz_material(),
            Self::ScatterNee => {
                let ruby = GemMaterial::by_name("Ruby")
                    .expect("\"Ruby\" is a built-in material in GemMaterial::all_materials()");
                with_preset(ruby, "Ruby", "Star Silk")
            }
            Self::ZonedOriented => {
                let rim = crate::renderer::gpu::zoned_cases::ZonedImageCase::DichroicRim.material();
                with_preset(rim, "Sapphire", "Star Silk")
            }
        }
    }
}

/// The FEATURE-bit gate of the specialised pipeline for `case`'s material.
///
/// The material runs through the pipeline [`classify_material`] picks, compared over disjoint
/// sample ranges with the GENERIC pipeline that has EVERY feature compiled in, on the X, Y and
/// Z components in that order.
///
/// All three components are compared because a feature that is wrongly compiled out (a missing
/// extraordinary curve, an index error) can move the hue and leave the luminance alone. Each
/// result passes on [`ImageComparisonResult::passed`]; the check passes when all three do.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_specialisation_feature_image_comparison(
    ctx: &crate::renderer::gpu::GpuContext,
    case: SpecialisationFeatureCase,
) -> SelfCheck<[ImageComparisonResult; 3]> {
    let material = case.material();
    let comparison = SpecialisationComparison {
        material: &material,
        hdr: case.hdr(),
        generic_has_every_feature: true,
    };
    comparison.run_all_components(ctx)
}

/// One GENERIC-vs-specialised comparison of `material`.
struct SpecialisationComparison<'a> {
    material: &'a GemMaterial,
    /// Render under the synthetic HDR map (else the Daylight studio rig).
    hdr: bool,
    /// The GENERIC side compiles every feature in (class 0) instead of the material's own
    /// feature bits.
    generic_has_every_feature: bool,
}

/// Both dispatches of a comparison.
pub(super) struct SpecialisationImages {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) samples_per_pixel: u32,
    pub(super) generic_xyz: Vec<f32>,
    pub(super) specialised_xyz: Vec<f32>,
}

/// Transport parameters for the Daylight studio rig at `sample_offset`.
fn daylight_studio_params(pixels: u32, max_bounces: u32, sample_offset: u32) -> GpuTransportParams {
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    environment_frame_params(environment, pixels, max_bounces, sample_offset)
}

/// The production frame builder's parameters for `environment`, with the debug buffers off (the
/// comparison reads `out_xyz` only).
pub(super) fn environment_frame_params(
    environment: crate::optics::raytracer::EnvironmentSource<'_>,
    pixels: u32,
    max_bounces: u32,
    sample_offset: u32,
) -> GpuTransportParams {
    frame_params(
        &FrameParamInputs::for_check(
            environment,
            environment_white_balance(environment),
            max_bounces,
            sample_offset,
        ),
        0,
        pixels as usize,
    )
}

impl SpecialisationComparison<'_> {
    /// The comparison on X, Y and Z from one pair of dispatches.
    fn run_all_components(
        &self,
        ctx: &crate::renderer::gpu::GpuContext,
    ) -> SelfCheck<[ImageComparisonResult; 3]> {
        let images = self.dispatch(ctx)?;
        Ok([0, 1, 2].map(|channel| compare_dispatch_images(&images, channel)))
    }

    /// Dispatches the GENERIC and specialised pipelines over disjoint sample ranges.
    fn dispatch(&self, ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<SpecialisationImages> {
        let mut pipelines = TransportPipelines::new(ctx);
        let material = self.material;
        let camera = test_camera();
        let (width, height) = (48u32, 48u32);
        let planes = round_brilliant_planes();
        let gpu_material = GpuGemMaterial::encode(material);
        let gpu_finishes = encode_facet_finishes(&[], planes.len());
        let max_bounces = 10u32;

        let samples_per_pixel = 500u32;
        let camera_params = camera_params_for(&camera, width, height, samples_per_pixel);
        let total = (width * height * samples_per_pixel) as usize;

        // Shared by both dispatches below (`sample_offset` is the only thing that differs)
        // so the D65 flag can't independently drift between the GENERIC and specialised
        // params the way two separate call sites could.
        let hdr = self.hdr;
        let env_map = hdr.then(synthetic_image_comparison_hdr_map);
        let build_params = |sample_offset: u32| {
            env_map.as_ref().map_or_else(
                || daylight_studio_params(width * height, max_bounces, sample_offset),
                |map| {
                    environment_frame_params(
                        crate::optics::raytracer::EnvironmentSource::hdr(map),
                        width * height,
                        max_bounces,
                        sample_offset,
                    )
                },
            )
        };
        let gpu_hdr = env_map
            .as_ref()
            .map(|map| HdrEnvGpuData::upload(&ctx.device, map))
            .transpose()?;
        let scene = SceneBuffersForDispatch {
            planes: &planes,
            facet_finishes: &gpu_finishes,
            hdr_env: gpu_hdr.as_ref(),
            tray_shadow: None,
            tray_mirror: None,
        };

        // GENERIC pipeline: samples [0, samples_per_pixel).
        let generic_params = build_params(0);
        let generic_dispatch = if self.generic_has_every_feature {
            // No feature bits: every estimator compiled in, the `override` defaults.
            dispatch_transport_with_pipeline_class(
                &mut pipelines,
                &camera_params,
                &generic_params,
                (&gpu_material, frame::material_class::GENERIC),
                scene,
                total,
            )?
        } else {
            dispatch_transport_for_class(
                &mut pipelines,
                &camera_params,
                &generic_params,
                MaterialForDispatch {
                    encoded: &gpu_material,
                    class: frame::material_class::GENERIC,
                },
                scene,
                total,
            )?
        };

        // Specialised pipeline: samples [samples_per_pixel, 2*samples_per_pixel) -- a
        // DISJOINT range from the GENERIC dispatch above, like
        // `run_image_comparison_for`'s CPU/GPU split.
        let specialised_params = build_params(samples_per_pixel);
        let specialised_dispatch = dispatch_transport_for_class(
            &mut pipelines,
            &camera_params,
            &specialised_params,
            MaterialForDispatch {
                encoded: &gpu_material,
                class: classify_material(material),
            },
            scene,
            total,
        )?;

        Ok(SpecialisationImages {
            width,
            height,
            samples_per_pixel,
            generic_xyz: generic_dispatch.xyz,
            specialised_xyz: specialised_dispatch.xyz,
        })
    }
}

/// Compares the two disjoint GPU sample sets using the shared image criteria, on one XYZ
/// component.
pub(super) fn compare_dispatch_images(
    images: &SpecialisationImages,
    channel: usize,
) -> ImageComparisonResult {
    let (width, height, samples_per_pixel) =
        (images.width, images.height, images.samples_per_pixel);
    let num_pixels = width.checked_mul(height).unwrap_or(0) as usize;
    let expected_values = num_pixels
        .checked_mul(samples_per_pixel as usize)
        .and_then(|n| n.checked_mul(3));
    let non_finite_samples =
        count_non_finite(&images.generic_xyz) + count_non_finite(&images.specialised_xyz);
    let valid = num_pixels > 0
        && samples_per_pixel >= 2
        && non_finite_samples == 0
        && expected_values
            .is_some_and(|n| images.generic_xyz.len() == n && images.specialised_xyz.len() == n);
    if !valid {
        return ImageComparisonResult::invalid(
            width,
            height,
            (samples_per_pixel, samples_per_pixel),
            non_finite_samples,
        );
    }
    let scores: Vec<(f64, bool)> = (0..num_pixels)
        .map(|pixel| {
            pixel_specialisation_z_score(
                pixel,
                samples_per_pixel,
                (&images.generic_xyz, &images.specialised_xyz),
                channel,
            )
        })
        .collect();
    let z_grid: Vec<f64> = scores.iter().map(|&(z, _)| z).collect();
    let stochastic_pixels = scores.iter().filter(|&&(_, stochastic)| stochastic).count();

    let mut mean_z_sum = 0.0f64;
    let mut max_abs_z = 0.0f64;
    let mut max_abs_z_pixel = (0u32, 0u32);
    for (pixel, &z) in z_grid.iter().enumerate() {
        mean_z_sum += z;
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
        cpu_samples_per_pixel: samples_per_pixel,
        gpu_samples_per_pixel: samples_per_pixel,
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

/// One pixel's z-score between a GENERIC-pipeline and a specialised-pipeline sample set on
/// the XYZ component `channel`, from one Welford accumulator per sample set.
///
/// `xyz` is `(generic, specialised)`. Returns the z-score and whether the pixel is stochastic
/// ([`is_stochastic`]).
fn pixel_specialisation_z_score(
    pixel: usize,
    samples_per_pixel: u32,
    xyz: (&[f32], &[f32]),
    channel: usize,
) -> (f64, bool) {
    let (generic_xyz, specialised_xyz) = xyz;
    let mut generic_acc = Welford::default();
    let mut specialised_acc = Welford::default();
    for s in 0..samples_per_pixel as usize {
        let idx = (pixel * samples_per_pixel as usize + s) * 3 + channel;
        generic_acc.update(f64::from(generic_xyz[idx]));
        specialised_acc.update(f64::from(specialised_xyz[idx]));
    }
    (
        z_score(&generic_acc, &specialised_acc),
        is_stochastic(&generic_acc, &specialised_acc),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specialization_kind_comparison_rejects_an_x_only_error() {
        let mut images = SpecialisationImages {
            width: 4,
            height: 4,
            samples_per_pixel: 2,
            generic_xyz: vec![1.0; 4 * 4 * 2 * 3],
            specialised_xyz: vec![1.0; 4 * 4 * 2 * 3],
        };
        assert!(
            [0, 1, 2]
                .into_iter()
                .all(|c| compare_dispatch_images(&images, c).passed())
        );
        for xyz in images.specialised_xyz.as_chunks_mut::<3>().0 {
            xyz[0] = 2.0;
        }
        let verdicts = [0, 1, 2].map(|c| compare_dispatch_images(&images, c).passed());
        assert_eq!(verdicts, [false, true, true]);
    }
}
