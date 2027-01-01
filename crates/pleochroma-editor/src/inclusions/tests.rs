//! Tests of the Inclusions group's rules, controls, preset choice and silk directions.

use super::*;
use crate::crystal_axis;

fn material(name: &str) -> GemMaterial {
    GemMaterial::by_name(name).expect("a built-in material")
}

fn fine_silk() -> InclusionEffects {
    InclusionEffects::of_preset("Fine Silk").expect("preset")
}

#[test]
fn controls_round_trip_to_the_same_choice() {
    let effects = InclusionEffects {
        density: 0.123_456_789,
        turn_deg: Some(33.333_333_3),
        sheen: Some(Sheen::Sharp),
        color: Some(SilkColor::Blue),
        ..fine_silk()
    };
    let controls = controls_for(Some(&effects));
    assert_eq!(controls.preset, "Fine Silk");
    assert!(controls.turn_set);
    // The design's own f64 values survive an f32 control: no spurious history entry.
    assert_eq!(
        effects_from_controls(&controls, Some(&effects)),
        Some(effects)
    );
}

#[test]
fn no_preset_is_no_inclusions_and_a_default_choice_is_the_catalogue_strength() {
    assert_eq!(controls_for(None), InclusionControls::default());
    assert_eq!(
        effects_from_controls(&InclusionControls::default(), None),
        None
    );
    let controls = InclusionControls {
        preset: "rutile silk".to_string(),
        ..InclusionControls::default()
    };
    let effects = effects_from_controls(&controls, None).expect("a known preset");
    assert_eq!(effects.preset, "Rutile Silk");
    assert_eq!(narrow(effects.density).to_bits(), DEFAULT_DENSITY.to_bits());
    assert_eq!(effects.turn_deg, None);
}

#[test]
fn a_moved_control_replaces_the_design_value() {
    let base = fine_silk();
    let mut controls = controls_for(Some(&base));
    controls.density = 0.6;
    controls.turn_set = true;
    controls.turn_deg = 45.0;
    let effects = effects_from_controls(&controls, Some(&base)).expect("preset");
    assert_eq!(narrow(effects.density).to_bits(), 0.6f32.to_bits());
    assert_eq!(effects.turn_deg, Some(45.0));
}

#[test]
fn the_index_mappings_round_trip() {
    for sheen in [None, Some(Sheen::Soft), Some(Sheen::Sharp)] {
        assert_eq!(sheen_from_index(sheen_index(sheen)), sheen);
    }
    for color in [
        None,
        Some(SilkColor::Grey),
        Some(SilkColor::SlightlyBlue),
        Some(SilkColor::Blue),
    ] {
        assert_eq!(color_from_index(color_index(color)), color);
    }
}

#[test]
fn cats_eye_silk_is_disabled_without_a_second_axis() {
    let blocked = preset_rows("Chrysoberyl (Yellow)", false);
    assert_eq!(blocked, vec![("Cat's-Eye Silk", true)]);
    assert_eq!(note_for(&blocked, ""), NEEDS_SECOND_AXIS_NOTE);
    let open = preset_rows("Chrysoberyl (Yellow)", true);
    assert_eq!(open, vec![("Cat's-Eye Silk", false)]);
    assert_eq!(note_for(&open, "Cat's-Eye Silk"), "");
    // The corundum silk runs in the basal plane and never waits.
    let sapphire = preset_rows("Sapphire", false);
    assert_eq!(sapphire.len(), 3);
    assert!(sapphire.iter().all(|(_, blocked)| !blocked));
}

/// A custom material carrying the first Sapphire preset's families as its own.
fn custom_with_silk(name: &str) -> GemMaterial {
    let families = catalogue::presets_for("Sapphire")[0].families;
    let set =
        pleochroma::optics::inclusions::CrystalFrame::new(glam::Vec3::Y, None).resolve(families);
    GemMaterial::new_custom(name, 1.77, 0.018, -0.008, [0.0; 3]).with_inclusions(set)
}

#[test]
fn a_custom_materials_own_families_are_counted_and_a_built_ins_are_not() {
    let silky = custom_with_silk("My Silky Stone");
    let count = own_family_count(&silky);
    assert!(count > 0, "the preset's families reach the material");
    assert_eq!(own_family_count(&custom_with_silk("Sapphire")), 0);
    let plain = GemMaterial::new_custom("My Plain Stone", 1.77, 0.018, -0.008, [0.0; 3]);
    assert_eq!(own_family_count(&plain), 0);
    assert!(is_custom_name("My Silky Stone") && !is_custom_name("sapphire"));
}

#[test]
fn the_own_families_line_counts_them() {
    assert_eq!(own_families_text(0), "");
    assert_eq!(own_families_text(1), "Material's Own Inclusions (1 Family)");
    assert_eq!(
        own_families_text(3),
        "Material's Own Inclusions (3 Families)"
    );
}

