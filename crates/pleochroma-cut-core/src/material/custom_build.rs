//! The one build order of a custom material from stored data.
//!
//! A custom material is stored twice: as a row of the design library
//! ([`super::LibraryMaterial::gem_material`]) and as the snapshot a design file carries
//! (`native::gem_material_from_custom_snapshot`). Each source reads its own form (JSON texts and
//! `f32` fields, or DTOs and `f64` fields), makes its numbers safe in its own way and decides in
//! its own way whether a physics recipe applies. What is left is the same for both and happens
//! here, in [`CustomBuild::build`]: the stored crystal optics, the biaxial delta, the body color,
//! the default orientation and the render-physics data.
//!
//! The two sources still differ in how they read their data (which numbers the optic-sign rule
//! sees, when a recipe counts as active, how unusable band rows are treated). Each of those is a
//! field of [`CustomBuild`] that its adapter fills in its own way, with a comment that names the
//! difference. What a stored biaxial delta and a biaxial birefringence become is one rule for
//! both, here.

use super::{
    CustomStructure, PER_MM_PATH_SCALE, PerAxisDispersion, RayBandRows, is_biaxial,
    with_custom_physics, with_custom_structure, with_default_orientation, with_library_bands,
    with_library_ray_bands,
};
use crate::crystal_axis::CrystalOrientation;
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    dispersion::DispersionModel,
    inclusions::Family,
    materials::{CrystalSystem, GemMaterial, OpticalCharacter},
};

/// What a stored custom material hands to [`CustomBuild::build`]: the base material and every
/// stored choice, already in the types the build needs.
pub struct CustomBuild {
    /// The material `GemMaterial::new_custom` or `GemMaterial::new_custom_with_dispersion` built
    /// from the stored numbers ([`custom_base`]), after the source made the numbers safe.
    pub base: GemMaterial,
    /// The stored crystal system, `None` to keep what the base infers.
    pub crystal_system: Option<CrystalSystem>,
    /// The optical character: the stored name when it parses, otherwise the one the optic-sign
    /// rule picks from the stored delta, or `None` to keep what the base infers. Each source
    /// applies the rule to its own numbers (a row to the safe `f32` values widened, a file to the
    /// stored `f64` values), so the choice is made before this point.
    pub optical_character: Option<OpticalCharacter>,
    /// The stored `n_beta - n_alpha`, passed only when the optic-sign rule
    /// (`biaxial_character_from_deltas`) accepts it for the source's own numbers. It reaches the
    /// material only when the optical character is biaxial, so the tracer never sees a biaxial
    /// stone whose delta its birefringence cannot hold.
    pub biaxial_delta: Option<f32>,
    /// The tensor of an active physics recipe, which colors the stone instead of the bands. Each
    /// source decides for itself whether a recipe is active (a row asks the color mode, a file
    /// also knows an edited top-level color).
    pub physics_tensor: Option<AbsorptionTensor>,
    /// The per-ray rows, used only when they fit the optical character the material ends up
    /// with.
    pub ray_bands: Option<RayBandRows>,
    /// The seven-band rows, used when neither a recipe nor fitting per-ray rows apply. Each
    /// source reads them by its own rule (a row refuses a list with one unusable row, a file
    /// drops the unusable rows).
    pub bands: Option<Vec<[f32; 3]>>,
    /// The default crystal-axis orientation, `None` for the material's built-in axis.
    pub orientation: Option<CrystalOrientation>,
    /// The per-axis dispersion curves.
    pub per_axis: Option<PerAxisDispersion>,
    /// The inclusion families in the crystal frame.
    pub families: Option<Vec<Family>>,
    /// The play-of-color structure.
    pub structure: Option<CustomStructure>,
}

/// The base material of a stored custom material: the curve `curve` when the source has a usable
/// dispersion model, otherwise the Cauchy fit of `mean_ri` and `dispersion` that
/// `GemMaterial::new_custom` builds.
///
/// The numbers must already be safe for the source they came from.
#[must_use]
pub fn custom_base(
    name: &str,
    curve: Option<DispersionModel>,
    mean_ri: f32,
    dispersion: f32,
    birefringence: f32,
    color: [f32; 3],
) -> GemMaterial {
    curve.map_or_else(
        || GemMaterial::new_custom(name, mean_ri, dispersion, birefringence, color),
        |model| GemMaterial::new_custom_with_dispersion(name, model, birefringence, color),
    )
}

