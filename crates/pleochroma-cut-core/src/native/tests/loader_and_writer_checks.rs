//! What the design file conversions carry and check: the tier id
//! range, the refractive-index range choice, what the checked writer refuses, what the loader
//! says it repaired, and how the design's own color pattern is written.

use super::fixtures::simple_design;
use crate::{
    design::{ConcaveTier, ConcaveTool, ConstraintTier, Design, ToolMotion},
    material::{
        decode_pattern,
        pattern::{
            ColorPattern, PATTERN_BASE_FORMAT_VERSION, PatternAxis, PatternColor, TemplateId,
            ZoneColor, template,
        },
    },
    native::{
        DesignExtras, RiRangeChoice, custom_snapshot_notes, design_from_file, design_to_file,
        design_to_string,
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_formats::native::{
    ColorRecipeDto, CustomMaterialSnapshot, DispersionModelDto, RayBandsTable,
    design::{CrystalAxisPlanTable, DesignFile, DesignFileError, DesignMetadata},
};

fn file_of(design: &Design) -> DesignFile {
    design_to_file(design, None, &DesignExtras::default())
}

fn crown_tier(name: &str, angle_deg: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0, 24.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// C1, C2 and C3 on a 96-tooth gear, with ids.
fn crown_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers = vec![
        crown_tier("C1", 40.0),
        crown_tier("C2", 38.0),
        crown_tier("C3", 30.0),
    ];
    design.ensure_tier_ids();
    design
}

fn groove(name: &str) -> ConcaveTier {
    ConcaveTier {
        name: name.to_string(),
        angle_deg: -62.0,
        indices: vec![3.0, 11.5, 19.0],
        instructions: "cut to depth".to_string(),
        tool: ConcaveTool::Cone,
        tool_azimuth_deg: -15.0,
        displacement: [-0.25, 0.12, 0.05],
        diameter_ratio: 0.25,
        tool_angle_deg: Some(60.0),
        motion: ToolMotion::Plunge,
    }
}

fn refuses_relations(result: Result<String, DesignFileError>) {
    match result {
        Err(DesignFileError::InvalidField { field, .. }) => {
            assert_eq!(field, "tiers.angle_relation");
        }
        other => panic!("expected the relation check to refuse the design, got {other:?}"),
    }
}

// --- Tier ids ------------------------------------------------------------------------------------

/// A concave tier id at the top of the integer range is renumbered, and the design can be
/// saved (the file format has no integer above `i64::MAX`).
#[test]
fn a_concave_tier_id_at_the_top_of_the_integer_range_is_renumbered() {
    let mut design = crown_design();
    design.concave_tiers = vec![groove("Groove")];
    design.ensure_concave_tier_ids();
    let mut file = file_of(&design);
    file.concave_tiers[0].concave_tier_id = Some(9_223_372_036_854_775_807);
    let loaded = design_from_file(file).expect("opens");
    assert!(
        loaded
            .design
            .concave_tier_ids
            .iter()
            .chain(&loaded.design.tier_ids)
            .all(|id| u32::try_from(id.value()).is_ok()),
        "{:?}",
        loaded.design.concave_tier_ids
    );
    assert!(u32::try_from(loaded.design.peek_next_tier_id().value()).is_ok());
    assert!(design_to_string(&loaded.design, None, &DesignExtras::default()).is_ok());
}

// --- Range choice ------------------------------------------------------------------------------------

/// `design_to_file` writes the design's range choice into `[meta]`, and the file opens
/// with the same choice, without any caller copying it between the two.
#[test]
fn the_file_of_a_design_carries_its_refractive_index_range_choice() {
    for choice in [
        RiRangeChoice::Designer {
            low: 1.5,
            high: Some(1.7),
        },
        RiRangeChoice::Estimate,
    ] {
        let mut design = simple_design();
        design.ri_range_choice = choice;
        let file = file_of(&design);
        assert_eq!(file.meta.ri_range_choice(), choice);
        let loaded = design_from_file(file).expect("opens");
        assert_eq!(loaded.design.ri_range_choice, choice);
    }
}

/// A design whose choice is `Off` leaves the `[meta]` it is given as it is, so a caller
/// that keeps the range in its metadata keeps it.
#[test]
fn an_off_choice_leaves_the_given_meta_range_alone() {
    let mut metadata = DesignMetadata::default();
    metadata.set_ri_range_choice(RiRangeChoice::Estimate);
    let extras = DesignExtras {
        metadata: Some(&metadata),
        ..DesignExtras::default()
    };
    let file = design_to_file(&simple_design(), None, &extras);
    assert_eq!(file.meta.ri_range_choice(), RiRangeChoice::Estimate);
}

// --- Writer checks ------------------------------------------------------------------------------------

/// Tiers that read each other in a loop are not written.
#[test]
fn relations_in_a_loop_are_not_written() {
    let mut design = crown_design();
    let first = design.parse_relation("C2 + 1").expect("reads");
    let second = design.parse_relation("C1 + 1").expect("reads");
    let (id_first, id_second) = (design.tier_ids[0], design.tier_ids[1]);
    design.tier_relations.insert(id_first, first);
    design.tier_relations.insert(id_second, second);
    refuses_relations(design_to_string(&design, None, &DesignExtras::default()));
}

/// A relation whose result leaves the range of an angle is not written.
#[test]
fn a_relation_that_leaves_the_angle_range_is_not_written() {
    let mut design = crown_design();
    let relation = design.parse_relation("C1 + 70").expect("reads");
    let driven = design.tier_ids[1];
    design.tier_relations.insert(driven, relation);
    refuses_relations(design_to_string(&design, None, &DesignExtras::default()));
}

/// A design whose concave tier fails `validate_concave_tiers` is refused by name.
#[test]
fn an_invalid_concave_tier_is_refused_for_the_concave_tiers_field() {
    let mut design = crown_design();
    design.concave_tiers = vec![groove("Groove")];
    design.ensure_concave_tier_ids();
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_ok());
    // A name that clashes with a flat tier fails the validation.
    design.concave_tiers[0].name = "C1".to_owned();
    assert!(design.validate_concave_tiers().is_err());
    match design_to_string(&design, None, &DesignExtras::default()) {
        Err(DesignFileError::InvalidField { field, .. }) => assert_eq!(field, "concave_tiers"),
        other => panic!("expected InvalidField for concave_tiers, got {other:?}"),
    }
}

// --- Load notes ------------------------------------------------------------------------------------

/// Each unusable part of a custom material snapshot is named by its own load note.
#[test]
fn every_unusable_part_of_a_snapshot_gets_its_own_note() {
    let base = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic");
    let mut rows = base.clone();
    rows.absorption_ray_bands_per_mm = Some(RayBandsTable::default());
    let mut recipe = base.clone();
    recipe.color_recipe = Some(ColorRecipeDto {
        recipe_json: "not a recipe".to_owned(),
        fallback_rgb: [0.0; 3],
    });
    let mut inclusions = base.clone();
    inclusions.inclusions = Some("not a table".to_owned());
    let mut structure = base;
    structure.structure = Some("not a structure".to_owned());
    for (snapshot, word) in [
        (rows, "per-ray"),
        (recipe, "recipe"),
        (inclusions, "inclusion"),
        (structure, "structure"),
    ] {
        let notes = custom_snapshot_notes(&snapshot);
        assert_eq!(notes.len(), 1, "{word}: {notes:?}");
        assert!(notes[0].contains(word), "{word}: {notes:?}");
    }
}

/// A per-axis dispersion curve that is invalid, or a biaxial pair with one curve, is named
/// by a load note; a usable curve raises none.
#[test]
fn an_unusable_per_axis_dispersion_curve_gets_a_note() {
    let base = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic");
    let bad = || DispersionModelDto::Cauchy {
        a: 0.5,
        b: 0.0,
        c: 0.0,
    };
    let good = || DispersionModelDto::Cauchy {
        a: 1.7,
        b: 0.004,
        c: 0.0,
    };
    let mut invalid = base.clone();
    invalid.dispersion_model_e = Some(bad());
    let mut lonely = base.clone();
    lonely.dispersion_model_alpha = Some(good());
    let mut usable = base;
    usable.dispersion_model_e = Some(good());
    for snapshot in [&invalid, &lonely] {
        let notes = custom_snapshot_notes(snapshot);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("per-axis"), "{notes:?}");
    }
    assert_eq!(custom_snapshot_notes(&usable), [] as [String; 0]);
}