#[test]
fn the_note_names_a_material_without_presets_and_a_stranded_preset() {
    assert_eq!(note_for(&preset_rows("Diamond", false), ""), NO_PRESET_NOTE);
    assert!(note_for(&preset_rows("Diamond", false), "Fine Silk").contains("not one of"));
    assert!(note_for(&preset_rows("Sapphire", false), "Rain").contains("not one of"));
}

#[test]
fn the_first_preset_starts_from_the_catalogue_and_a_switch_keeps_the_values() {
    let star = choose_preset(&StoneRenderEffects::default(), "Sapphire", "Star Silk")
        .expect("Star Silk is offered");
    let mut controls = controls_for(star.inclusions.as_ref());
    assert_eq!(controls.preset, "Star Silk");
    assert_eq!(controls.density.to_bits(), DEFAULT_DENSITY.to_bits());
    assert!(!controls.turn_set);
    assert_eq!(controls.sheen, 0);
    assert_eq!(controls.color, 0);

    controls.density = 0.8;
    controls.turn_set = true;
    controls.turn_deg = 30.0;
    controls.sheen = sheen_index(Some(Sheen::Sharp));
    controls.color = color_index(Some(SilkColor::Blue));
    let steered = with_controls(&star, &controls);
    let fine = choose_preset(&steered, "Sapphire", "Fine Silk").expect("Fine Silk is offered");
    let kept = controls_for(fine.inclusions.as_ref());
    assert_eq!(kept.preset, "Fine Silk");
    assert_eq!(kept.density.to_bits(), 0.8f32.to_bits());
    assert!(kept.turn_set);
    assert_eq!(kept.turn_deg.to_bits(), 30.0f32.to_bits());
    assert_eq!(kept.sheen, sheen_index(Some(Sheen::Sharp)));
    assert_eq!(kept.color, color_index(Some(SilkColor::Blue)));
    assert_eq!(
        fine.inclusions.and_then(|choice| choice.turn_deg),
        Some(30.0)
    );
    // Only the inclusion choice changes.
    assert_eq!(
        StoneRenderEffects {
            inclusions: star.inclusions,
            ..fine
        },
        star
    );
}

#[test]
fn a_blocked_preset_changes_nothing() {
    let chrysoberyl = material("Chrysoberyl (Yellow)");
    let axis_set = StoneRenderEffects {
        c_axis_override_enabled: true,
        ..StoneRenderEffects::default()
    };
    assert_eq!(
        choose_preset(&axis_set, &chrysoberyl.name, "Cat's-Eye Silk"),
        None
    );
    assert_eq!(axis_set.inclusions, None);
    let with_turn = crystal_axis::with_second_axis(&axis_set, &chrysoberyl, Some(0.0))
        .expect("Chrysoberyl (Yellow) is biaxial");
    let chosen = choose_preset(&with_turn, &chrysoberyl.name, "Cat's-Eye Silk")
        .expect("the Second Axis opens the preset");
    assert_eq!(
        chosen.inclusions.expect("the preset is chosen").preset,
        "Cat's-Eye Silk"
    );
    assert_eq!(chosen.c_axis_second_azimuth_deg, Some(0.0));
}

#[test]
fn a_second_axis_counts_only_while_set_for_this_stone() {
    let stored_turn = StoneRenderEffects {
        c_axis_override_enabled: false,
        c_axis_second_azimuth_deg: Some(40.0),
        ..StoneRenderEffects::default()
    };
    let rows = preset_rows_for(&stored_turn, "Chrysoberyl (Yellow)");
    assert_eq!(rows, vec![("Cat's-Eye Silk", true)]);
    assert_eq!(note_for(&rows, ""), NEEDS_SECOND_AXIS_NOTE);
    assert_eq!(
        choose_preset(&stored_turn, "Chrysoberyl (Yellow)", "Cat's-Eye Silk"),
        None
    );
    let set = StoneRenderEffects {
        c_axis_override_enabled: true,
        ..stored_turn
    };
    assert_eq!(
        preset_rows_for(&set, "Chrysoberyl (Yellow)"),
        vec![("Cat's-Eye Silk", false)]
    );
    assert!(choose_preset(&set, "Chrysoberyl (Yellow)", "Cat's-Eye Silk").is_some());
}

#[test]
fn none_clears_the_inclusions() {
    let on = choose_preset(&StoneRenderEffects::default(), "Sapphire", "Fine Silk")
        .expect("Fine Silk is offered");
    assert!(on.inclusions.is_some());
    let off = choose_preset(&on, "Sapphire", "").expect("clearing always applies");
    assert_eq!(off.inclusions, None);
    assert_eq!(
        StoneRenderEffects {
            inclusions: on.inclusions,
            ..off
        },
        on
    );
}

