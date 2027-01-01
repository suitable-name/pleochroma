//! The Yield and settings forms, the body color combo and the gear preset and remap preview
//! of [`crate::material`].

use super::super::*;
use crate::EditorSession;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, History, PreformSpec, RemapRounding,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
    material::pattern::{ColorPattern, PatternAxis, TemplateId, template},
};

// --- parse_yield_form ---

#[test]
fn parse_yield_form_blank_fields_mean_unset() {
    let (girdle_diameter_mm, material) =
        parse_yield_form("", "", &MaterialSelection::none()).unwrap();
    assert_eq!(girdle_diameter_mm, None);
    assert_eq!(material, MaterialSelection::none());
}

#[test]
fn the_yield_and_material_fields_take_arithmetic() {
    let current = MaterialSelection::none();
    let (girdle, selection) = parse_yield_form("6 + 0.5", "3.1 + 0.1", &current).expect("parses");
    assert_eq!(girdle, Some(6.5));
    assert_eq!(selection.specific_gravity_override, Some(3.2));
    assert_eq!(
        parse_yield_form("6 / 0", "", &current).unwrap_err(),
        "Girdle width '6 / 0' cannot be calculated: it divides by zero."
    );
    assert_eq!(
        parse_yield_form("x", "", &current).unwrap_err(),
        "Girdle width 'x' is not a number."
    );

    let options = design_material_options(&[]);
    let selection =
        parse_design_material_form(0, "1.5 + 0.04", &options, &current).expect("parses");
    assert_eq!(selection.refractive_index_override, Some(1.54));
    let error = parse_design_material_form(0, "1.5 +", &options, &current).unwrap_err();
    assert!(
        error.starts_with("Refractive index '1.5 +' cannot be calculated:"),
        "{error}"
    );
}

#[test]
fn parse_yield_form_reads_girdle_diameter_and_specific_gravity_override() {
    let current = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::none()
    };
    let (girdle_diameter_mm, material) = parse_yield_form("8.2", "3.515", &current).unwrap();
    assert_eq!(girdle_diameter_mm, Some(8.2));
    assert_eq!(material.name.as_deref(), Some("Diamond"));
    assert_eq!(material.specific_gravity_override, Some(3.515));
}

// `parse_yield_form` edits only the girdle width and the specific gravity -- `name` and
// `refractive_index_override` always carry through from `current` unchanged.
// The Yield tab's Material combo has no way to represent a custom catalogue
// material or an RI override, so the form preserves them from the current design.
#[test]
fn parse_yield_form_keeps_the_current_material_name_and_ri_override() {
    let current = MaterialSelection {
        name: Some("My Custom Garnet".to_string()),
        refractive_index_override: Some(1.74),
        ..MaterialSelection::none()
    };
    let (_, material) = parse_yield_form("", "4.1", &current).unwrap();
    assert_eq!(material.name.as_deref(), Some("My Custom Garnet"));
    assert_eq!(material.refractive_index_override, Some(1.74));
    assert_eq!(material.specific_gravity_override, Some(4.1));
}

#[test]
fn parse_yield_form_rejects_zero_or_negative_or_unparseable_values() {
    let none = MaterialSelection::none();
    assert!(parse_yield_form("0.0", "", &none).is_err());
    assert!(parse_yield_form("-1.0", "", &none).is_err());
    assert!(parse_yield_form("wide", "", &none).is_err());
    assert!(parse_yield_form("", "0.0", &none).is_err());
    assert!(parse_yield_form("", "-1.0", &none).is_err());
    assert!(parse_yield_form("", "heavy", &none).is_err());
}

// --- parse_design_material_form ---

#[test]
fn parse_design_material_form_blank_override_means_use_the_resolved_material() {
    let options = design_material_options(&[]);
    let current = MaterialSelection::none();
    let diamond_index = design_material_index_from_name(Some("Diamond"), &options);
    let material = parse_design_material_form(diamond_index, "", &options, &current).unwrap();
    assert_eq!(material.name.as_deref(), Some("Diamond"));
    assert_eq!(material.refractive_index_override, None);
}

#[test]
fn parse_design_material_form_reads_a_valid_override_and_keeps_the_sg_override() {
    let options = design_material_options(&[]);
    let mut current = MaterialSelection::none();
    current.specific_gravity_override = Some(3.5);
    let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
    let material = parse_design_material_form(quartz_index, "1.544", &options, &current).unwrap();
    assert_eq!(material.name.as_deref(), Some("Quartz"));
    assert_eq!(material.refractive_index_override, Some(1.544));
    assert_eq!(material.specific_gravity_override, Some(3.5));
}

