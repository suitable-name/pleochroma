//! The command line's changes to the job's stone: its material, color variant and color
//! pattern, and the metered exposure.

use crate::{materials::Catalogue, outcome::CliError};
use pleochroma::{
    optics::{
        inclusions::spec::{DEFAULT_DENSITY, InclusionSpec},
        materials::{
            MaterialLook,
            variants::{built_in_variants, material_slug},
        },
    },
    render_setup::{
        MaterialOverrides, apply_material_overrides, measure_model_width, stone_width_for_scale,
    },
};
use pleochroma_cut::gui::render_jobs::headless::material_with_typical_pattern;
use pleochroma_render_jobs::RenderJobFile;

/// Replaces the job's material with the built-in material `name` (any letter case), at the same
/// girdle width.
///
/// The width comes back from the job material's own scale and the design's measured width
/// ([`stone_width_for_scale`]); the new material is then sized as the app sizes a design's
/// material ([`apply_material_overrides`]), with its own crystal axis and no inclusions or edge
/// rounding. The job's design label names the new material too.
///
/// A material whose look is a design effect ([`MaterialLook`]: precious opal's play-of-color,
/// labradorite's schiller, moonstone's adularescence, white opal's milky body, labradorite's
/// translucent one) gets that effect in the job's scene when the job has none of it, as choosing
/// it in the Stone tab does.
///
/// # Errors
///
/// [`CliError::usage`] when `name` is not a built-in material (the message lists them),
/// [`CliError::design`] when the stone's width cannot be measured.
pub(super) fn apply_material(job: &mut RenderJobFile, name: &str) -> Result<(), CliError> {
    let catalogue = Catalogue::open(None, None)?;
    let Some(material) = catalogue.lookup_exact(name.trim()) else {
        return Err(CliError::usage(format!(
            "--material: {name:?} is not a built-in material. Available: {}",
            catalogue.names().join(", ")
        )));
    };
    let model_width = measure_model_width(&job.scene.planes);
    let old = &job.scene.material;
    let stone_width_mm =
        stone_width_for_scale(old.absorption_unit, old.absorption_path_scale, model_width)
            .ok_or_else(|| {
                CliError::design(format!(
                    "cannot size {} for the job's stone: its width cannot be measured",
                    material.name
                ))
            })?;
    let look = MaterialLook::of(&material.name);
    let overrides = MaterialOverrides {
        inclusion_sigma_s: look.haze_sigma_s.unwrap_or(0.0),
        c_axis_override: None,
        alpha_axis_override: None,
        edge_rounding_radius: 0.0,
        stone_width_mm,
    };
    job.design.material.clone_from(&material.name);
    job.scene.material = apply_material_overrides(material, &overrides, model_width);
    // The file's color zones belong to the old stone; the new material's own zones (a zoned
    // built-in such as Ametrine) go where the file keeps them.
    job.zoning = None;
    job.move_scene_zoning_to_file();
    let effects = &mut job.scene.effects;
    if effects.structure.is_none() {
        effects.structure = look.structure;
    }
    if effects.inclusions.is_none()
        && let Some(preset) = look.inclusion_preset
    {
        effects.inclusions = Some(InclusionSpec {
            preset: preset.to_owned(),
            density: DEFAULT_DENSITY,
            turn_deg: None,
            sheen: None,
            color: None,
        });
    }
    // After the effects: the format follows the content.
    job.format = pleochroma_render_jobs::job::format_for(job);
    Ok(())
}

/// Replaces the color of the job's material with its built-in color variant `key` (a full key
/// such as `ruby.thai`, or the part after the dot), at the same girdle width. After
/// `--material` the job's material is the new one, so its variants are the ones offered.
///
/// The job's material is already sized for its stone, so the variant is resized from the
/// material's own scale and the design's measured width
/// ([`pleochroma::optics::materials::GemMaterial::with_color_variant_resized`]).
///
/// # Errors
///
/// [`CliError::usage`] when the job's material is not a built-in one or has no variant `key`
/// (the message lists its keys), [`CliError::design`] when the stone's width cannot be measured.
pub(super) fn apply_color_variant(job: &mut RenderJobFile, key: &str) -> Result<(), CliError> {
    let name = job.scene.material.name.clone();
    let variants = built_in_variants(&name);
    if variants.is_empty() {
        return Err(CliError::usage(format!(
            "--color-variant: the job's material {name:?} is not a built-in material, so it \
             has no built-in color variants"
        )));
    }
    let wanted = key.trim().to_ascii_lowercase();
    let qualified = format!("{}.{wanted}", material_slug(&name));
    let Some(variant) = variants
        .iter()
        .find(|variant| variant.key == wanted || variant.key == qualified)
    else {
        let keys: Vec<&str> = variants
            .iter()
            .map(|variant| variant.key.as_str())
            .collect();
        return Err(CliError::usage(format!(
            "{name} has no color variant {key:?}; its variants are {}",
            keys.join(", ")
        )));
    };
    let model_width = measure_model_width(&job.scene.planes);
    let material = job
        .scene
        .material
        .clone()
        .with_color_variant_resized(variant, model_width)
        .ok_or_else(|| {
            CliError::design(format!(
                "cannot size color variant {} for the job's stone: its width cannot be measured",
                variant.key
            ))
        })?;
    job.scene.material = material;
    // The file's color zones belong to the old color.
    job.zoning = None;
    job.format = pleochroma_render_jobs::job::format_for(job);
    Ok(())
}

/// `--color-pattern`: the job's stone in the typical color pattern `label` of its material (after
/// `--material`, the new one), built and solved as the Color Pattern window does it
/// ([`material_with_typical_pattern`]). Only the color changes: the job's Crystal Axis, haze and
/// edge rounding stay. But a Watermelon or Reverse Watermelon also turns the Crystal Axis through
/// the table.
///
/// # Errors
///
/// [`CliError::usage`] when a color variant was asked for too (the pattern is built on the
/// material's own color), the material has no such pattern (the message lists its patterns) or a
/// color cannot be solved.
pub(super) fn apply_color_pattern(
    job: &mut RenderJobFile,
    label: &str,
    with_variant: bool,
) -> Result<(), CliError> {
    if with_variant {
        return Err(CliError::usage(
            "--color-pattern builds on the material's own color: give it without --color-variant",
        ));
    }
    job.scene.material =
        material_with_typical_pattern(&job.scene.material, &job.scene.planes, label)
            .map_err(CliError::usage)?;
    // The file's color zones belong to the old color; the pattern's zones go where the file
    // keeps them.
    job.zoning = None;
    job.move_scene_zoning_to_file();
    job.format = pleochroma_render_jobs::job::format_for(job);
    Ok(())
}

/// `--meter`: the job's exposure becomes the metered one, read as the compensation on top of
/// the lighting rig's light meter at the job's light pose, the exposure the app gives a live
/// view of the same lighting. A job lit by an HDR map keeps its exposure.
pub(super) fn apply_meter(job: &mut RenderJobFile) {
    if job.hdr.is_some() {
        return;
    }
    let scene = &mut job.scene;
    scene.exposure = pleochroma::optics::raytracer::metered_exposure(
        scene.exposure,
        scene.lighting_preset,
        scene.light_yaw,
        scene.light_pitch,
    );
}