/// A design file whose per-axis curves lie in the wrong order opens with the material and
/// without the curves, and the load note says why. Fails when the material is refused or the
/// curves are left out without a note.
#[test]
fn per_axis_curves_in_the_wrong_order_are_left_out_with_a_note() {
    let mut snapshot =
        CustomMaterialSnapshot::new(1.76, 0.02, -0.008, None, "Trigonal", "UniaxialNegative");
    // Above the ordinary curve of a negative material at every wavelength.
    snapshot.dispersion_model_e = Some(DispersionModelDto::Cauchy {
        a: 1.8,
        b: 0.0105,
        c: 0.0,
    });
    let material = crate::native::try_gem_material_from_custom_snapshot("Crossed", &snapshot)
        .expect("the material opens");
    assert_eq!(material.uniaxial_extraordinary_dispersion, None);
    assert_eq!(
        custom_snapshot_notes(&snapshot),
        [
            "The custom material's per-axis curves are not used. At 380 nm the extraordinary-ray \
          index is not below the ordinary-ray index."
        ]
    );
}

/// A `custom_angle` plan rule without a tilt opens as no rule, and the load says so.
#[test]
fn a_custom_angle_plan_without_a_tilt_is_reported_when_the_file_opens() {
    let mut file = file_of(&simple_design());
    file.crystal_axis_plan = Some(CrystalAxisPlanTable {
        rule: "custom_angle".to_owned(),
        tilt_deg: None,
        azimuth_deg: None,
        preset: None,
        tolerance_deg: 12.0,
        strength: "required".to_owned(),
        weight_per_deg: None,
        source: "design".to_owned(),
        reason: "kept".to_owned(),
        unknown: toml::Table::new(),
    });
    let loaded = design_from_file(file).expect("opens");
    let plan = loaded.design.crystal_axis_plan.expect("the reason is kept");
    assert_eq!(plan.rule, None);
    assert_eq!(loaded.load_notes.len(), 1, "{:?}", loaded.load_notes);
}