#[test]
fn parse_design_material_form_rejects_an_ri_at_or_below_one() {
    let options = design_material_options(&[]);
    let current = MaterialSelection::none();
    assert!(parse_design_material_form(0, "1.0", &options, &current).is_err());
    assert!(parse_design_material_form(0, "0.5", &options, &current).is_err());
    assert!(parse_design_material_form(0, "not-a-number", &options, &current).is_err());
}

#[test]
fn a_typed_index_is_read_or_refused() {
    let current = MaterialSelection {
        name: Some("Sapphire".to_string()),
        specific_gravity_override: Some(4.0),
        refractive_index_override: Some(1.8),
        body_color_override: Some([0.2, 0.4, 2.8]),
        ..MaterialSelection::none()
    };
    for (text, index) in [
        ("", None),
        ("   ", None),
        ("1.9", Some(1.9)),
        ("1.7+0.05", Some(1.75)),
        ("1.0001", Some(1.0001)),
        ("1,9", Some(1.9)),
    ] {
        let read = with_typed_index(&current, text).expect(text);
        match (read.refractive_index_override, index) {
            (Some(read), Some(index)) => assert!((read - index).abs() < 1e-12, "{text:?}"),
            (read, index) => assert_eq!(read, index, "{text:?}"),
        }
        let rest = MaterialSelection {
            refractive_index_override: current.refractive_index_override,
            ..read
        };
        assert_eq!(rest, current, "{text:?}");
    }
    let range = "Refractive index override must be a finite number greater than 1.0.";
    for (text, sentence) in [
        ("1", range),
        ("0.5", range),
        ("inf", range),
        ("abc", "Refractive index 'abc' is not a number."),
        (
            "1,9 + 0.1",
            "Refractive index '1,9 + 0.1' uses a comma as the decimal mark: type 1.9 + 0.1.",
        ),
    ] {
        assert_eq!(
            with_typed_index(&current, text),
            Err(sentence.to_string()),
            "{text:?}"
        );
    }
}

/// The body color carries through while the material stays the same species and
/// falls back to the new material's own color when the species changes.
#[test]
fn parse_design_material_form_keeps_the_body_color_only_for_the_same_material() {
    let options = design_material_options(&[]);
    let yellow = [0.2f32, 0.4, 2.8];
    let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
    let diamond_index = design_material_index_from_name(Some("Diamond"), &options);
    let current = MaterialSelection {
        name: Some("Quartz".to_string()),
        ..MaterialSelection::none()
    }
    .with_body_color(Some(yellow));
    let same = parse_design_material_form(quartz_index, "1.55", &options, &current).unwrap();
    assert_eq!(same.body_color_override, Some(yellow));
    let other = parse_design_material_form(diamond_index, "", &options, &current).unwrap();
    assert_eq!(other.body_color_override, None);
}

// --- body color combo ---

#[test]
fn body_color_combo_index_round_trips_every_preset_and_the_default() {
    let options = body_color_options();
    assert_eq!(options[0], "Material Default");
    assert_eq!(options.len(), 11);
    assert_eq!(
        options.last().map(String::as_str),
        Some(BODY_COLOR_CUSTOM_LABEL)
    );
    assert_eq!(body_color_custom_index(), 10);
    assert_eq!(body_color_from_index(0), None);
    assert_eq!(body_color_index_for(None), 0);
    for index in 1..body_color_custom_index() {
        let rgb = body_color_from_index(index);
        assert!(rgb.is_some(), "index {index} must name a preset");
        assert_eq!(body_color_index_for(rgb), index);
    }
    assert_eq!(body_color_from_index(99), None);
    assert_eq!(body_color_from_index(-1), None);
    assert_eq!(options[6], "Yellow");
}

#[test]
fn an_unlisted_body_color_triple_maps_to_the_custom_entry() {
    let custom = Some([0.5, 0.5, 0.5]);
    assert_eq!(body_color_index_for(custom), body_color_custom_index());
    // The custom entry names no table triple; an Apply keeps the design's own.
    assert_eq!(body_color_from_index(body_color_custom_index()), None);
    // A solved triple (any finite triple) round-trips through the index.
    let solved = Some([0.123, 0.456, 0.789]);
    assert_eq!(body_color_index_for(solved), body_color_custom_index());
}

