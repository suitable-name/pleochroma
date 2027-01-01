//! The Color Variants card: Material Default, the data file's variants, then the cutter's.

use super::{DetailContext, VariantDetail};
use pleochroma::optics::materials::{
    GemMaterial,
    variants::{
        ColorVariant, MATERIAL_DEFAULT_LABEL, MATERIAL_DEFAULT_REFERENCE_PATH_MM,
        VariantProvenance, built_in_variants, face_up_swatch, material_slug,
    },
};

/// The variants of the page: Material Default, the data file's, then the cutter's that the host
/// accepts.
pub(super) fn variant_list(
    material: &GemMaterial,
    built_in: bool,
    ctx: &DetailContext,
) -> Vec<ColorVariant> {
    let mut list = if built_in {
        built_in_variants(&material.name)
    } else {
        Vec::new()
    };
    if list.is_empty() {
        list.push(ColorVariant {
            key: format!("{}.default", material_slug(&material.name)),
            label: MATERIAL_DEFAULT_LABEL.to_owned(),
            material: material.name.clone(),
            absorption: material.absorption.clone(),
            unit: material.absorption_unit,
            reference_path_mm: MATERIAL_DEFAULT_REFERENCE_PATH_MM,
            provenance: VariantProvenance::MaterialDefault,
        });
    }
    list.extend(
        ctx.user_variants
            .iter()
            .filter(|v| {
                v.material.eq_ignore_ascii_case(&material.name) && v.validate_for(material).is_ok()
            })
            .cloned(),
    );
    list
}

/// The first non-empty line of a variant's sources.
pub(super) fn first_source_line(sources: &[String]) -> Option<&str> {
    sources
        .iter()
        .flat_map(|s| s.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
}

pub(super) fn variant_detail(
    material: &GemMaterial,
    variant: &ColorVariant,
    selected: bool,
) -> VariantDetail {
    let swatch = face_up_swatch(
        &variant.absorption,
        variant.unit,
        f64::from(variant.reference_path_mm),
        material,
    )
    .srgb;
    let (source_line, estimated, user) = match &variant.provenance {
        VariantProvenance::MaterialDefault => {
            ("The material's own color.".to_owned(), false, false)
        }
        VariantProvenance::User => ("Saved by you.".to_owned(), false, true),
        VariantProvenance::BuiltIn {
            sources, estimated, ..
        } => (
            first_source_line(sources)
                .unwrap_or("No published spectrum.")
                .to_owned(),
            *estimated,
            false,
        ),
    };
    VariantDetail {
        key: variant.key.clone(),
        label: variant.label.clone(),
        swatch,
        source_line,
        estimated,
        user,
        selected,
    }
}
