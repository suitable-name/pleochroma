//! A custom material's stored color zones reach the Worker's traced material
//! (`MaterialSpec::custom_material_zoning`).
//!
//! `GemMaterial::zoning` is `serde(skip)`, so a postcard round trip of the built custom material
//! loses its zones; these tests pin that loss and the parallel list that restores them.

use super::*;
use pleochroma::{geometry::cuts::StandardGemCuts, optics::materials::AbsorptionUnit};
use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

/// A watermelon template with every color solved, one band row each.
fn solved_watermelon() -> pleochroma_cut_core::material::pattern::ColorPattern {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[500.0, 40.0, 0.2]]));
    }
    pattern
}

/// A custom material carrying the solved watermelon's zones, installed the way the page's
/// catalogue installs them.
fn zoned_custom(name: &str) -> GemMaterial {
    let zoning = solved_watermelon()
        .to_zoned()
        .expect("zones")
        .expect("zoned");
    let mut material = GemMaterial::new_custom(name, 1.6, 0.012, 0.008, [0.0; 3]);
    material.absorption = zoning.base.tensor.clone();
    material.absorption_unit = AbsorptionUnit::PerMm;
    material.zoning = Some(zoning);
    material
}

/// `customs` as the page sends them, tracing `name`.
fn spec_of(name: &str, customs: Vec<GemMaterial>) -> MaterialSpec {
    MaterialSpec {
        custom_material_zoning: zoning_list_of(&customs),
        custom_materials: customs,
        ..MaterialSpec::catalogue(name)
    }
}

fn over_the_wire(spec: &MaterialSpec) -> MaterialSpec {
    let bytes = postcard::to_allocvec(spec).expect("encodes");
    postcard::from_bytes(&bytes).expect("decodes")
}

#[test]
fn a_custom_materials_zones_reach_the_worker_material() {
    let custom = zoned_custom("My Melon");
    let sent = spec_of("My Melon", vec![custom.clone()]);
    assert_eq!(sent.custom_material_zoning.len(), 1);

    let received = over_the_wire(&sent);
    assert!(
        received.custom_materials[0].zoning.is_none(),
        "the serde(skip) field is what the wire drops"
    );
    let planes = StandardGemCuts::standard_round_brilliant();
    let traced = resolve_scene_material(&received, &planes).expect("resolves");
    assert_eq!(traced.zoning, custom.zoning);
    assert_eq!(traced.absorption_unit, AbsorptionUnit::PerMm);
    assert_eq!(traced.absorption, custom.absorption);

    // Without the list the Worker traces the plain base color.
    let without = MaterialSpec {
        custom_material_zoning: Vec::new(),
        ..received
    };
    let plain = resolve_scene_material(&without, &planes).expect("resolves");
    assert!(plain.zoning.is_none());
}

#[test]
fn a_linked_designs_pattern_wins_over_the_stored_zones() {
    let custom = zoned_custom("My Melon");
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[540.0, 40.0, 0.3]]));
    }
    let linked = DesignMaterialOverrides {
        color_pattern_override: Some(pattern.clone()),
        ..DesignMaterialOverrides::default()
    };
    let spec = MaterialSpec {
        linked_design: Some(linked),
        ..spec_of("My Melon", vec![custom.clone()])
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let traced = resolve_scene_material(&spec, &planes).expect("resolves");
    let expected =
        pleochroma_cut_core::material::pattern::apply_color_pattern(custom.clone(), &pattern, 7.0)
            .expect("applies")
            .zoning;
    assert_eq!(traced.zoning, expected);
    assert_ne!(
        traced.zoning, custom.zoning,
        "the design's pattern replaced the stored zones"
    );
}

#[test]
fn a_mismatched_zoning_list_is_refused() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let mut spec = spec_of("My Melon", vec![zoned_custom("My Melon")]);
    spec.custom_material_zoning.push(None);
    assert!(spec.validate().is_err());
    assert!(matches!(
        resolve_scene_material(&spec, &planes),
        Err(SceneError::InvalidMaterialZoning(_))
    ));
    // An entry without any custom material to follow is refused too.
    let orphan = MaterialSpec {
        custom_material_zoning: vec![None],
        ..MaterialSpec::catalogue("Sapphire")
    };
    assert!(orphan.validate().is_err());
}

#[test]
fn an_empty_zoning_list_changes_nothing() {
    let custom = GemMaterial::new_custom("Plain", 1.6, 0.01, 0.0, [0.0; 3]);
    let spec = spec_of("Plain", vec![custom]);
    assert_eq!(spec.custom_material_zoning.len(), 0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let back = over_the_wire(&spec);
    assert_eq!(back, spec);
    let traced = resolve_scene_material(&back, &planes).expect("resolves");
    assert!(traced.zoning.is_none());
}
