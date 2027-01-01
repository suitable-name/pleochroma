//! Tests of the format's portability: a desktop plan with a color section survives the
//! parse and write path unchanged, and the naming rules take their time from the caller.

use super::{
    axis::{AxisDto, ChoiceDto, FreePoseDto, PlannedRulesDto, RuleSettingDto, StoneChoiceDto},
    dto::{
        COLOUR_SCHEMA_VERSION, CRYSTAL_AXIS_SCHEMA_VERSION, PoseChoiceDto, RoughColourDto,
        SavedPlanDto,
    },
    fixtures::{plain_block, sample_layout, write},
    format::{parse_and_validate_plan, serialize_loaded_plan},
    naming::{EXPORT_SUFFIX, default_plan_name, export_file_name},
};
use crate::rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned};
use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};

/// A pale rind with one zone above the plane `y = 1`, as a plan's color section (`[colour]`).
fn colour_dto() -> RoughColourDto {
    let absorber = |centre_nm: f32, peak: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            centre_nm, 40.0, peak,
        )]))
    };
    let mut zoned = ZonedAbsorption::new(absorber(480.0, 0.05));
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Y,
            offset: 1.0,
        },
        absorption: absorber(600.0, 0.8),
    });
    RoughColourDto {
        version: ZONING_FORMAT_VERSION,
        zoned_json: encode_zoned(&zoned).expect("the zones are valid"),
        fit_json: "{\"fit\":true}".to_string(),
        created: 1_700_000_123,
    }
}

/// The `[colour]` table of `text`, from its header to the end of the text.
fn colour_section(text: &str) -> &str {
    let start = text
        .find("[colour]")
        .expect("the text carries a color table");
    text[start..].trim_end()
}

#[test]
fn a_desktop_plan_text_parses_and_writes_back_identically() {
    let mut document: SavedPlanDto =
        toml::from_str(&write(&plain_block(), &[sample_layout()])).expect("the fixture parses");
    document.colour = Some(colour_dto());
    document.version = document.content_version();
    let text = toml::to_string_pretty(&document).expect("the fixture writes");
    assert_eq!(document.version, COLOUR_SCHEMA_VERSION);

    let loaded = parse_and_validate_plan(&text).expect("the desktop plan loads");
    let colour = loaded.colour.clone().expect("the color section loads");
    let written = serialize_loaded_plan(&loaded).expect("the plan writes back");
    let back = parse_and_validate_plan(&written).expect("the written plan loads");

    assert_eq!(colour_section(&written), colour_section(&text));
    assert_eq!(back.colour, Some(colour));
    assert_eq!(back.layouts, loaded.layouts);
    assert_eq!(back, loaded);
}

#[test]
fn the_file_name_ends_in_psrd_without_a_clock() {
    let name = export_file_name("Plan 1");
    assert_eq!(name, "Plan 1.psrd");
    assert!(name.ends_with(EXPORT_SUFFIX));
    let dated = default_plan_name(&plain_block(), "Quartz", 0);
    assert_eq!(dated, "Block 20x12x10 mm Quartz 1970-01-01");
    assert!(dated.ends_with("1970-01-01"));
}

#[test]
fn a_desktop_plan_with_stone_choices_parses_and_writes_back_identically() {
    let mut document: SavedPlanDto =
        toml::from_str(&write(&plain_block(), &[sample_layout()])).expect("the fixture parses");
    document.pose_choices = vec![PoseChoiceDto {
        layout: 0,
        stone: 0,
        pose: 2,
    }];
    document.axis = Some(AxisDto {
        stones: vec![
            StoneChoiceDto {
                layout: 0,
                stone: 1,
                pose: Some(3),
                locked: true,
                reason: "kept the color".to_string(),
                free_pose: None,
            },
            StoneChoiceDto {
                layout: 0,
                stone: 2,
                pose: None,
                locked: false,
                reason: String::new(),
                free_pose: Some(FreePoseDto {
                    center_mm: [1.0, 2.0, 3.0],
                    axes: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
                    mm_per_unit: 2.5,
                }),
            },
        ],
        ..AxisDto::default()
    });
    document.version = document.content_version();
    let text = toml::to_string_pretty(&document).expect("the fixture writes");
    assert_eq!(document.version, CRYSTAL_AXIS_SCHEMA_VERSION);
    assert!(text.contains("[[axis.stones]]"), "{text}");

    let loaded = parse_and_validate_plan(&text).expect("the desktop plan loads");
    assert_eq!(
        loaded.overrides.stones.len(),
        3,
        "the box pose and both rich choices load"
    );
    let written = serialize_loaded_plan(&loaded).expect("the plan writes back");
    assert!(written.contains("[[axis.stones]]"), "{written}");
    let back = parse_and_validate_plan(&written).expect("the written plan loads");
    assert_eq!(back.overrides.stones, loaded.overrides.stones);
    assert_eq!(back, loaded);
}

#[test]
fn the_planned_overrides_of_a_loaded_plan_are_its_planned_rules_without_stones() {
    let held = RuleSettingDto {
        choice: ChoiceDto::Ignore,
        reason: "held".to_string(),
        ..RuleSettingDto::default()
    };
    let earlier = RuleSettingDto {
        choice: ChoiceDto::Ignore,
        reason: "earlier".to_string(),
        ..RuleSettingDto::default()
    };
    let stone = StoneChoiceDto {
        layout: 0,
        stone: 1,
        pose: None,
        locked: true,
        reason: "locked".to_string(),
        free_pose: None,
    };
    let document_of = |planned: Option<PlannedRulesDto>| -> String {
        let mut document: SavedPlanDto =
            toml::from_str(&write(&plain_block(), &[sample_layout()])).expect("the fixture parses");
        document.axis = Some(AxisDto {
            rule: Some(held.clone()),
            stones: vec![stone.clone()],
            planned,
            ..AxisDto::default()
        });
        document.version = document.content_version();
        toml::to_string_pretty(&document).expect("the fixture writes")
    };

    // Rules edited after planning: the planned table names the rules the layouts keep.
    let text = document_of(Some(PlannedRulesDto {
        rule: Some(earlier),
        designs: Vec::new(),
    }));
    let loaded = parse_and_validate_plan(&text).expect("the plan loads");
    assert_eq!(loaded.overrides.plan.reason, "held");
    let planned = loaded.planned_overrides();
    assert_eq!(planned.plan.reason, "earlier");
    assert!(
        planned.stones.is_empty(),
        "stone choices belong to the results on screen"
    );
    assert!(!loaded.overrides.stones.is_empty());

    // No planned table: the plan's own rules are the rules it was planned with.
    let loaded = parse_and_validate_plan(&document_of(None)).expect("the plan loads");
    let planned = loaded.planned_overrides();
    assert_eq!(planned.plan.reason, "held");
    assert!(planned.stones.is_empty());
}
