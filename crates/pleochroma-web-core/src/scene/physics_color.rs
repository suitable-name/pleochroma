//! The browser's one rule for a material's physics color data: what a scene carries to the
//! workers, which renderer refuses it and what the optical figures say about it.

use pleochroma::{
    optics::fluorescence::Fluorescence,
    renderer::{engine::EngineSpec, whitted::WhittedDecline},
};
use pleochroma_editor::material_editor::recipe_fluorescence;

use super::{MaterialSpec, SceneSpec};
use crate::custom_material_store::StoredCustomMaterial;

/// What a view of optical figures says for a material that glows: the figures leave the glow
/// out, the pictures trace it.
pub const GLOW_FIGURES_NOTE: &str =
    "Figures ignore the glow this material gives off under its own emission.";

/// The physics color data of the material `name`, from its record in the browser's `library`
/// (matched by name); empty for any other material.
#[must_use]
pub fn library_physics_color(library: &[StoredCustomMaterial], name: &str) -> Fluorescence {
    library
        .iter()
        .find(|stored| stored.record.name.eq_ignore_ascii_case(name))
        .and_then(|stored| recipe_fluorescence(stored.record.color_recipe_json.as_deref()))
        .unwrap_or_default()
}

/// [`GLOW_FIGURES_NOTE`] when the material of any of `names` glows.
#[must_use]
pub fn glow_figures_note<'a>(
    library: &[StoredCustomMaterial],
    names: impl IntoIterator<Item = &'a str>,
) -> Option<&'static str> {
    names
        .into_iter()
        .any(|name| !library_physics_color(library, name).is_empty())
        .then_some(GLOW_FIGURES_NOTE)
}

impl MaterialSpec {
    /// Carries the physics color data of the material `name` ([`library_physics_color`]). A
    /// caller that renames the traced material calls this again.
    pub fn set_physics_color(&mut self, library: &[StoredCustomMaterial], name: &str) {
        self.physics_color = library_physics_color(library, name);
    }
}

/// Why the Ray-Traced engine cannot draw `spec`; `None` for the Path-Traced engine and for a
/// scene it draws.
#[must_use]
pub fn ray_refusal_of_spec(engine: EngineSpec, spec: &SceneSpec) -> Option<WhittedDecline> {
    if !engine.is_ray() {
        return None;
    }
    if !spec.material.physics_color.is_empty() {
        return Some(WhittedDecline::Fluorescence);
    }
    (spec.hdr_id.is_none() && spec.lighting.preset().is_uv_lamp()).then_some(WhittedDecline::UvLamp)
}
