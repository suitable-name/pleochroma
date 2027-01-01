//! Tests of the shared wording: the Stone tab's identity card lines and the filter chips'
//! tooltips.

use pleochroma::optics::materials::{CrystalSystem, GemMaterial};

use crate::{
    EditorSession,
    material_reference::{
        CustomGemData, Filter, MaterialIdentity, Origin, dispersion_chip_text, family_line,
        material_identity,
        text::{dispersion_chip_tooltip, filter_hint, material_identity_with_data},
    },
};

#[test]
fn each_filter_says_what_it_shows() {
    let filters = [
        Filter::All,
        Filter::Natural,
        Filter::Synthetic,
        Filter::Glass,
        Filter::Custom,
    ];
    assert_eq!(
        filters.map(filter_hint),
        [
            "Show every material.",
            "Show only natural materials.",
            "Show only synthetic materials.",
            "Show only glasses.",
            "Show only your own materials.",
        ]
    );
}

#[test]
fn the_identity_lines_name_the_material() {
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("Sapphire".to_owned());
    let sapphire = GemMaterial::built_in()
        .iter()
        .find(|material| material.name == "Sapphire")
        .expect("Sapphire is a built-in material");
    let identity = material_identity(&design, &[]);
    assert_eq!(identity.family, family_line(sapphire, Origin::Natural));
    assert_ne!(identity.family, "");
    assert!(
        identity.family.ends_with("built-in"),
        "{:?}",
        identity.family
    );
    assert_eq!(identity.dispersion, dispersion_chip_text(sapphire));
    assert_eq!(identity.dispersion_tip, dispersion_chip_tooltip(sapphire));

    let mut custom = GemMaterial::new_custom("My Garnet", 1.75, 0.02, 0.0, [0.8, 0.2, 0.1]);
    custom.name = "My Garnet".to_owned();
    design.material.name = Some("My Garnet".to_owned());
    let owned = material_identity(&design, &[custom.clone()]);
    assert_eq!(owned.family, family_line(&custom, Origin::Custom));
    assert_eq!(owned.family, "Not recorded \u{b7} isotropic \u{b7} custom");
}

#[test]
fn the_identity_uses_recorded_data_only_for_custom_materials() {
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("My Stone".to_owned());
    let custom = [GemMaterial::new_custom(
        "My Stone", 1.62, 0.01, 0.01, [0.0; 3],
    )];
    let data = CustomGemData {
        crystal_system: Some(CrystalSystem::Orthorhombic),
        ..CustomGemData::default()
    };
    assert_eq!(
        material_identity_with_data(&design, &custom, None).family,
        "Not recorded \u{b7} uniaxial (+) \u{b7} custom"
    );
    assert_eq!(
        material_identity_with_data(&design, &custom, Some(&data)).family,
        "Orthorhombic \u{b7} uniaxial (+) \u{b7} custom"
    );
    design.material.name = Some("Sapphire".to_owned());
    assert_eq!(
        material_identity_with_data(&design, &custom, Some(&data)).family,
        "Trigonal \u{b7} uniaxial (\u{2212}) \u{b7} built-in"
    );
}

#[test]
fn an_unknown_material_has_no_identity_lines() {
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("No Such Gem".to_owned());
    let unknown = material_identity(&design, &[]);
    assert_eq!(unknown, MaterialIdentity::default());
    assert_eq!(unknown.family, "");
    assert_eq!(unknown.dispersion, "");
    assert_eq!(unknown.dispersion_tip, "");

    design.material.name = None;
    assert_eq!(material_identity(&design, &[]), MaterialIdentity::default());
}
