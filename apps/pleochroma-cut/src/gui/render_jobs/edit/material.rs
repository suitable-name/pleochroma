//! Changing a queued job's material: the base material re-resolved field by field.
//!
//! Every step goes through the live functions (`find_material`,
//! `material_for_measured_stone`, `MaterialInclusions::of_material`), so a job whose material changed
//! shows what the same stone shows in the viewport with that material chosen.

use crate::bridge::render_thread::RenderContext;
use pleochroma::{
    optics::{fluorescence::Fluorescence, materials::GemMaterial, zoning::ZonedAbsorption},
    render_setup::{
        find_material, material_for_measured_stone, measure_model_width,
        stone_width_for_scale,
    },
};
use pleochroma_net::scene::material_inclusions::MaterialInclusions;
use pleochroma_render_jobs::{
    RenderJobFile,
    edit::{JobEdit, MaterialEdit},
};
use std::sync::Arc;

/// The materials a job can change to, as the window has them now. Cheap to clone, usable on
/// any thread.
#[derive(Debug, Clone)]
pub(in crate::gui) struct JobMaterials {
    custom: Arc<Vec<GemMaterial>>,
    physics: Arc<Vec<String>>,
    emitters: Arc<Vec<(String, Arc<Fluorescence>)>>,
}

impl JobMaterials {
    /// The materials `ctx` holds.
    #[must_use]
    pub(in crate::gui) fn of(ctx: &RenderContext) -> Self {
        Self {
            custom: Arc::clone(&ctx.custom_materials),
            physics: Arc::clone(&ctx.custom_material_physics),
            emitters: Arc::clone(&ctx.custom_material_fluorescence),
        }
    }

    /// Built-in names plus the custom materials, in the Stone tab's order.
    #[must_use]
    pub(in crate::gui) fn names(&self) -> Vec<String> {
        pleochroma_editor::material::render_material_options(&self.custom)
    }
}

/// What a job takes from a new material.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::gui) struct MaterialChange {
    /// The new base material, sized for the job's stone, without its zones.
    pub material: GemMaterial,
    /// The new material's own zones; `None` for no zones.
    pub zoning: Option<ZonedAbsorption>,
    /// The new value of `scene.effects.material_inclusions`; `None` leaves the record as it is
    /// (a Ray-Traced job, or no inclusions before and after). A material without inclusions on a
    /// job that had some is an empty record, which the edit reads as "none".
    pub material_inclusions: Option<MaterialInclusions>,
    /// The emitters of a physics custom material; empty for every other material.
    pub fluorescence: Fluorescence,
}

/// Re-resolves the material `name` for `job`, field by field.
///
/// - The base material is looked up by name among the built-in presets and the custom
///   materials; a missing one is refused.
/// - The stone width is read back from the job's old material and sized again with the new
///   material's unit.
/// - The edge rounding is kept; haze and crystal axes are the new material's own.
/// - Zones are the new material's own.
/// - Light sources of the material's own come from a physics custom material only.
///
/// # Errors
///
/// A sentence when `name` is neither a built-in preset nor a saved custom material.
pub(in crate::gui) fn resolve_job_material(
    materials: &JobMaterials,
    job: &RenderJobFile,
    name: &str,
) -> Result<MaterialChange, String> {
    let base = find_material(&materials.custom, name).cloned().ok_or_else(|| {
        format!(
            "'{}' is not a built-in preset or a saved custom material, so the job cannot use it.",
            name.trim()
        )
    })?;
    let mut material = sized_for_job(base, job);
    let fluorescence = physics_fluorescence(materials, &material.name);
    let material_inclusions = inclusions_change(job, &material);
    let zoning = material.zoning.take();
    Ok(MaterialChange {
        material,
        zoning,
        material_inclusions,
        fluorescence,
    })
}

/// `base` sized for the job's stone: the old material's width read back, then applied with the
/// new material's own unit, and the old edge rounding kept.
fn sized_for_job(base: GemMaterial, job: &RenderJobFile) -> GemMaterial {
    let old = &job.scene.material;
    let planes = &job.scene.planes;
    // The planes are measured once; the old and the new material read the same width.
    let model_width = measure_model_width(planes);
    let width_mm =
        stone_width_for_scale(old.absorption_unit, old.absorption_path_scale, model_width)
            .unwrap_or(0.0);
    let sized = material_for_measured_stone(base, width_mm, model_width, None);
    if old.edge_rounding_radius > 0.0 {
        sized.with_edge_rounding(old.edge_rounding_radius)
    } else {
        sized
    }
}

/// The emitters of the custom physics material `name`; empty for any other material.
fn physics_fluorescence(materials: &JobMaterials, name: &str) -> Fluorescence {
    let physics = materials
        .physics
        .iter()
        .any(|listed| listed.eq_ignore_ascii_case(name));
    if !physics {
        return Fluorescence::default();
    }
    materials
        .emitters
        .iter()
        .find(|(listed, _)| listed.eq_ignore_ascii_case(name))
        .map_or_else(Fluorescence::default, |(_, emitters)| {
            Fluorescence::clone(emitters)
        })
}

/// The `effects.material_inclusions` the job takes with `material`; see
/// [`MaterialChange::material_inclusions`].
fn inclusions_change(job: &RenderJobFile, material: &GemMaterial) -> Option<MaterialInclusions> {
    if job.engine.is_ray() {
        return None;
    }
    MaterialInclusions::of_material(material).or_else(|| {
        job.scene
            .effects
            .material_inclusions
            .is_some()
            .then(empty_inclusions)
    })
}

/// A record with no families and no structure: the edit reads it as "no inclusions".
const fn empty_inclusions() -> MaterialInclusions {
    MaterialInclusions {
        families: Vec::new(),
        structure: None,
    }
}

/// The [`JobEdit`] fields a material change sets: material, zoning, inclusions, `fluorescence`.
pub(in crate::gui) fn material_edit(change: MaterialChange) -> JobEdit {
    JobEdit {
        material: Some(MaterialEdit {
            material: change.material,
            zoning: change.zoning,
        }),
        effects_material_inclusions: change.material_inclusions,
        fluorescence: Some(change.fluorescence),
        ..JobEdit::default()
    }
}
