//! Tests of [`crate::material`], split by topic: [`presets`] (preset lists, combo options,
//! custom-name rules and the RI source text), [`remap`] (the Yield and settings forms, the
//! body color combo and the gear preset and remap preview), and the form rules below.

use super::*;

mod presets;
mod remap;

#[test]
fn same_material_compares_names_without_case_and_counts_two_nameless_selections_the_same() {
    assert!(same_material(Some("Quartz"), Some("quartz")));
    assert!(same_material(None, None));
    assert!(!same_material(Some("Quartz"), Some("Sapphire")));
    assert!(!same_material(Some("Quartz"), None));
    assert!(!same_material(None, Some("Quartz")));
}

/// The settings panel keeps the design's specific-gravity override through a material change:
/// its form has the specific-gravity field beside the material combo, while a color override
/// still belongs to its own species.
#[test]
fn the_settings_form_keeps_the_specific_gravity_override_on_a_material_change() {
    let options = design_material_options(&[]);
    let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
    let diamond_index = design_material_index_from_name(Some("Diamond"), &options);
    let current = MaterialSelection {
        name: Some("Quartz".to_string()),
        specific_gravity_override: Some(2.65),
        ..MaterialSelection::none()
    }
    .with_body_color(Some([0.2, 0.4, 2.8]));
    let changed = parse_design_material_form(diamond_index, "", &options, &current)
        .expect("Diamond is listed");
    assert_eq!(changed.name.as_deref(), Some("Diamond"));
    assert_eq!(changed.specific_gravity_override, Some(2.65));
    assert_eq!(changed.body_color_override, None);
    let same =
        parse_design_material_form(quartz_index, "", &options, &current).expect("Quartz is listed");
    assert_eq!(same.name.as_deref(), Some("Quartz"));
    assert_eq!(same.specific_gravity_override, Some(2.65));
    assert_eq!(same.body_color_override, Some([0.2, 0.4, 2.8]));
}
