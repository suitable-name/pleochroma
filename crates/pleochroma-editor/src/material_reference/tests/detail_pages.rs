//! Tests of a custom material's details page, its saved variants and the wording of every page.

use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{
        CrystalSystem, GemMaterial,
        variants::{
            ColorVariant, MATERIAL_DEFAULT_REFERENCE_PATH_MM, VariantProvenance, built_in_variants,
        },
    },
};
use pleochroma_cut_core::material::BuiltinMaterials;

use crate::{
    material_lookup::EditorMaterialLookup,
    material_reference::{
        CustomGemData, DetailContext, MaterialDetail, material_detail, material_detail_for_variant,
    },
};

fn custom_stone() -> GemMaterial {
    GemMaterial::new_custom("My Stone", 1.62, 0.010, 0.01, [0.1, 0.0, 0.0])
}

/// A custom material's details page over a lookup that holds only that material.
fn custom_detail(ctx: &DetailContext) -> MaterialDetail {
    let custom = [custom_stone()];
    let lookup = EditorMaterialLookup::new(&custom);
    material_detail("My Stone", &lookup, ctx)
        .unwrap_or_else(|_| panic!("My Stone has a details page"))
}

/// A custom material has a full details page: it is marked custom, every durability value the
/// cutter did not enter says so with its tooltip, and an unentered specific gravity reads
/// "Not recorded".
#[test]
fn a_custom_material_has_a_complete_page() {
    let d = custom_detail(&DetailContext::default());
    assert!(d.is_custom);
    assert_eq!(
        d.header.family_line,
        "Not recorded \u{b7} uniaxial (+) \u{b7} custom"
    );
    assert_eq!(d.optics.rows.len(), 10);
    let system = &d.optics.rows[0];
    assert_eq!(system.label, "Crystal system");
    assert_eq!(system.value, "Not recorded");
    assert!(system.missing);
    assert_eq!(system.tooltip, "You have not entered this value.");
    let labels: Vec<&str> = d
        .durability
        .rows
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(labels, ["Hardness", "Toughness", "Cleavage", "Fracture"]);
    for row in &d.durability.rows {
        assert!(row.missing, "{}", row.label);
        assert_eq!(
            row.tooltip, "You have not entered this value.",
            "{}",
            row.label
        );
    }
    assert_eq!(d.weight.sg_text, "Not recorded");
    assert_eq!(d.weight.sg, None);
    assert!(!d.sources.is_empty(), "the details page names its sources");
}

#[test]
fn the_header_and_optics_card_use_only_the_recorded_system() {
    assert_eq!(custom_stone().crystal_system, CrystalSystem::Trigonal);
    for (crystal_system, expected) in [
        (None, "Not recorded"),
        (Some(CrystalSystem::Orthorhombic), "Orthorhombic"),
    ] {
        let ctx = DetailContext {
            custom_gem: Some(CustomGemData {
                crystal_system,
                ..CustomGemData::default()
            }),
            ..DetailContext::default()
        };
        let page = custom_detail(&ctx);
        assert_eq!(
            page.header.family_line,
            format!("{expected} \u{b7} uniaxial (+) \u{b7} custom")
        );
        let system = &page.optics.rows[0];
        assert_eq!(system.label, "Crystal system");
        assert_eq!(system.value, expected);
        assert_eq!(system.missing, crystal_system.is_none());
        let sapphire = material_detail("Sapphire", &BuiltinMaterials, &ctx).expect("Sapphire");
        assert_eq!(sapphire.optics.rows[0].value, "Trigonal");
        assert!(sapphire.header.family_line.contains("Trigonal"));
    }
}

/// A color variant the cutter saved is listed after the material's own variant, marked as
/// theirs with its source line, and selecting it shows its spectrum with the same source.
#[test]
fn a_saved_user_variant_is_listed_and_selectable() {
    let host = custom_stone();
    let variant = ColorVariant {
        key: "user.saved".to_owned(),
        label: "Saved".to_owned(),
        material: host.name.clone(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(550.0, 40.0, 1.0)],
            vec![AbsorptionBand::new(550.0, 60.0, 0.5)],
        ),
        unit: host.absorption_unit,
        reference_path_mm: MATERIAL_DEFAULT_REFERENCE_PATH_MM,
        provenance: VariantProvenance::User,
    };
    let custom = [host];
    let lookup = EditorMaterialLookup::new(&custom);
    assert!(variant.validate_for(&custom[0]).is_ok());
    let ctx = DetailContext {
        user_variants: vec![variant],
        ..DetailContext::default()
    };
    let d = material_detail("My Stone", &lookup, &ctx).expect("My Stone has a details page");
    assert_eq!(d.variants.len(), 2);
    assert!(!d.variants[0].user);
    let last = d.variants.last().expect("the saved variant is listed");
    assert_eq!(last.key, "user.saved");
    assert_eq!(last.label, "Saved");
    assert!(last.user);
    assert_eq!(last.source_line, "Saved by you.");
    assert!(!last.selected);

    let selected = material_detail_for_variant("My Stone", &lookup, &ctx, "user.saved")
        .expect("My Stone has a details page");
    assert_eq!(selected.spectrum.provenance, "Saved by you.");
    assert_eq!(selected.spectrum.variant_label, "Saved");
    let chosen = selected
        .variants
        .iter()
        .find(|v| v.key == "user.saved")
        .expect("the saved variant is in the list");
    assert!(chosen.selected);
}

/// Every built-in's default page and every one of its built-in variants keeps the wording
/// rules: no page text names the glow or the lamps the wording rules forbid.
#[test]
fn every_page_and_variant_keeps_the_wording_rules() {
    let banned = [
        concat!("fluor", "esc"),
        concat!("uv", " lamp"),
        concat!("ultraviolet", " lamp"),
    ];
    let check = |label: &str, d: &MaterialDetail| {
        let text = format!("{d:?}").to_lowercase();
        for word in banned {
            assert!(
                !text.contains(word),
                "{label}: {word:?} appears in the page text"
            );
        }
    };
    for material in GemMaterial::built_in() {
        let d = material_detail(&material.name, &BuiltinMaterials, &DetailContext::default())
            .unwrap_or_else(|_| panic!("{} has a details page", material.name));
        check(&material.name, &d);
        for variant in built_in_variants(&material.name) {
            let label = format!("{} / {}", material.name, variant.key);
            let d = material_detail_for_variant(
                &material.name,
                &BuiltinMaterials,
                &DetailContext::default(),
                &variant.key,
            )
            .unwrap_or_else(|_| panic!("{label} has a details page"));
            check(&label, &d);
        }
    }
}
