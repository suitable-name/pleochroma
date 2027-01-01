//! The render scene of the settings and the loaded design: the traced material and the spec.

use super::RenderSettings;
use crate::{
    custom_material_store::StoredCustomMaterial,
    scene::{
        DesignMaterialOverrides, FinishSpec, MaterialInclusionsSpec, MaterialSpec, SceneSpec,
        library_physics_color, planes_to_data, zoning_list_of,
    },
};
use pleochroma::{
    geometry::{GpuFacetPlane, facet_finishes_with_frosted},
    optics::{fluorescence::Fluorescence, materials::GemMaterial, raytracer::FacetFinish},
};
use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_editor::material_lookup::{MaterialSource, design_stone_material};

/// The material a render traces, decided like the desktop's viewport.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderMaterial {
    /// The traced material name.
    pub name: String,
    /// The exact index of a linked design whose material is only a typed refractive index.
    pub typed_index: Option<f64>,
    /// The design's overrides when linked.
    pub linked_design: Option<DesignMaterialOverrides>,
    /// The linked design's stone effects: its Crystal Axis and Second Axis win over the
    /// per-user setting ([`RenderSettings::material_overrides_for`]). `None` when not linked.
    pub linked_effects: Option<StoneRenderEffects>,
    /// The open design's effects: haze, frosted girdle and edge rounding apply linked or not;
    /// `None` without a design.
    pub design_effects: Option<StoneRenderEffects>,
    /// The stone width for the absorption scale (the design's girdle width when
    /// linked).
    pub stone_width_mm: f32,
}

impl RenderMaterial {
    /// The facet finishes: the girdle band frosted when the open design's frosted-girdle
    /// effect is on ([`Self::design_effects`]), every facet polished otherwise.
    #[must_use]
    pub const fn finish_spec(&self) -> FinishSpec {
        match self.design_effects {
            Some(StoneRenderEffects {
                girdle_frosted: true,
                ..
            }) => FinishSpec::FrostedGirdle,
            _ => FinishSpec::AllPolished,
        }
    }
}

/// The render material for `settings` and the loaded `design`.
///
/// While linked, the desktop's `sync_viewport_material_link` (the design's traced name from
/// `design_stone_material`, its RI/body-color overrides and its girdle width);
/// otherwise the header's material and the stone-width control.
///
/// # Errors
///
/// The sentence of the catalog's `MaterialProblem` when a linked design's material
/// resolves to nothing (the desktop suspends its render then).
pub fn render_material(
    settings: &RenderSettings,
    design: Option<&Design>,
    custom_materials: &[GemMaterial],
) -> Result<RenderMaterial, String> {
    match design {
        Some(design) if settings.link_material => {
            let material = design_stone_material(design, custom_materials)
                .map_err(|problem| problem.sentence())?;
            let typed_index = match material.source() {
                MaterialSource::Typed(index) => Some(*index),
                MaterialSource::Named(_) | MaterialSource::Guessed { .. } => None,
            };
            // f32 is the render settings' storage precision.
            let stone_width_mm =
                pleochroma::cast::f64_to_f32(design.girdle_diameter_mm.unwrap_or(0.0));
            Ok(RenderMaterial {
                name: material.name().to_owned(),
                typed_index,
                linked_design: Some(DesignMaterialOverrides::from_selection(&design.material)),
                linked_effects: Some(design.render_effects),
                design_effects: Some(design.render_effects),
                stone_width_mm,
            })
        }
        _ => Ok(RenderMaterial {
            name: settings.material.clone(),
            typed_index: None,
            linked_design: None,
            linked_effects: None,
            design_effects: design.map(|design| design.render_effects),
            stone_width_mm: settings.stone_width_mm,
        }),
    }
}

/// Everything besides the settings that a render scene needs.
pub struct SceneInputs<'a> {
    /// The stone's planes (the solved design's).
    pub planes: &'a [GpuFacetPlane],
    /// From [`render_material`].
    pub material: &'a RenderMaterial,
    /// The session's custom materials.
    pub custom_materials: &'a [GemMaterial],
    /// The library records of the custom materials: the traced material's physics color
    /// data comes from them. Empty for a caller that gives its scene the data itself.
    pub library: &'a [StoredCustomMaterial],
    /// Frame width.
    pub width: u32,
    /// Frame height.
    pub height: u32,
    /// The loaded HDR map's id when it lights this scene.
    pub hdr_id: Option<u64>,
}

/// The render scene for `settings` -- see the module doc comment.
#[must_use]
pub fn scene_spec(settings: &RenderSettings, inputs: &SceneInputs<'_>) -> SceneSpec {
    let material = inputs.material;
    let is_typed = material.typed_index.is_some();
    // A typed index is its own host. Omit aliases of its display name before making
    // either parallel material vector, so the receiver keeps the same material identity.
    let mut custom_materials = Vec::with_capacity(inputs.custom_materials.len());
    custom_materials.extend(
        inputs
            .custom_materials
            .iter()
            .filter(|gem| !(is_typed && gem.name.eq_ignore_ascii_case(&material.name)))
            .cloned(),
    );
    let physics_color = if is_typed {
        Fluorescence::default()
    } else {
        library_physics_color(inputs.library, &material.name)
    };
    SceneSpec {
        planes: planes_to_data(inputs.planes),
        finishes: inputs.material.finish_spec(),
        material: MaterialSpec {
            name: material.name.clone(),
            linked_design: material.linked_design.clone(),
            overrides: settings.material_overrides_for(material),
            // These parallel vectors restore the properties skipped by `GemMaterial`'s codec.
            custom_material_inclusions: MaterialInclusionsSpec::list_of(&custom_materials),
            custom_material_zoning: zoning_list_of(&custom_materials),
            custom_materials,
            physics_color,
        },
        camera: settings.camera_spec(),
        lighting: settings.lighting_spec(),
        max_bounces: settings.max_bounces,
        width: inputs.width,
        height: inputs.height,
        hdr_id: inputs.hdr_id,
    }
}

/// [`scene_spec`] for a design that authors frosting.
///
/// `frosted` lists the planes the design frosts (indices into `inputs.planes`, as
/// `Design::frosted_planes_from_solved` gives them). They are marked frosted on top of the
/// girdle band when the open design's frosted-girdle effect is on
/// ([`RenderMaterial::design_effects`]). The finishes travel as [`FinishSpec::PerFacet`],
/// which the Worker protocol already carries. An empty `frosted` is exactly [`scene_spec`].
#[must_use]
pub fn scene_spec_with_frosting(
    settings: &RenderSettings,
    inputs: &SceneInputs<'_>,
    frosted: &[u32],
) -> SceneSpec {
    let mut spec = scene_spec(settings, inputs);
    if !frosted.is_empty() {
        let girdle_frosted = inputs
            .material
            .design_effects
            .is_some_and(|effects| effects.girdle_frosted);
        let finishes = facet_finishes_with_frosted(inputs.planes, girdle_frosted, frosted);
        if !finishes.is_empty() {
            spec.finishes = FinishSpec::PerFacet(
                finishes
                    .iter()
                    .map(|finish| *finish == FacetFinish::Frosted)
                    .collect(),
            );
        }
    }
    spec
}
