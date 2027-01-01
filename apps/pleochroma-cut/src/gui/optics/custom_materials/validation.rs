//! Recognize a stored material before presenting editable approximations of its fields.

use pleochroma::optics::{
    inclusions::{Family, MAX_FAMILIES},
    materials::variants::MAX_VARIANT_BANDS,
};
use pleochroma_cut_core::{
    material::{
        ColorMode, LibraryMaterial, absorption_bands_from_json, absorption_ray_bands_from_json,
        crystal_system_from_name, custom_structure_from_json, custom_structure_to_json,
        optical_character_from_name, per_axis_dispersion_from_json, per_axis_dispersion_to_json,
    },
    native::{dispersion_model_from_json, dispersion_model_to_json},
};
use pleochroma_vault::model::material::CustomMaterialRow;

use super::super::crystal_optics::gem_material_from_row;
pub(super) use pleochroma_cut_core::material::pattern::known_keys;

fn usable_families(json: &str) -> bool {
    serde_json::from_str::<Vec<Family>>(json).is_ok_and(|families| {
        families.len() <= MAX_FAMILIES
            && families
                .iter()
                .all(|family| [0, 1, 2, 4].contains(&family.p))
            && serde_json::to_string(&families).is_ok_and(|known| known_keys(json, &known))
    })
}

pub(super) fn usable_structure(json: &str) -> bool {
    custom_structure_from_json(json)
        .and_then(|value| custom_structure_to_json(&value))
        .is_some_and(|known| known_keys(json, &known))
}

fn usable_color_recipe(json: &str) -> bool {
    let Some(mode) = ColorMode::from_json(json) else {
        return false;
    };
    mode.try_to_json()
        .is_ok_and(|known| known_keys(json, &known))
        || mode
            .last_recipe
            .as_ref()
            .and_then(|recipe| serde_json::to_string(recipe).ok())
            .is_some_and(|known| known_keys(json, &known))
}

/// Whether a stored gem text can be edited without a loss. Blank text and an empty table hold
/// nothing, so there is nothing to lose.
fn usable_gem_data(json: &str) -> bool {
    json.trim().is_empty()
        || serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(json)
            .is_ok_and(|table| table.is_empty())
        || LibraryMaterial::decode_gem_data(json)
            .and_then(|table| LibraryMaterial::encode_gem_data(&table))
            .is_some_and(|known| known_keys(json, &known))
}

pub(super) fn validate_stored_material(row: &CustomMaterialRow) -> Result<(), String> {
    let check = |field, valid| {
        if valid {
            Ok(())
        } else {
            Err(format!(
                "The stored {field} of '{}' cannot be edited by this version.",
                row.name
            ))
        }
    };
    check(
        "crystal system",
        row.crystal_system
            .as_deref()
            .is_none_or(|name| crystal_system_from_name(name).is_some()),
    )?;
    check(
        "optical character",
        row.optical_character
            .as_deref()
            .is_none_or(|name| optical_character_from_name(name).is_some()),
    )?;
    check(
        "color recipe",
        row.color_recipe_json
            .as_deref()
            .is_none_or(usable_color_recipe),
    )?;
    check(
        "dispersion model",
        row.dispersion_model_json.as_deref().is_none_or(|json| {
            dispersion_model_from_json(json)
                .is_some_and(|model| known_keys(json, &dispersion_model_to_json(&model)))
        }),
    )?;
    check(
        "per-axis curves",
        row.per_axis_dispersion_json.as_deref().is_none_or(|json| {
            per_axis_dispersion_from_json(json)
                .and_then(|curves| per_axis_dispersion_to_json(&curves))
                .is_some_and(|known| known_keys(json, &known))
        }),
    )?;
    check(
        "inclusion families",
        row.inclusion_families_json
            .as_deref()
            .is_none_or(usable_families),
    )?;
    check(
        "play-of-color structure",
        row.structure_json.as_deref().is_none_or(usable_structure),
    )?;
    check(
        "gem data",
        row.gem_data_json.as_deref().is_none_or(usable_gem_data),
    )?;
    check(
        "absorption bands",
        row.absorption_bands_json.as_deref().is_none_or(|json| {
            absorption_bands_from_json(json).is_some_and(|rows| rows.len() <= MAX_VARIANT_BANDS)
                || absorption_ray_bands_from_json(json).is_some_and(|rays| {
                    rays.fits(gem_material_from_row(row).optical_character)
                        && rays.o.len() <= MAX_VARIANT_BANDS
                        && rays.e.len() <= MAX_VARIANT_BANDS
                        && rays
                            .beta
                            .as_ref()
                            .is_none_or(|bands| bands.len() <= MAX_VARIANT_BANDS)
                        && pleochroma_cut_core::material::absorption_ray_bands_to_json(&rays)
                            .is_some_and(|known| known_keys(json, &known))
                })
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::usable_gem_data;

    #[test]
    fn gem_text_that_would_be_lost_is_still_refused() {
        for (text, usable) in [
            ("not json", false),
            ("[]", false),
            ("null", false),
            (r#"{"mohs":[7.0,8.0]}"#, true),
            (r#"{"future_key":"kept"}"#, true),
            (r#"{"mohs":"hard"}"#, true),
        ] {
            assert_eq!(usable_gem_data(text), usable, "{text}");
        }
    }
}
