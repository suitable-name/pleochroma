//! [`MaterialSpec`]: which material a scene traces, resolved the way the desktop resolves it,
//! and why a spec fails [`MaterialSpec::validate`].

use super::{DesignMaterialOverrides, MaterialInclusionsSpec, MaterialOverridesSpec};
use pleochroma::optics::{
    fluorescence::Fluorescence, materials::GemMaterial, zoning::ZonedAbsorption,
};
use serde::{Deserialize, Serialize};

/// Which material to trace, resolved the way the desktop resolves it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialSpec {
    /// The traced material name (the desktop's `RenderContext::material_name`): a
    /// catalogue name like `"Sapphire"`, or a custom material's name.
    pub name: String,
    /// The session's custom materials (the desktop's `custom_materials`), as built
    /// materials; they win over a built-in with the same name. A file's custom-material
    /// snapshot becomes one through [`super::CustomMaterialSpec::try_to_gem_material`].
    pub custom_materials: Vec<GemMaterial>,
    /// `Some` when the render is linked to the editor's design (the desktop's
    /// `material_override`): the material is then the catalog's `name` with
    /// these overrides applied (`StoneMaterial::rendered`).
    pub linked_design: Option<DesignMaterialOverrides>,
    /// The render-time material controls.
    pub overrides: MaterialOverridesSpec,
    /// The own silk families and play-of-color structure of the custom materials, parallel to
    /// [`Self::custom_materials`] (`GemMaterial::inclusions` is `serde(skip)`, so the built
    /// materials above arrive without them). Empty means "none"; otherwise the same length as
    /// `custom_materials` ([`Self::validate`]). Appended last in protocol v29.
    pub custom_material_inclusions: Vec<Option<MaterialInclusionsSpec>>,
    /// The stored color zones of the custom materials, parallel to [`Self::custom_materials`]
    /// (`GemMaterial::zoning` is `serde(skip)`; [`super::zoning_list_of`] builds the list). Empty
    /// means "none"; otherwise the same length as `custom_materials` ([`Self::validate`]). A
    /// linked design's own color pattern wins over a stored zoning.
    pub custom_material_zoning: Vec<Option<ZonedAbsorption>>,
    /// The physics color data of the traced material ([`Self::set_physics_color`]), which
    /// `custom_materials` cannot carry; empty for none. Appended last.
    pub physics_color: Fluorescence,
}

impl MaterialSpec {
    /// A plain catalogue material by name, nothing linked or overridden.
    #[must_use]
    pub fn catalogue(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            custom_materials: Vec::new(),
            linked_design: None,
            overrides: MaterialOverridesSpec::default(),
            custom_material_inclusions: Vec::new(),
            custom_material_zoning: Vec::new(),
            physics_color: Fluorescence::default(),
        }
    }
}

/// Why a [`MaterialSpec`] fails [`MaterialSpec::validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaterialSpecProblem {
    /// The custom materials' inclusion records are inconsistent or implausible.
    Inclusions(String),
    /// The custom materials' color zones are inconsistent or implausible.
    Zoning(String),
}

impl std::fmt::Display for MaterialSpecProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inclusions(message) => write!(f, "custom material inclusions: {message}"),
            Self::Zoning(message) => write!(f, "custom material zoning: {message}"),
        }
    }
}