/// A solved two-zone pattern, to stand for a stone's own `color_pattern_override`.
fn solved_pattern() -> ColorPattern {
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        pattern.set_color_bands(at, vec![[520.0, 40.0, 0.25]]);
    }
    pattern
}

/// A patterned stone, as the desktop and the web editors hold it.
fn patterned_selection() -> MaterialSelection {
    MaterialSelection {
        name: Some("Quartz".to_string()),
        ..MaterialSelection::none()
    }
    .with_color_pattern(Some(solved_pattern()))
}

#[test]
fn a_preset_choice_clears_the_pattern() {
    let current = patterned_selection();
    for index in [0, 2] {
        let next = with_body_color_choice(current.clone(), index, &current);
        assert_eq!(next.color_pattern_override, None, "index {index}");
        assert_eq!(next.body_color_override, body_color_from_index(index));
        assert_eq!(next.body_color_bands_override, None);
        assert_eq!(next.name.as_deref(), Some("Quartz"));
    }
}

#[test]
fn the_custom_choice_keeps_color_and_pattern() {
    let triple = Some([0.5f32, 0.5, 0.5]);
    let bands = Some(vec![[520.0f32, 40.0, 0.25]]);
    let current = patterned_selection().with_body_color_bands(triple, bands.clone(), Some(1.5));
    let next = with_body_color_choice(
        MaterialSelection {
            name: Some("Quartz".to_string()),
            ..MaterialSelection::none()
        },
        body_color_custom_index(),
        &current,
    );
    assert_eq!(next.body_color_override, triple);
    assert_eq!(next.body_color_bands_override, bands);
    assert_eq!(next.absorption_path_scale_override, Some(1.5));
    assert_eq!(next.color_pattern_override, current.color_pattern_override);
    assert!(next.color_pattern_override.is_some());
}

/// The fixed-index custom entry keeps a color variant only while the material stays, the same
/// rule as the keyed Custom row: a Sapphire variant never lands on Spinel.
#[test]
fn the_custom_index_drops_a_variant_when_the_material_changes() {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };
    use pleochroma_cut_core::material::VariantChoice;
    let choice = VariantChoice {
        key: "user.mine".to_string(),
        label: "Mine".to_string(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
            vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    };
    let current = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    }
    .with_color_variant(Some(choice.clone()));
    let switched = with_body_color_choice(
        MaterialSelection {
            name: Some("Spinel".to_string()),
            ..MaterialSelection::none()
        },
        body_color_custom_index(),
        &current,
    );
    assert_eq!(switched.color_variant_override, None);
    assert_eq!(switched.body_color_override, None);
    let kept = with_body_color_choice(
        MaterialSelection {
            name: Some("Sapphire".to_string()),
            ..MaterialSelection::none()
        },
        body_color_custom_index(),
        &current,
    );
    assert_eq!(kept.color_variant_override, Some(choice));
}

// --- gear_index_from_teeth / gear_choice_to_teeth ---

#[test]
fn gear_index_and_choice_round_trip_for_every_preset() {
    for (i, &teeth) in GEAR_PRESETS.iter().enumerate() {
        let i = i32::try_from(i).expect("a preset index fits i32");
        assert_eq!(gear_index_from_teeth(teeth), i);
        assert_eq!(gear_choice_to_teeth(i, "").unwrap(), teeth);
    }
}

#[test]
fn gear_index_from_teeth_is_the_custom_slot_for_an_unlisted_gear() {
    assert_eq!(
        gear_index_from_teeth(50),
        i32::try_from(GEAR_PRESETS.len()).expect("the preset count fits i32")
    );
}

#[test]
fn gear_choice_to_teeth_reads_the_custom_text_field_outside_the_preset_list() {
    let custom_index = i32::try_from(GEAR_PRESETS.len()).expect("the preset count fits i32");
    assert_eq!(gear_choice_to_teeth(custom_index, "50").unwrap(), 50);
    assert!(gear_choice_to_teeth(custom_index, "0").is_err());
    assert!(gear_choice_to_teeth(custom_index, "-5").is_err());
    assert!(gear_choice_to_teeth(custom_index, "wide").is_err());
}

