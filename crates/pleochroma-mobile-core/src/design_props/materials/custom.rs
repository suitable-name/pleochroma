//! The compact custom-material form.

use pleochroma::optics::materials::GemMaterial;
use pleochroma_web_core::custom_material::{
    BuiltCustomMaterial, CustomMaterialForm, build_custom_material,
};

use super::apply_selection;
use crate::app_state::AppState;

/// The compact custom-material form as typed (all fields text, as on the web).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomMaterialInput {
    /// The material's name.
    pub name: String,
    /// Refractive index (sodium D).
    pub ri: String,
    /// Dispersion, `n_F - n_C`; blank reads as 0.
    pub dispersion: String,
    /// Birefringence (signed); blank reads as 0.
    pub birefringence: String,
    /// Specific gravity for the carat estimate; blank means not recorded.
    pub specific_gravity: String,
    /// The color: an index into [`super::body_color_names`] (`0` is clear).
    pub color_index: i32,
}

/// Builds the material (and the snapshot a design file stores for it) the form describes.
///
/// # Errors
///
/// A sentence for a blank name, a name of a built-in material, or a number that is missing,
/// not a number or outside its range (the refractive index must lie between 1.30 and 3.20).
pub fn custom_material_from_form(
    form: &CustomMaterialInput,
) -> Result<BuiltCustomMaterial, String> {
    build_custom_material(&CustomMaterialForm {
        name: &form.name,
        ri: &form.ri,
        dispersion: &form.dispersion,
        birefringence: &form.birefringence,
        specific_gravity: &form.specific_gravity,
        color_index: form.color_index,
    })
}

/// Builds the custom material from `form`, adds it to the session's catalogue and makes
/// it the design's material (one undoable edit, no RI override so the new index shows).
///
/// # Errors
///
/// A sentence when the form is refused (see [`custom_material_from_form`]) or the editor
/// refuses the edit; the catalogue is left as it was then.
pub fn add_custom_material(
    state: &mut AppState,
    form: &CustomMaterialInput,
) -> Result<bool, String> {
    let built = custom_material_from_form(form)?;
    let name = built.material.name.clone();
    let previous: Option<(GemMaterial, Option<_>)> = state
        .props
        .find_custom(&name)
        .cloned()
        .map(|material| (material, state.props.snapshot_for(&name).cloned()));
    state
        .props
        .register_custom(built.material, Some(built.snapshot))?;

    let mut selection = state.session.design.material.clone();
    selection.name = Some(name.clone());
    selection.refractive_index_override = None;
    match apply_selection(state, selection) {
        Ok(changed) => {
            state.update_settings(|settings| settings.material_name = name);
            Ok(changed)
        }
        Err(message) => {
            // Put the catalogue back the way it was.
            state
                .props
                .custom_materials
                .retain(|gem| !gem.name.eq_ignore_ascii_case(&name));
            state
                .props
                .custom_snapshots
                .retain(|(known, _)| !known.eq_ignore_ascii_case(&name));
            if let Some((material, snapshot)) = previous {
                // Re-registering the previous entry cannot be refused: it was accepted before.
                let _ = state.props.register_custom(material, snapshot);
            }
            Err(message)
        }
    }
}
