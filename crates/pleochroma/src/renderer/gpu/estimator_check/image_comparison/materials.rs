//! Tier 3 image comparison entry points of one material under the default Daylight rig:
//! the isotropic, uniaxial, biaxial, scattering, absorption and zoned checks. All of them
//! go through [`super::run_image_comparison_for`].

use super::{ImageComparisonResult, run_image_comparison_for};
use crate::{
    optics::{materials::GemMaterial, raytracer::LightingPreset},
    renderer::gpu::self_check_error::SelfCheck,
};

use super::super::{
    alexandrite_material, bruted_girdle_finishes, quartz_material, round_brilliant_planes,
    rutile_material, tanzanite_material, tier3_material, topaz_material, tourmaline_material,
    zircon_material,
};

/// Runs the image comparison check against the CPU reference.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &tier3_material(), &[], LightingPreset::Daylight)
}

/// Runs the image comparison zircon check against the CPU reference.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_zircon(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &zircon_material(), &[], LightingPreset::Daylight)
}

/// Runs the image comparison tourmaline check against the CPU reference.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_tourmaline(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &tourmaline_material(), &[], LightingPreset::Daylight)
}

/// Quartz: a built-in whose extraordinary ray disperses with a genuine independent
/// curve (`uniaxial_extraordinary_dispersion.is_some()`; Amethyst, Citrine and Rutile
/// set it too).
///
/// Rather than the constant-offset approximation the other uniaxial materials here use,
/// this exercises `has_extraordinary_dispersion != 0` through the real megakernel
/// dispatch -- see [`super::super::quartz_material`]'s doc comment.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_quartz(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &quartz_material(), &[], LightingPreset::Daylight)
}

/// Rutile: full uniaxial Fresnel (Lekner 1991), Tier 3.
///
/// See [`super::super::rutile_material`]'s own doc comment for why this is the strongest
/// single end-to-end CPU-vs-GPU check the closed-form uniaxial solve's WGSL mirror has.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_rutile(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &rutile_material(), &[], LightingPreset::Daylight)
}

/// Exit-event spectral splitting, Tier 3: Synthetic Moissanite.
///
/// The strongest single end-to-end CPU-vs-GPU check the WGSL exit-event splitting port
/// has: a real 57-facet Standard Round Brilliant with every facet polished, so refractive
/// non-TIR-only paths dominate -- exactly where a companion channel's own Snell
/// direction is most likely to diverge from the hero's. Synthetic Moissanite's
/// `birefringence_delta = +0.0415` combined with its high Abbe dispersion makes that
/// divergence large and common, under the analytic studio lighting rig every other
/// Tier 3 scene in this module uses.
///
/// # Panics
///
/// Panics if `"Synthetic Moissanite"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_synthetic_moissanite(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    // Bare built-in on purpose (scale 1.0, no `material_for_stone`): this compares CPU
    // against GPU on the same material, so only parity matters, not the render's color scale.
    let material = GemMaterial::by_name("Synthetic Moissanite")
        .expect("\"Synthetic Moissanite\" is a built-in material in GemMaterial::all_materials()");
    run_image_comparison_for(ctx, &material, &[], LightingPreset::Daylight)
}

/// Runs the image comparison alexandrite check against the CPU reference.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_alexandrite(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &alexandrite_material(), &[], LightingPreset::Daylight)
}

/// Runs the image comparison topaz check against the CPU reference.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_topaz(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &topaz_material(), &[], LightingPreset::Daylight)
}

/// Runs the image comparison tanzanite check against the CPU reference.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_tanzanite(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &tanzanite_material(), &[], LightingPreset::Daylight)
}

/// Tier 3 statistical image comparison on a scene with a frosted girdle.
///
/// GPU mirror of `tests/raytracer_tests/material_equivalence_finish.rs`'s
/// `frosted_girdle_changes_face_up_appearance_measurably`, compared statistically
/// (variance-scaled z-score, connected-component clustering) rather than against a
/// polished CPU baseline. Diamond, girdle band bruted via [`bruted_girdle_finishes`].
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_frosted_girdle(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    let num_planes = round_brilliant_planes().len();
    let finishes = bruted_girdle_finishes(num_planes);
    run_image_comparison_for(ctx, &material, &finishes, LightingPreset::Daylight)
}

