//! What a save carries over from the material the dialog was filled from, beyond the form.
//!
//! That is the color zones of a zoned built-in (Ametrine), whose pattern, zones and saved colors
//! stay when another material is replaced, and whether zones suit the saved optics.

use std::iter;

use pleochroma::optics::{
    absorption::AbsorptionTensor,
    materials::{GemMaterial, OpticalCharacter, variants::MAX_VARIANT_BANDS},
    zoning::ZonedAbsorption,
};
use pleochroma_cut_core::{
    material::{
        RayBandRows, absorption_bands_to_json, absorption_ray_bands_to_json, crystal_system_name,
        optical_character_name, pattern::rows_from_bands, per_axis_dispersion_of_material,
        per_axis_dispersion_to_json,
    },
    native::dispersion_model_to_json,
    rough_plan::zoned_plan::{decode_zoned, encode_zoned},
};

use crate::material_editor::{form::is_biaxial, record::LibraryMaterialRecord};

/// The refusal of a physics color on a material that has a color pattern or color zones.
pub const PHYSICS_WITH_PATTERN_SENTENCE: &str =
    "Remove the color pattern before saving a physics color.";

/// What a copy of a zoned built-in material starts from.
#[derive(Debug, Clone, PartialEq)]
pub struct ZonedBuiltIn {
    /// The built-in's optics as a library record, under the built-in's own name (which a save
    /// refuses, so the copy needs a new one).
    pub record: LibraryMaterialRecord,
    /// The built-in's color zones as a library stores them.
    pub zoning_json: String,
}

/// The source a copy of the built-in material `name` (ASCII case ignored) starts from, when
/// that built-in has color zones of its own; `None` for every other name.
///
/// # Errors
///
/// The sentence for the user when the zones cannot be written.
pub fn zoned_built_in(name: &str) -> Result<Option<ZonedBuiltIn>, String> {
    // `by_name` also matches substrings, so the name is compared again.
    let Some(material) =
        GemMaterial::by_name(name).filter(|material| material.name.eq_ignore_ascii_case(name))
    else {
        return Ok(None);
    };
    let Some(zoning) = material.zoning.as_ref() else {
        return Ok(None);
    };
    let zoning_json = encode_zoned(zoning).map_err(|error| {
        format!(
            "The color zones of '{}' cannot be copied: {error}",
            material.name
        )
    })?;
    Ok(Some(ZonedBuiltIn {
        record: record_of(&material, zoning),
        zoning_json,
    }))
}

/// The library record of `material`'s optics; the band column holds the base zone's color
/// where the column can hold it.
fn record_of(material: &GemMaterial, zoning: &ZonedAbsorption) -> LibraryMaterialRecord {
    LibraryMaterialRecord {
        name: material.name.clone(),
        refractive_index: material.dispersion.n_d(),
        dispersion: material.dispersion.delta_f_c(),
        birefringence: material.birefringence_delta,
        crystal_system: Some(crystal_system_name(material.crystal_system).to_owned()),
        optical_character: Some(optical_character_name(material.optical_character).to_owned()),
        biaxial_delta_beta_alpha: material.biaxial_delta_beta_alpha,
        per_axis_dispersion_json: per_axis_dispersion_of_material(material)
            .and_then(|curves| per_axis_dispersion_to_json(&curves)),
        dispersion_model_json: Some(dispersion_model_to_json(&material.dispersion)),
        absorption_bands_json: band_column(&zoning.base.tensor),
        ..LibraryMaterialRecord::default()
    }
}

/// The band column that holds `tensor`, or `None` when the column cannot hold it unchanged in
/// shape.
fn band_column(tensor: &AbsorptionTensor) -> Option<String> {
    let fits = |len: usize| len <= MAX_VARIANT_BANDS;
    if tensor.pleochroic() {
        return RayBandRows::from_tensor(tensor)
            .filter(|rays| {
                fits(rays.o.len())
                    && fits(rays.e.len())
                    && rays.beta.as_ref().is_none_or(|beta| fits(beta.len()))
            })
            .and_then(|rays| absorption_ray_bands_to_json(&rays));
    }
    let rows = rows_from_bands(&tensor.o_ray);
    let whole = rows.len() == tensor.o_ray.len() && !rows.is_empty() && fits(rows.len());
    whole.then(|| absorption_bands_to_json(&rows)).flatten()
}

