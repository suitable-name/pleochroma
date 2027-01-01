//! The host material the color picker solves against: the material the form's current optics
//! describe.

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::material::ColorMode;

use crate::material_editor::{
    dispersion::model_from_save_json,
    form::{
        CUSTOM_KEEP_COLOR_INDEX, MaterialForm, absorption_rgb_for_color_index, apply_classification,
    },
};

/// The material the form's current optics describe: the host the color picker seeds its rows
/// and solves against.
///
/// The construction is the save's: a usable dispersion model gives the curve (the plain
/// numbers otherwise), the color recipe's fallback or the chosen swatch gives the body color,
/// and the crystal system, optical character and biaxial delta come from the form's combo
/// indices. Unlike [`resolve_material_save`](super::save::resolve_material_save) an unusable
/// model falls back to the plain path and the bands and render-physics sections are not
/// applied: only the optics the picker reads are built.
#[must_use]
pub fn host_material(form: &MaterialForm) -> GemMaterial {
    let name = form.name.trim();
    let model = model_from_save_json(&form.dispersion_model_json)
        .ok()
        .flatten();
    let (ri, dispersion) = model
        .as_ref()
        .map_or((form.refractive_index, form.dispersion), |model| {
            (model.n_d(), model.delta_f_c())
        });
    let color = host_color(form);
    let mut material = model.map_or_else(
        || GemMaterial::new_custom(name, ri, dispersion, form.birefringence, color),
        |model| GemMaterial::new_custom_with_dispersion(name, model, form.birefringence, color),
    );
    apply_classification(&mut material, form);
    material
}

/// The body color triple the form's color section shows: the recipe's fallback color with the
/// chosen swatch applied, or the swatch's own triple (none for the keep swatch).
fn host_color(form: &MaterialForm) -> [f32; 3] {
    match ColorMode::from_json(form.color_recipe_json.trim()) {
        Some(mut mode) => {
            if form.color_index != CUSTOM_KEEP_COLOR_INDEX {
                mode.set_fantasy_rgb(absorption_rgb_for_color_index(form.color_index));
            }
            mode.fallback_rgb()
        }
        None if form.color_index == CUSTOM_KEEP_COLOR_INDEX => [0.0; 3],
        None => absorption_rgb_for_color_index(form.color_index),
    }
}