/// Tier 3 statistical image comparison on a scene with Henyey-Greenstein scattering.
///
/// A forward-biased (`g = 0.3`) scattering medium (`sigma_s = 1.5`) on built-in Ruby, whose
/// chromatic absorption and scattering are both active, so `sigma_t_k` differs per channel.
/// GPU mirror of the scene of `scattering_measurably_changes_face_up_appearance` in
/// `optics::raytracer::scattering::tests`, compared statistically rather than against a
/// clear-stone CPU baseline.
///
/// # Panics
///
/// Panics if `"Ruby"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_scattering(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Ruby")
        .expect("\"Ruby\" is a built-in material in GemMaterial::all_materials()")
        .with_scattering(1.5, 0.3);
    run_image_comparison_for(ctx, &material, &[], LightingPreset::Daylight)
}

/// Tier 3 statistical image comparison of the biaxial inclusion-scattering path.
///
/// The scatter block of `spectral_transport.wgsl` mirrors its absorption block: a biaxial
/// material's scattering alphas come from `biaxial_eigen_polarizations` and
/// `pleochroic_channel_alpha_biaxial`, not the uniaxial approximation of
/// `channel_absorption_alphas`. Alexandrite ([`super::super::alexandrite_material`], biaxial with a
/// populated `beta_ray` band) with scattering is the biaxial counterpart of
/// [`run_image_comparison_scattering`]'s uniaxial Ruby, so the `is_biaxial && has_beta_ray`
/// path is reached.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_biaxial_scattering(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = alexandrite_material().with_scattering(1.5, 0.3);
    run_image_comparison_for(ctx, &material, &[], LightingPreset::Daylight)
}

/// Tier 3 statistical image comparison on a scene with a nonzero `edge_rounding_radius`.
///
/// GPU mirror of the scene of
/// `intersect::edge_rounding_tests::edge_rounding_measurably_changes_face_up_appearance`,
/// compared statistically against the CPU tracer rather than against its sharp-edge baseline.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_edge_rounding(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()")
        .with_edge_rounding(0.02);
    run_image_comparison_for(ctx, &material, &[], LightingPreset::Daylight)
}

/// Tier 3 statistical image comparison on a
/// colored (chromatically absorbing) stone at a non-1.0 `absorption_path_scale`.
///
/// Ruby (built-in chromatic Beer-Lambert absorption, exactly what
/// `absorption_path_scale` multiplies the path length before) at `scale = 3.0` --
/// large enough that a scale/no-scale mismatch between the CPU and WGSL mirrors would
/// show up as a strong, whole-image color/brightness bias, not just isolated pixels.
///
/// # Panics
///
/// Panics if `"Ruby"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_absorption_path_scale(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Ruby")
        .expect("\"Ruby\" is a built-in material in GemMaterial::all_materials()")
        .with_absorption_path_scale(3.0);
    run_image_comparison_for(ctx, &material, &[], LightingPreset::Daylight)
}

/// Tier 3 statistical image comparison of a ZONED stone.
///
/// The CPU tracer's zoned absorption (`optics::raytracer::zoned`) against the megakernel's zone
/// kernels (`shaders/zoning/*.wgsl`), through the same disjoint-sample-range z-score criteria as
/// every other Tier 3 check ([`ImageComparisonResult::passed`]). A whole-image color bias
/// from a wrong zone length, boundary, frame or per-zone alpha shows up as a clustered
/// failure.
///
/// See [`crate::renderer::gpu::zoned_cases::ZonedImageCase`] for the stones; the soft cases
/// are the ones that decide whether `GPU_SOFT_SUBDIV` may be lowered.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_zoned(
    ctx: &crate::renderer::gpu::GpuContext,
    case: crate::renderer::gpu::zoned_cases::ZonedImageCase,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_for(ctx, &case.material(), &[], LightingPreset::Daylight)
}