/// Drops every third (beta) band set of a `material` that is not a biaxial host carrying its
/// beta-alpha offset, the color zones included; the other two sets stay.
///
/// The tracers read a beta set only on such a host and `GemMaterial::validate` refuses it
/// elsewhere. A stored material can name a biaxial character without a usable offset, or hold
/// a recipe with three directions on a uniaxial one.
pub fn drop_beta_without_host(material: &mut GemMaterial) {
    if material.biaxial_delta_beta_alpha.is_some() {
        return;
    }
    let mut dropped = material.absorption.beta_ray.take().is_some();
    if let Some(zoning) = material.zoning.as_mut() {
        dropped |= zoning.base.tensor.beta_ray.take().is_some();
        for zone in &mut zoning.zones {
            dropped |= zone.absorption.tensor.beta_ray.take().is_some();
        }
    }
    if dropped {
        tracing::warn!(
            name = material.name.as_str(),
            "a custom material's third (beta) band set has no biaxial host; it is dropped"
        );
    }
}

/// `material` colored by the first choice that applies: an active physics recipe, then per-ray
/// rows that fit the material's optical character, then the seven-band rows, else the color
/// the material already has.
///
/// The recipe is tried first and replaces the bands instead of coloring over them. Any band
/// color also sets the absorption tensor, its unit, the zoning and the path scale, and a recipe
/// sets all four again (`GemMaterial::with_chromophore_absorption` the first three, the path
/// scale of every per-millimetre color the last), so a recipe over bands and a recipe alone give
/// the same material.
fn apply_color(
    material: GemMaterial,
    physics: Option<AbsorptionTensor>,
    rays: Option<RayBandRows>,
    bands: Option<Vec<[f32; 3]>>,
) -> GemMaterial {
    if let Some(tensor) = physics {
        // Physics bands are per millimetre (`with_chromophore_absorption` tags them so), and take
        // the path scale of every other per-millimetre color.
        let mut material = material.with_chromophore_absorption(tensor);
        material.absorption_path_scale = PER_MM_PATH_SCALE;
        material
    } else if let Some(rays) = rays.filter(|rays| rays.fits(material.optical_character)) {
        // Per-ray color of a material whose color depends on the direction. Rays that no longer
        // fit the material's optical character (after an edit) are ignored, so the color never
        // comes from the wrong number of directions.
        with_library_ray_bands(material, &rays)
    } else if let Some(rows) = bands {
        // The seven-band color replaces the triple's three bands.
        with_library_bands(material, &rows)
    } else {
        material
    }
}

impl CustomBuild {
    /// The [`GemMaterial`] the stored data describes.
    ///
    /// In this order: the stored crystal system and optical character replace what the base
    /// inferred; the biaxial delta stays only for a biaxial character, and a biaxial material
    /// holds the magnitude of its birefringence (`gamma - alpha`), whatever sign was stored; the
    /// color; the default orientation baked into the axes; then the per-axis curves and
    /// inclusion families (`with_custom_physics`) and the structure (`with_custom_structure`),
    /// which read the axes and the biaxial delta set before them. Last, a beta band set without
    /// a biaxial host is dropped ([`drop_beta_without_host`]).
    #[must_use]
    pub fn build(self) -> GemMaterial {
        let mut material = self.base;
        if let Some(system) = self.crystal_system {
            material.crystal_system = system;
        }
        if let Some(character) = self.optical_character {
            material.optical_character = character;
        }
        // The delta only means something for a biaxial character.
        let biaxial = is_biaxial(material.optical_character);
        material.biaxial_delta_beta_alpha = self.biaxial_delta.filter(|_| biaxial);
        if biaxial {
            // A biaxial spread is a magnitude: `gamma = alpha + birefringence_delta`.
            material.birefringence_delta = material.birefringence_delta.abs();
        }
        let material = apply_color(material, self.physics_tensor, self.ray_bands, self.bands);
        let material = with_default_orientation(material, self.orientation);
        let material = with_custom_physics(
            material,
            self.per_axis,
            self.families.as_deref(),
            self.orientation,
        );
        let mut material = with_custom_structure(material, self.structure.as_ref());
        drop_beta_without_host(&mut material);
        material
    }
}
