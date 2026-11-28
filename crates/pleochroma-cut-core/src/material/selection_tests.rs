//! Tests of the name lookup of [`BuiltinMaterials`], the overrides a [`MaterialSelection`]
//! accepts and the label of its color.

use super::*;
use crate::optics_hints::critical_angle_deg;
use pleochroma::optics::materials::GemMaterial;

fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    }
}

/// A custom name that merely contains a built-in name is not that built-in: the lookup, the
/// index and the specific gravity of one name give one answer, "unknown".
#[test]
fn a_name_that_contains_a_built_in_name_is_unknown_to_the_built_in_lookup() {
    for name in [
        "Sapphire Glass",
        "Zircon-ish Garnet",
        "My Glass Ceramic",
        "Blue Sapphire",
    ] {
        assert!(BuiltinMaterials.lookup(name).is_none(), "{name}");
        assert_eq!(built_in_refractive_index(name), None, "{name}");
        assert_eq!(BuiltinMaterials.specific_gravity(name), None, "{name}");
        let selection = named(name);
        assert_eq!(selection.effective_specific_gravity(), None, "{name}");
        assert_eq!(
            selection.resolve(&BuiltinMaterials).gem.name,
            GemMaterial::diamond().name,
            "the documented fallback for {name}"
        );
    }
    // The whole name resolves in any case.
    let found = BuiltinMaterials.lookup("sApPhIrE").expect("Sapphire");
    assert_eq!(found.name, "Sapphire");
    assert_eq!(
        built_in_material_by_exact_name("sapphire").expect("Sapphire"),
        found
    );
}

/// An index the dispersion model refuses (not a number, or not above 1) is ignored, so the
/// material keeps its own curve and the critical angle stays a number.
#[test]
fn a_refractive_index_override_the_model_refuses_is_ignored() {
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz");
    let own_n_d = f64::from(quartz.dispersion.evaluate(589.3));
    for n_d in [0.5, 1.0, 0.0, -1.0, f64::NAN, f64::INFINITY, 1e300] {
        let selection = MaterialSelection {
            refractive_index_override: Some(n_d),
            ..named("Quartz")
        };
        assert_eq!(
            selection.apply_overrides(quartz.clone()),
            quartz,
            "override {n_d}"
        );
        let resolved = selection.resolve(&BuiltinMaterials);
        assert!((resolved.n_d - own_n_d).abs() < 1e-9, "override {n_d}");
        assert!(resolved.critical_angle_deg.is_finite(), "override {n_d}");
    }
    let usable = MaterialSelection {
        refractive_index_override: Some(1.70),
        ..named("Quartz")
    };
    let resolved = usable.resolve(&BuiltinMaterials);
    assert!((resolved.n_d - 1.70).abs() < 1e-12);
    assert!((resolved.critical_angle_deg - critical_angle_deg(1.70)).abs() < 1e-9);
}

/// A specific-gravity override of zero or less, or one that is not a number, would give a zero
/// or negative carat weight, so the preset's own figure stays in effect.
#[test]
fn an_unusable_specific_gravity_override_is_ignored() {
    for sg in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let with_preset = MaterialSelection {
            specific_gravity_override: Some(sg),
            ..named("Diamond")
        };
        assert_eq!(with_preset.effective_specific_gravity(), Some(3.52), "{sg}");
        assert_eq!(
            with_preset.effective_specific_gravity_with(&BuiltinMaterials),
            Some(3.52),
            "{sg}"
        );
        let without_preset = MaterialSelection {
            specific_gravity_override: Some(sg),
            ..MaterialSelection::none()
        };
        assert_eq!(without_preset.effective_specific_gravity(), None, "{sg}");
    }
}

/// The label and the "is recolored" flag say what `apply_overrides_at_width` renders: a stone
/// pattern wins over every plain color, and an N-band color without a triple recolors the stone.
#[test]
fn the_label_and_the_recolored_flag_follow_what_is_rendered() {
    use super::pattern::{PatternAxis, TemplateId, template};
    let yellow = MaterialSelection::none().with_body_color(Some([0.2, 0.4, 2.8]));
    assert!(yellow.has_body_color_override());
    assert_eq!(yellow.color_label().as_deref(), Some("Yellow"));

    let patterned =
        yellow.with_color_pattern(Some(template(TemplateId::Split, PatternAxis::TABLE_NORMAL)));
    assert!(!patterned.has_body_color_override());
    assert_eq!(patterned.color_label(), None);

    let rows = vec![[460.0_f32, 45.0, 0.25]];
    let bands_only = MaterialSelection::none().with_body_color_bands(None, Some(rows), Some(3.5));
    assert!(bands_only.has_body_color_override());
    let empty_bands =
        MaterialSelection::none().with_body_color_bands(None, Some(Vec::new()), Some(3.5));
    assert!(!empty_bands.has_body_color_override());
}

/// A custom material saved with a black color absorbs nothing, though it holds three bands of
/// peak zero.
#[test]
fn a_black_custom_material_has_no_absorption_in_the_catalogue() {
    let clear = GemMaterial::new_custom("Clear Custom", 1.7, 0.02, 0.0, [0.0; 3]);
    let tinted = GemMaterial::new_custom("Tinted Custom", 1.7, 0.02, 0.0, [0.2, 0.4, 0.6]);
    let catalogue = MaterialCatalogue::build(&[clear, tinted]);
    assert!(
        !catalogue
            .find("Clear Custom")
            .expect("clear")
            .has_absorption
    );
    assert!(
        catalogue
            .find("Tinted Custom")
            .expect("tinted")
            .has_absorption
    );
}