#[test]
fn gear_choice_to_teeth_bounds_the_custom_count() {
    let custom_index = i32::try_from(GEAR_PRESETS.len()).expect("the preset count fits i32");
    let bound = pleochroma_formats::asc::AscParseError::MAX_GEAR_TEETH;
    assert_eq!(bound.to_string(), "720");
    assert_eq!(
        gear_choice_to_teeth(custom_index, "721"),
        Err("Gear tooth count must be between 1 and 720.".to_string())
    );
    assert_eq!(gear_choice_to_teeth(custom_index, "720"), Ok(720));
}

// --- the gear lists and a typed tooth count ---

#[test]
fn the_gear_lists_are_made_of_the_presets() {
    let options = gear_option_labels();
    assert_eq!(options, ["96", "80", "77", "72", "64", "120", "Custom"]);
    let segments = gear_segment_labels();
    assert_eq!(segments, ["64", "72", "77", "80", "96", "120", "Other"]);
    for &teeth in &GEAR_PRESETS {
        let entry = usize::try_from(gear_index_from_teeth(teeth)).expect("an entry");
        assert_eq!(options[entry], teeth.to_string());
        let segment = usize::try_from(gear_segment_of(teeth)).expect("a segment");
        assert_eq!(segments[segment], teeth.to_string());
    }
    for other in [100, 0, -96] {
        assert_eq!(gear_segment_of(other), 6, "{other}");
    }
}

#[test]
fn a_typed_tooth_count_is_read_or_refused_with_its_reason() {
    let custom_index = i32::try_from(GEAR_PRESETS.len()).expect("the preset count fits i32");
    let not_whole = |text: &str| format!("Gear tooth count '{text}' is not a whole number.");
    let positive = "Gear tooth count must be a positive whole number.".to_owned();
    for (text, answer) in [
        ("96", Ok(96)),
        (" 100 ", Ok(100)),
        ("1", Ok(1)),
        ("720", Ok(720)),
        ("", Err(not_whole(""))),
        ("96.5", Err(not_whole("96.5"))),
        ("0", Err(positive.clone())),
        ("-5", Err(positive)),
        (
            "721",
            Err("Gear tooth count must be between 1 and 720.".to_owned()),
        ),
    ] {
        assert_eq!(parse_gear_teeth(text), answer, "{text:?}");
        assert_eq!(gear_choice_to_teeth(custom_index, text), answer, "{text:?}");
    }
    assert_eq!(gear_choice_to_teeth(0, "x"), Ok(96));
}

// --- gear_remap_preview ---

/// A fresh session whose design carries `gear_teeth` on its index gear and one pinned pavilion
/// tier `P1` with `indices`, added through [`Edit::AddTier`] so the tier carries a stable id.
fn gear_design_with_indices_on(gear_teeth: i32, indices: Vec<f64>) -> Design {
    let sides = usize::try_from(gear_teeth.unsigned_abs()).expect("the gear fits usize");
    let mut session = EditorSession::with_history(
        Design::fresh(
            PreformSpec::cylinder(sides, 1.5, 1.0, 1.5),
            gear_teeth,
            8,
            1.54,
        ),
        History::default(),
    );
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: ConstraintTier {
                angle_deg: -40.0,
                name: "P1".to_string(),
                indices,
                constraint: MeetConstraint::ScaleReference(0.5),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        })
        .expect("a pinned tier is a valid addition");
    session.design
}

/// [`gear_design_with_indices_on`] on the default 96-tooth index gear.
fn gear_design_with_indices(indices: Vec<f64>) -> Design {
    gear_design_with_indices_on(96, indices)
}

/// `design` with one more concave tier `name` at `indices`.
fn with_groove(mut design: Design, name: &str, indices: Vec<f64>) -> Design {
    let index = design.concave_tiers.len();
    design
        .apply_edit(Edit::AddConcaveTier {
            index,
            tier: ConcaveTier {
                name: name.to_string(),
                angle_deg: -40.0,
                indices,
                instructions: String::new(),
                tool: ConcaveTool::Cylinder,
                tool_azimuth_deg: 0.0,
                displacement: [0.0, 0.0, 0.1],
                diameter_ratio: 0.5,
                tool_angle_deg: None,
                motion: ToolMotion::Reciprocating,
            },
        })
        .expect("the groove adds");
    design
}