#[test]
fn star_silk_turns_with_the_axis() {
    let sapphire = material("Sapphire");
    let star = choose_preset(&StoneRenderEffects::default(), &sapphire.name, "Star Silk")
        .expect("Star Silk is offered");
    let at_table = silk_directions(sapphire.clone(), &star);
    assert_eq!(at_table.len(), 3);
    for dir in &at_table {
        assert!(
            dir.dot(Vec3::Y).abs() < 1e-5,
            "direction {dir:?} is not in the basal plane of a Y axis"
        );
    }
    let turned = crystal_axis::with_angles(&star, &sapphire, 90.0, 0.0)
        .expect("Sapphire has a crystal axis");
    let on_edge = silk_directions(sapphire, &turned);
    assert_eq!(on_edge.len(), 3);
    for dir in &on_edge {
        assert!(
            dir.dot(Vec3::X).abs() < 1e-5,
            "direction {dir:?} is not in the basal plane of an X axis"
        );
    }
}

#[test]
fn a_biaxial_cats_eye_follows_the_second_axis() {
    let chrysoberyl = material("Chrysoberyl (Yellow)");
    let eyes = |turn: f64| {
        let effects = StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_second_azimuth_deg: Some(turn),
            ..StoneRenderEffects::default()
        };
        let chosen = choose_preset(&effects, &chrysoberyl.name, "Cat's-Eye Silk")
            .expect("the Second Axis opens the preset");
        let directions = silk_directions(chrysoberyl.clone(), &chosen);
        assert_eq!(directions.len(), 1);
        directions[0]
    };
    let zero = eyes(0.0);
    let quarter = eyes(90.0);
    assert!(zero.dot(Vec3::Y).abs() < 1e-5, "{zero:?}");
    assert!(quarter.dot(Vec3::Y).abs() < 1e-5, "{quarter:?}");
    assert!(
        zero.dot(quarter).abs() < 1e-5,
        "a quarter turn of the Second Axis turns the needle: {zero:?} against {quarter:?}"
    );
}

#[test]
fn silk_directions_are_empty_for_no_choice_and_for_a_random_needle() {
    let sapphire = material("Sapphire");
    assert_eq!(
        silk_directions(sapphire, &StoneRenderEffects::default()),
        Vec::new()
    );
    let rutilated = choose_preset(&StoneRenderEffects::default(), "Quartz", "Rutilated")
        .expect("Rutilated is offered");
    assert_eq!(silk_directions(material("Quartz"), &rutilated), Vec::new());
}

#[test]
fn each_inclusion_control_edits_only_the_inclusion_choice() {
    let star = choose_preset(&StoneRenderEffects::default(), "Sapphire", "Star Silk")
        .expect("Star Silk is offered");
    let mut controls = controls_for(star.inclusions.as_ref());
    controls.density = 0.8;
    controls.turn_set = true;
    controls.turn_deg = 30.0;
    controls.sheen = sheen_index(Some(Sheen::Sharp));
    controls.color = color_index(Some(SilkColor::Blue));
    let edited = with_controls(&star, &controls);
    let choice = edited.inclusions.expect("Star Silk stays chosen");
    assert_eq!(choice.preset, "Star Silk");
    assert_eq!(narrow(choice.density).to_bits(), 0.8f32.to_bits());
    assert_eq!(choice.turn_deg, Some(30.0));
    assert_eq!(choice.sheen, Some(Sheen::Sharp));
    assert_eq!(choice.color, Some(SilkColor::Blue));
    assert_eq!(
        StoneRenderEffects {
            inclusions: star.inclusions,
            ..edited
        },
        star
    );
    // A non-inclusion field keeps its own value.
    let with_axis = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_second_azimuth_deg: Some(12.5),
        inclusion_sigma_s: 0.4,
        ..edited
    };
    let again = with_controls(&with_axis, &controls);
    assert!(again.c_axis_override_enabled);
    assert_eq!(again.c_axis_second_azimuth_deg, Some(12.5));
    assert_eq!(again.inclusion_sigma_s, 0.4);
    assert_eq!(again.inclusions, edited.inclusions);
    // Clearing the preset through the controls clears the inclusions.
    controls.preset.clear();
    assert_eq!(with_controls(&edited, &controls).inclusions, None);
}

#[test]
fn a_set_silk_turn_of_zero_is_stored_as_zero() {
    let controls = InclusionControls {
        preset: "Star Silk".to_string(),
        turn_set: true,
        turn_deg: 0.0,
        ..InclusionControls::default()
    };
    let choice = effects_from_controls(&controls, None).expect("a known preset");
    assert_eq!(choice.turn_deg, Some(0.0));
    let off = InclusionControls {
        turn_set: false,
        turn_deg: 45.0,
        ..controls
    };
    assert_eq!(
        effects_from_controls(&off, None)
            .expect("a known preset")
            .turn_deg,
        None
    );
}