/// Whose color pattern, zones or saved colors a save stores: the replaced material's when it has
/// some of its own (`holds`), else those of the material the dialog was filled from.
#[must_use]
pub fn kept_side<'a, T>(
    replaced: Option<&'a T>,
    source: Option<&'a T>,
    holds: impl Fn(&T) -> bool,
) -> Option<&'a T> {
    replaced.filter(|own| holds(own)).or(source).or(replaced)
}

/// Checks that the stored color zones `zoned_json` suit a material of `character`: an
/// isotropic material has one color in every zone, and only a biaxial one has a third ray.
///
/// # Errors
///
/// The sentence for the user when the zones cannot be read or do not suit `character`.
pub fn check_zoning_fits(zoned_json: &str, character: OpticalCharacter) -> Result<(), String> {
    let zoning = decode_zoned(zoned_json)
        .map_err(|error| format!("The color zones cannot be used: {error}"))?;
    let mut tensors = iter::once(&zoning.base.tensor)
        .chain(zoning.zones.iter().map(|zone| &zone.absorption.tensor));
    let isotropic = character == OpticalCharacter::Isotropic;
    let misfit = tensors.any(|tensor| {
        (isotropic && tensor.pleochroic()) || (!is_biaxial(character) && tensor.beta_ray.is_some())
    });
    if misfit {
        return Err(
            "The color zones of this material have different colors by direction, which this \
             Optical Character does not have. Choose the Optical Character the zones were made \
             for."
                .to_owned(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_material_keeps_what_it_has_of_its_own() {
        let kept = |replaced: Option<&'static &'static str>, source| {
            kept_side(replaced, source, |text: &&str| !text.is_empty()).copied()
        };
        assert_eq!(kept(Some(&"own"), Some(&"other")), Some("own"));
        assert_eq!(kept(Some(&""), Some(&"other")), Some("other"));
        assert_eq!(kept(Some(&""), None), Some(""));
        assert_eq!(kept(None, Some(&"other")), Some("other"));
        assert_eq!(kept(None, None), None);
        assert_eq!(kept(Some(&"own"), None), Some("own"));
    }

    /// The source of an Ametrine copy holds both halves and the
    /// quartz optics of the built-in; every other material has no such source. Fails when the
    /// zones are not copied, or a plain built-in becomes zoned.
    #[test]
    fn only_the_zoned_built_in_has_a_copy_source() {
        let built_in = GemMaterial::by_name("Ametrine").expect("Ametrine is a built-in");
        let source = zoned_built_in("ametrine")
            .expect("the zones encode")
            .expect("Ametrine is zoned");
        assert_eq!(source.record.name, "Ametrine");
        assert_eq!(source.record.birefringence.to_bits(), 0.0091_f32.to_bits());
        assert_eq!(source.record.crystal_system.as_deref(), Some("Trigonal"));
        let zones = decode_zoned(&source.zoning_json).expect("the zones read back");
        assert_eq!(zones.zones.len(), 1, "a base zone and one more");
        assert_eq!(Some(zones), built_in.zoning);
        assert_eq!(zoned_built_in("Sapphire"), Ok(None));
        assert_eq!(zoned_built_in("Ametri"), Ok(None));
    }

    /// Pleochroic zones are refused on an isotropic material and
    /// accepted on a uniaxial one.
    #[test]
    fn pleochroic_zones_need_an_optical_character_with_two_rays() {
        let source = zoned_built_in("Ametrine")
            .expect("the zones encode")
            .expect("Ametrine is zoned");
        assert_eq!(
            check_zoning_fits(&source.zoning_json, OpticalCharacter::UniaxialPositive),
            Ok(())
        );
        let refused = check_zoning_fits(&source.zoning_json, OpticalCharacter::Isotropic);
        assert!(
            refused
                .as_ref()
                .is_err_and(|sentence| sentence.starts_with("The color zones of this material")),
            "{refused:?}"
        );
    }
}
