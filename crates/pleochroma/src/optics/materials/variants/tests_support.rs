//! Fixtures shared by the color variant tests (`tests.rs` and `tests_data_reader.rs`).

use super::{ColorVariant, VariantProvenance, material_slug};
use crate::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{AbsorptionUnit, GemMaterial},
};

/// The built-in material named `name`, cloned out of the shared table.
pub(super) fn built_in(name: &str) -> GemMaterial {
    GemMaterial::built_in()
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no built-in material {name}"))
        .clone()
}

/// A variant of `material` carrying `absorption`, valid in every respect but possibly the rank.
pub(super) fn variant_of(material: &GemMaterial, absorption: AbsorptionTensor) -> ColorVariant {
    ColorVariant {
        key: format!("{}.test", material_slug(&material.name)),
        label: "Test".to_string(),
        material: material.name.clone(),
        absorption,
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
        provenance: VariantProvenance::User,
    }
}

pub(super) fn band(center: f32, width: f32, peak: f32) -> AbsorptionBand {
    AbsorptionBand::new(center, width, peak)
}
