//! Tier 3 image comparison entry points of a Diamond under the other lighting rigs (ISO
//! hemisphere, light tent, daylight dome, sun, ASET), the surface-glare scale and the tray
//! shadow and mirror. They go through the backdrop and shadow bodies of the parent module.

use super::{
    ImageComparisonResult, run_image_comparison_with_backdrop, run_image_comparison_with_shadow,
};
use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{BACKDROP_GREY, LightingPreset},
    },
    renderer::gpu::self_check_error::SelfCheck,
};

use super::super::{bruted_girdle_finishes, round_brilliant_planes};

/// Tier 3 statistical image comparison under the ISO hemisphere lighting model.
///
/// Diamond on the standard 57-facet Round Brilliant.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_iso_hemisphere(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    run_image_comparison_with_backdrop(
        ctx,
        &material,
        &[],
        LightingPreset::IsoHemisphere,
        (BACKDROP_GREY, 1.0),
    )
}

/// Tier 3 statistical image comparison under the Light tent + black cards model.
///
/// Diamond on the standard 57-facet Round Brilliant.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_light_tent(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    run_image_comparison_with_backdrop(
        ctx,
        &material,
        &[],
        LightingPreset::LightTent,
        (BACKDROP_GREY, 1.0),
    )
}

/// Tier 3 statistical image comparison under the sky-only Daylight dome model.
///
/// Diamond on the standard 57-facet Round Brilliant.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_daylight_dome(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    run_image_comparison_with_backdrop(
        ctx,
        &material,
        &[],
        LightingPreset::DaylightDome,
        (BACKDROP_GREY, 1.0),
    )
}

/// Tier 3 statistical image comparison under the Daylight sky + direct sun model.
///
/// A polished Diamond: the 0.27 degree sun disc is met only by exit directions, giving
/// deterministic facet flashes, since no NEE is possible at a specular interface.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_daylight_sun(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    run_image_comparison_with_backdrop(
        ctx,
        &material,
        &[],
        LightingPreset::DaylightSun,
        (BACKDROP_GREY, 1.0),
    )
}

/// Tier 3 statistical image comparison under the Daylight sky + direct sun model, frosted girdle.
///
/// A bruted (frosted) girdle: the frosted-exterior next-event-estimation toward the sun disc
/// and its MIS-weighted escape (`nee_contribution_frosted_exterior` on the CPU, the frosted
/// arm of the megakernel on the GPU) are both exercised, which a polished stone cannot do.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_daylight_sun_frosted_girdle(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    let num_planes = round_brilliant_planes().len();
    let finishes = bruted_girdle_finishes(num_planes);
    run_image_comparison_with_backdrop(
        ctx,
        &material,
        &finishes,
        LightingPreset::DaylightSun,
        (BACKDROP_GREY, 1.0),
    )
}

/// Tier 3 statistical image comparison under the ASET-style contrast view (narrow zone
/// bands, read from the wavelength inside the model).
///
/// Diamond on the standard 57-facet Round Brilliant.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_aset(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    run_image_comparison_with_backdrop(
        ctx,
        &material,
        &[],
        LightingPreset::Aset,
        (BACKDROP_GREY, 1.0),
    )
}

/// Tier 3 statistical image comparison of the surface-glare scale.
///
/// Diamond under the D65 daylight preset with the given `surface_glare` (`0.0..=1.0`)
/// applied to both the CPU tracer and the megakernel, so the first-surface reflection
/// branch is compared.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_surface_glare(
    ctx: &crate::renderer::gpu::GpuContext,
    surface_glare: f32,
) -> SelfCheck<ImageComparisonResult> {
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    run_image_comparison_with_backdrop(
        ctx,
        &material,
        &[],
        LightingPreset::Daylight,
        (BACKDROP_GREY, surface_glare),
    )
}

/// Compares a shadowed tray under the existing statistical frame thresholds.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_tray_shadow(
    ctx: &crate::renderer::gpu::GpuContext,
    map: &crate::optics::raytracer::environment::TrayShadowMap,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_with_shadow(
        ctx,
        &GemMaterial::diamond(),
        &[],
        LightingPreset::LightTent,
        (0.23, 1.0),
        Some(map),
        None,
    )
}

/// Compares a glossy tray under the existing statistical frame thresholds.
///
/// The tray is the Tray Reflection, with or without the Stone Shadow on the same plane; the
/// CPU path tracer's floor bounce and Rule M are compared against the megakernel's tray
/// variant.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_tray_mirror(
    ctx: &crate::renderer::gpu::GpuContext,
    mirror: crate::optics::raytracer::environment::TrayMirror,
    shadow: Option<&crate::optics::raytracer::environment::TrayShadowMap>,
) -> SelfCheck<ImageComparisonResult> {
    run_image_comparison_with_shadow(
        ctx,
        &GemMaterial::diamond(),
        &[],
        LightingPreset::LightTent,
        (0.23, 1.0),
        shadow,
        Some(mirror),
    )
}