/// A concave tier has a row after the flat tiers, with the positions Confirm writes and the
/// mark for rounding.
#[test]
fn gear_remap_preview_lists_the_concave_tiers_after_the_flat_ones() {
    let design = with_groove(
        gear_design_with_indices(vec![0.0, 12.0, 24.0]),
        "Groove",
        vec![1.0, 13.0],
    );
    let before = design.clone();
    let rows =
        gear_remap_preview(&design, 96, 80, RemapRounding::Nearest).expect("a 96-tooth design");
    assert_eq!(
        rows,
        [
            GearRemapPreviewRow {
                name: "P1".to_string(),
                old_indices: "0, 12, 24".to_string(),
                new_indices: "0, 10, 20".to_string(),
                non_integral: false,
            },
            GearRemapPreviewRow {
                name: "Groove".to_string(),
                old_indices: "1, 13".to_string(),
                new_indices: "1, 11".to_string(),
                non_integral: true,
            },
        ]
    );
    let mut confirmed = design.clone();
    confirmed
        .apply_edit(Edit::RemapIndices {
            from_gear: 96,
            to_gear: 80,
            rounding: RemapRounding::Nearest,
        })
        .expect("the remap applies");
    assert_eq!(confirmed.concave_tiers[0].indices, [1.0, 11.0]);
    assert_eq!(design, before);
}

/// The row of a concave tier shows what the edit writes where positions fall together.
#[test]
fn a_concave_row_shows_merged_positions() {
    struct Case {
        positions: [f64; 2],
        rounding: RemapRounding,
        written: &'static str,
        rounded: bool,
    }
    for case in [
        Case {
            positions: [0.0, 1.0],
            rounding: RemapRounding::Floor,
            written: "0",
            rounded: true,
        },
        Case {
            positions: [0.0, 95.0],
            rounding: RemapRounding::Ceil,
            written: "0",
            rounded: true,
        },
        Case {
            positions: [0.0, 48.0],
            rounding: RemapRounding::Nearest,
            written: "0, 40",
            rounded: false,
        },
    ] {
        let design = with_groove(
            gear_design_with_indices(vec![0.0]),
            "Groove",
            case.positions.to_vec(),
        );
        let rows = gear_remap_preview(&design, 96, 80, case.rounding).expect("a 96-tooth design");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].new_indices, case.written, "{:?}", case.positions);
        assert_eq!(rows[1].non_integral, case.rounded, "{:?}", case.positions);
    }
}

/// A row is called what the tier table calls the tier.
#[test]
fn the_remap_preview_names_a_tier_as_the_tier_table_does() {
    let mut design = with_groove(gear_design_with_indices(vec![12.0]), "", vec![12.0]);
    for (stored, shown) in [("P1", "P1"), ("", "P1"), ("1", "P1"), ("Main", "Main")] {
        design.tiers[0].name = stored.to_string();
        let rows =
            gear_remap_preview(&design, 96, 80, RemapRounding::Nearest).expect("a 96-tooth design");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, shown, "{stored:?}");
        assert_eq!(rows[1].name, "P2", "{stored:?}");
        for row in &rows {
            assert_eq!(row.new_indices, "10", "{stored:?}");
            assert!(!row.non_integral, "{stored:?}");
        }
    }
}

/// `non_integral` comes from the unrounded ratio under every rounding mode: a clean remap
/// lands on whole teeth with the same text each way, a lossy one is flagged even though the
/// rounded positions it writes are whole teeth.
#[test]
fn gear_remap_preview_flags_non_integral_positions_independently_of_rounding() {
    // 12 * 80/96 = 10.0 exactly -- every position lands on a whole tooth.
    let clean = gear_design_with_indices(vec![0.0, 12.0, 24.0]);
    // 5 * 80/96 = 4.1667 and 7 * 80/96 = 5.8333 are not whole teeth.
    let lossy = gear_design_with_indices(vec![0.0, 5.0, 7.0]);
    for rounding in [
        RemapRounding::Nearest,
        RemapRounding::Floor,
        RemapRounding::Ceil,
    ] {
        let rows = gear_remap_preview(&clean, 96, 80, rounding).expect("a 96-tooth design");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name.as_str(), "P1");
        assert!(
            !rows[0].non_integral,
            "{rounding:?}: expected a clean remap: {}",
            rows[0].new_indices
        );
        assert_eq!(rows[0].new_indices.as_str(), "0, 10, 20", "{rounding:?}");
        let rows = gear_remap_preview(&lossy, 96, 80, rounding).expect("a 96-tooth design");
        assert_eq!(rows.len(), 1);
        assert!(
            rows[0].non_integral,
            "{rounding:?}: expected a lossy remap: {}",
            rows[0].new_indices
        );
    }
}