// --- Patterns -----------------------------------------------------------------------------------

/// A pattern with a three-color base zone whose version was left at 1.
fn trichroic_pattern_at_version_one() -> ColorPattern {
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    let color = || ZoneColor::unsolved([50.0, 30.0, 20.0]);
    pattern.base.color = PatternColor::Trichroic {
        alpha: color(),
        beta: color(),
        gamma: color(),
    };
    pattern.version = PATTERN_BASE_FORMAT_VERSION;
    pattern
}

/// The design's own pattern is written through the pattern codec, so a pattern that
/// holds a three-color zone carries the version that holds it, and an older reader says
/// "newer version" instead of failing to parse.
#[test]
fn the_design_pattern_is_written_with_the_version_that_holds_it() {
    let pattern = trichroic_pattern_at_version_one();
    assert_eq!(pattern.version, 1);
    assert_eq!(pattern.required_format_version(), 2);
    let mut design = simple_design();
    design.material.color_pattern_override = Some(pattern);
    let file = file_of(&design);
    let text = file
        .material
        .color_pattern_override
        .as_deref()
        .expect("the pattern is written");
    let json: serde_json::Value = serde_json::from_str(text).expect("JSON");
    assert_eq!(json["version"], 2);
    assert_eq!(decode_pattern(text).expect("decodes").version, 2);
}

/// A pattern the codec refuses is still written (as plain text), so the checked writer
/// refuses it by name and nothing is dropped without a word.
#[test]
fn a_pattern_the_codec_refuses_is_refused_by_the_checked_writer() {
    let mut pattern = trichroic_pattern_at_version_one();
    pattern.softness = f32::NAN;
    let mut design = simple_design();
    design.material.color_pattern_override = Some(pattern);
    assert!(file_of(&design).material.color_pattern_override.is_some());
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_err());
}
