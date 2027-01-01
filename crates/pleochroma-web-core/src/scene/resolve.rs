//! The material and the finishes a [`SceneSpec`](super::SceneSpec) resolves to, as the desktop
//! resolves them (module doc of [`super`], steps 1 and 2).

use pleochroma::{
    geometry::{GpuFacetPlane, girdle::girdle_facet_finishes},
    optics::{
        materials::{AbsorptionUnit, GemMaterial},
        raytracer::FacetFinish,
    },
    render_setup::{apply_material_overrides, find_material, measure_model_width, needs_model_width},
};
use pleochroma_cut_core::MaterialSelection;
use pleochroma_editor::material_lookup::{
    EditorMaterialLookup, MaterialProblem, StoneMaterial, resolve_stone_material,
};

use super::{FinishSpec, MaterialSpec, MaterialSpecProblem, SceneError, orientation};

/// The linked design's material as the catalog resolves it.
///
/// `name` carries the selection's overrides at `width_mm`. A name no catalog lists falls back to
/// the selection's own typed refractive index (a design that names no material); `None` when
/// neither resolves, so the caller reports the unknown name.
#[must_use]
pub fn linked_override(
    name: &str,
    selection: &MaterialSelection,
    custom: &[GemMaterial],
    width_mm: f64,
) -> Option<GemMaterial> {
    linked_stone(name, selection, custom)
        .ok()
        .map(|material| material.rendered(width_mm))
}

/// [`linked_override`] before it is sized, with the reason when it does not resolve.
fn linked_stone(
    name: &str,
    selection: &MaterialSelection,
    custom: &[GemMaterial],
) -> Result<StoneMaterial, MaterialProblem> {
    let lookup = EditorMaterialLookup::new(custom);
    let named = MaterialSelection {
        name: Some(name.to_owned()),
        ..selection.clone()
    };
    // The schedule index is consulted only for a selection with neither a name nor a typed
    // index; both calls below have one of them, so NaN is never read.
    resolve_stone_material(&named, f64::NAN, &lookup).or_else(|first| {
        // Only an unlisted name is stood in for: an index the listed material cannot take
        // stays an error.
        if !matches!(first, MaterialProblem::NotInCatalog(_))
            || selection.refractive_index_override.is_none()
        {
            return Err(first);
        }
        let typed = MaterialSelection {
            name: None,
            ..selection.clone()
        };
        resolve_stone_material(&typed, f64::NAN, &lookup)
    })
}

/// Resolves the traced material for `spec` exactly as the desktop does -- see the module
/// doc comment, step 1.
///
/// # Errors
///
/// [`SceneError::UnknownMaterial`] when neither the linked override nor the name
/// resolves; [`SceneError::InvalidMaterial`] when the linked design's index override cannot
/// be applied to the material, or the resolved material fails `GemMaterial::validate`.
pub fn resolve_scene_material(
    spec: &MaterialSpec,
    planes: &[GpuFacetPlane],
) -> Result<GemMaterial, SceneError> {
    spec.validate().map_err(|problem| match problem {
        MaterialSpecProblem::Inclusions(message) => SceneError::InvalidMaterialInclusions(message),
        MaterialSpecProblem::Zoning(message) => SceneError::InvalidMaterialZoning(message),
    })?;
    if let Some(pattern) = spec
        .linked_design
        .as_ref()
        .and_then(|linked| linked.color_pattern_override.as_ref())
    {
        pleochroma_cut_core::material::pattern::apply_color_pattern(
            GemMaterial::diamond(),
            pattern,
            f64::from(spec.overrides.stone_width_mm),
        )
        .map_err(|error| SceneError::InvalidColorPattern(error.to_string()))?;
    }
    let custom = &spec.custom_materials;
    let linked = spec
        .linked_design
        .as_ref()
        .map(|linked| linked_stone(&spec.name, &linked.to_selection(), custom));
    // An index override the material cannot take is refused, never traced as the plain material.
    if let Some(Err(problem @ MaterialProblem::IndexDoesNotFit { .. })) = &linked {
        return Err(SceneError::InvalidMaterial(problem.to_string()));
    }
    let material_override = linked
        .and_then(Result::ok)
        .map(|material| material.rendered(f64::from(spec.overrides.stone_width_mm)));
    let base = material_override
        .or_else(|| find_material(custom, &spec.name).cloned())
        .ok_or_else(|| SceneError::UnknownMaterial {
            name: spec.name.clone(),
        })?;
    let overrides = orientation::with_baked_second_axis(spec.overrides.to_overrides(), &base);
    // The plane arrangement is measured for every material (`needs_model_width`): the
    // stone-size scale of its absorption depends on the design's model width, and the 7 mm
    // default width of an unsized stone applies to it too.
    let model_width = if needs_model_width(&base) {
        measure_model_width(planes)
    } else {
        None
    };
    let mut material = apply_material_overrides(base, &overrides, model_width);
    // The traced material's own silk and play-of-color, which `GemMaterial`'s `serde(skip)`
    // field dropped on the wire (the same by-name pick `find_material` makes). Before the
    // design's `EffectsSpec` (`OwnedScene::set_effects`), so a design's choice still wins.
    if let Some(inclusions) = custom
        .iter()
        .position(|m| m.name.eq_ignore_ascii_case(&spec.name))
        .and_then(|index| spec.custom_material_inclusions.get(index))
        .and_then(Option::as_ref)
    {
        material = material.with_inclusions(inclusions.to_set());
    }
    // A custom material's stored color zones (`GemMaterial::zoning` is `serde(skip)`, like its
    // inclusions). A linked design's own color pattern replaced them when it was applied above,
    // as on the page; without one the stored zones go back on.
    let pattern_overrides = spec
        .linked_design
        .as_ref()
        .is_some_and(|linked| linked.color_pattern_override.is_some());
    if !pattern_overrides
        && let Some(zoning) = custom
            .iter()
            .position(|m| m.name.eq_ignore_ascii_case(&spec.name))
            .and_then(|index| spec.custom_material_zoning.get(index))
            .and_then(Option::as_ref)
    {
        // The same assignments as `install_zoning`: the material becomes per-millimetre and its
        // plain absorption the base zone's.
        material.absorption = zoning.base.tensor.clone();
        material.absorption_unit = AbsorptionUnit::PerMm;
        material.zoning = Some(zoning.clone());
    }
    pleochroma_cut_core::material::pattern::follow_noted_pattern(&mut material);
    material
        .validate()
        .map_err(|problem| SceneError::InvalidMaterial(problem.to_string()))?;
    Ok(material)
}

/// The per-plane finishes for `spec` -- see the module doc comment, step 2.
///
/// # Errors
///
/// [`SceneError::TooManyFinishes`] for a [`FinishSpec::PerFacet`] list longer than the
/// plane list.
pub fn resolve_finishes(
    spec: &FinishSpec,
    planes: &[GpuFacetPlane],
) -> Result<Vec<FacetFinish>, SceneError> {
    match spec {
        FinishSpec::AllPolished => Ok(Vec::new()),
        FinishSpec::FrostedGirdle => Ok(girdle_facet_finishes(planes)),
        FinishSpec::PerFacet(frosted) => {
            if frosted.len() > planes.len() {
                return Err(SceneError::TooManyFinishes {
                    finishes: frosted.len(),
                    planes: planes.len(),
                });
            }
            Ok(frosted
                .iter()
                .map(|&f| {
                    if f {
                        FacetFinish::Frosted
                    } else {
                        FacetFinish::Polished
                    }
                })
                .collect())
        }
    }
}