#[test]
fn gear_remap_preview_flags_a_lossy_remap_as_non_integral() {
    let design = gear_design_with_indices(vec![1.0]);
    let rows =
        gear_remap_preview(&design, 96, 80, RemapRounding::Nearest).expect("a 96-tooth design");
    assert!(rows[0].non_integral);
}

/// 96 to 80 is exact for a multiple of 6 and rounds any other position.
#[test]
fn a_multiple_that_fits_is_not_marked_as_rounded() {
    let fits = gear_design_with_indices(vec![0.0, 6.0, 48.0]);
    let rows =
        gear_remap_preview(&fits, 96, 80, RemapRounding::Nearest).expect("a 96-tooth design");
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].non_integral);
    assert_eq!(rows[0].new_indices.as_str(), "0, 5, 40");

    let off = gear_design_with_indices(vec![0.0, 6.0, 49.0]);
    let rows =
        gear_remap_preview(&off, 96, 80, RemapRounding::Nearest).expect("a 96-tooth design");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].non_integral);
}

#[test]
fn gear_remap_preview_does_not_mutate_the_original_design() {
    let design = gear_design_with_indices(vec![0.0, 12.0]);
    let before = design.clone();
    let _ = gear_remap_preview(&design, 96, 80, RemapRounding::Nearest).expect("a 96-tooth design");
    assert_eq!(design, before);
}

/// Whole teeth stay whole when the reduction is exact in whole teeth even where the floating
/// ratio is not: 3, 6 and 9 on a 96-tooth wheel map to 2, 4 and 6 on a 64-tooth wheel, while
/// 4 maps to 8/3. 100 on a 100-tooth wheel maps to 29, though 100 x 0.29 in binary floating
/// point is 28.999999999999996.
#[test]
fn integrality_is_decided_in_whole_teeth() {
    for position in [3.0, 6.0, 9.0] {
        let design = gear_design_with_indices(vec![position]);
        let rows =
            gear_remap_preview(&design, 96, 64, RemapRounding::Nearest).expect("a 96-tooth design");
        assert!(!rows[0].non_integral, "{position} maps to a whole tooth");
    }
    let design = gear_design_with_indices(vec![4.0]);
    let rows =
        gear_remap_preview(&design, 96, 64, RemapRounding::Nearest).expect("a 96-tooth design");
    assert!(rows[0].non_integral, "4 maps to 8/3");
    let design = gear_design_with_indices_on(49, vec![47.0]);
    let rows =
        gear_remap_preview(&design, 49, 98, RemapRounding::Nearest).expect("a 49-tooth design");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].new_indices, "94");
    assert!(!rows[0].non_integral, "47 doubles to 94");
    let design = gear_design_with_indices_on(100, vec![100.0]);
    let rows =
        gear_remap_preview(&design, 100, 29, RemapRounding::Nearest).expect("a 100-tooth design");
    assert!(
        !rows[0].non_integral,
        "100 teeth is the whole wheel: 29 teeth"
    );
}

#[test]
fn a_refused_remap_says_why() {
    let design = gear_design_with_indices(vec![0.0]);
    assert_eq!(
        gear_remap_preview(&design, 80, 64, RemapRounding::Nearest),
        Err("the remap starts from a gear other than the design's own".to_string())
    );
}

/// The shared tooltip helpers are exported at the material module's public path, so the apps
/// keep one copy of each.
#[test]
fn the_color_text_helpers_are_exported_at_the_material_module() {
    use pleochroma::{
        color::body_color::{Illuminant, body_colors},
        optics::{
            absorption::{AbsorptionBand, AbsorptionTensor},
            materials::variants::VariantProvenance,
        },
    };
    assert_eq!(
        crate::material::estimated_note(&VariantProvenance::User),
        None
    );
    let tensor = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
        vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
    );
    let colors = body_colors(&tensor, 9.905, Illuminant::D65);
    let text = crate::material::direction_colors_text(&tensor, &colors);
    assert!(text.starts_with("Along the Axis: "), "{text}");
    assert!(text.ends_with('.'), "{text}");
}
