//! Tests of the Crystal Axis part of a plan file (schema version 5).
//!
//! A plan without it is written as a version 1 plan. The rough orientation, the rules and the
//! stone choices round trip, and the loader refuses what it cannot use.

use super::super::{
    axis::{
        AxisDto, ChoiceDto, PlannedRulesDto, RuleSettingDto, axis_to_dto, orientation_to_dto,
        overrides_from_dtos, setting_from_dto, setting_to_dto,
    },
    dto::PoseChoiceDto,
    fixtures::{
        busy_overrides, document, edited, free_pose, plain_block, rule, sample_layout, stone_dto,
        write,
    },
    format::{parse_and_validate_plan, payload_version_of},
};
use crate::crystal_axis::{CrystalOrientation, OrientationRuleKind, RuleStrength};
use crate::rough_plan::orientation::{PlanSettingsOverrides, RuleChoice, RuleSetting};

/// A Required rule keeps the weight Preferred had through a save, and a file with a Required
/// rule and no weight loads.
#[test]
fn a_required_rule_keeps_its_remembered_weight_and_old_files_load() {
    let required = rule(
        OrientationRuleKind::InTablePlane,
        10.0,
        RuleStrength::Required,
    );
    let setting = RuleSetting {
        choice: required,
        reason: String::new(),
        remembered_weight: Some(2.5),
    };
    let dto = setting_to_dto(&setting, None);
    assert_eq!(dto.weight_per_deg, Some(2.5));
    assert_eq!(setting_from_dto(&dto, "axis.plan").expect("reads"), setting);
    let old = RuleSettingDto {
        weight_per_deg: None,
        ..dto
    };
    let loaded = setting_from_dto(&old, "axis.plan").expect("an old file loads");
    assert_eq!(loaded.choice, required);
    assert_eq!(loaded.remembered_weight, None);
    // The weight does not change what a Required rule means, so a value that is no weight
    // is dropped instead of refusing the plan.
    for odd in [Some(2.5), Some(500.0), Some(f64::NAN), Some(-1.0)] {
        let dto = RuleSettingDto {
            weight_per_deg: odd,
            ..old.clone()
        };
        let read = setting_from_dto(&dto, "axis.plan").expect("still loads");
        assert_eq!(read.choice, required, "{odd:?}");
    }
}

#[test]
fn a_plan_without_axis_data_is_written_and_stored_as_it_always_was() {
    let text = write(&plain_block(), &[sample_layout()]);
    assert_eq!(payload_version_of(&text), Some(1), "{text}");
    for word in ["orientation", "[axis", "axis.", "reason", "locked"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
    // Default settings produce no axis table.
    let dto = document(&text);
    assert_eq!(axis_to_dto(&PlanSettingsOverrides::default()), None);
    assert_eq!(dto.axis, None);
    assert_eq!(dto.rough.orientation, None);
    let loaded = parse_and_validate_plan(&text).expect("it loads");
    assert!(loaded.overrides.is_default());
    assert_eq!(loaded.model.orientation, None);
}

#[test]
fn the_rough_orientation_makes_a_version_5_plan_and_round_trips() {
    let orientation = CrystalOrientation::from_angles(40.0, 25.0, Some(10.0));
    let model = plain_block().with_orientation(Some(orientation));
    let text = write(&model, &[sample_layout()]);
    assert_eq!(payload_version_of(&text), Some(5), "{text}");
    assert!(text.contains("[rough.orientation]"), "{text}");
    let loaded = parse_and_validate_plan(&text).expect("it loads");
    assert_eq!(loaded.version, 5);
    let back = loaded.model.orientation.expect("the orientation is kept");
    let (a, b) = (orientation_to_dto(&orientation), orientation_to_dto(&back));
    assert!((a.tilt - b.tilt).abs() < 1e-9);
    assert!((a.azimuth - b.azimuth).abs() < 1e-9);
    assert_eq!(a.second_turn, b.second_turn);
}

#[test]
fn the_rules_and_reasons_round_trip_through_the_file() {
    let overrides = busy_overrides();
    let text = edited(|dto| dto.axis = axis_to_dto(&overrides));
    assert_eq!(payload_version_of(&text), Some(5), "{text}");
    assert!(text.contains("[axis.rule]"), "{text}");
    assert!(text.contains("[[axis.designs]]"), "{text}");
    let loaded = parse_and_validate_plan(&text).expect("it loads");
    assert_eq!(loaded.overrides, overrides);

    // A Reason alone is a setting too; the untouched default writes nothing.
    let mut reason_only = PlanSettingsOverrides::default();
    reason_only.set_plan(RuleSetting {
        choice: RuleChoice::Default,
        reason: "because".to_string(),
        remembered_weight: None,
    });
    assert!(axis_to_dto(&reason_only).is_some());
    for setting in [
        RuleSetting::default(),
        RuleSetting {
            choice: RuleChoice::Ignore,
            reason: String::new(),
            remembered_weight: None,
        },
        busy_overrides().plan,
    ] {
        let dto = setting_to_dto(&setting, None);
        assert_eq!(setting_from_dto(&dto, "rule").expect("valid"), setting);
    }
}

#[test]
fn a_rule_the_loader_cannot_use_is_refused_with_its_path() {
    let bad = |edit: &dyn Fn(&mut AxisDto)| {
        let text = edited(|dto| {
            let mut axis = axis_to_dto(&busy_overrides()).expect("busy settings");
            edit(&mut axis);
            dto.axis = Some(axis);
        });
        parse_and_validate_plan(&text).expect_err("the file is refused")
    };
    let error = bad(&|axis| {
        if let Some(rule) = &mut axis.rule {
            rule.tolerance_deg = Some(120.0);
        }
    });
    assert!(error.contains("axis.rule.tolerance_deg"), "{error}");
    let error = bad(&|axis| axis.designs[1].tilt_deg = Some(f64::NAN));
    assert!(error.contains("axis.designs[1].tilt_deg"), "{error}");
    let error = bad(&|axis| axis.designs[2].preset = None);
    assert!(error.contains("axis.designs[2].preset"), "{error}");
    let error = bad(&|axis| axis.designs[0].entry_id = None);
    assert!(error.contains("axis.designs[0].entry_id"), "{error}");
    let error = bad(&|axis| axis.designs[1].entry_id = Some(1));
    assert!(error.contains("a second time"), "{error}");
    let error = bad(&|axis| {
        if let Some(rule) = &mut axis.rule {
            rule.reason = "x".repeat(501);
        }
    });
    assert!(error.contains("axis.rule.reason"), "{error}");
    let error = bad(&|axis| {
        if let Some(rule) = &mut axis.rule {
            rule.choice = ChoiceDto::Set;
            rule.kind = None;
        }
    });
    assert!(error.contains("axis.rule.kind"), "{error}");

    // An older version cannot hold the tables.
    let text = edited(|dto| dto.axis = axis_to_dto(&busy_overrides())).replacen(
        "version = 5",
        "version = 4",
        1,
    );
    let error = parse_and_validate_plan(&text).expect_err("refused");
    assert!(error.contains("axis needs plan version 5"), "{error}");
}

#[test]
fn stone_choices_in_the_file_are_checked_and_come_back_as_settings() {
    let text = edited(|dto| {
        dto.axis = Some(AxisDto {
            stones: vec![stone_dto(0, 1, true)],
            ..AxisDto::default()
        });
        dto.pose_choices = vec![PoseChoiceDto {
            layout: 0,
            stone: 2,
            pose: 3,
        }];
    });
    assert!(text.contains("[[axis.stones]]"), "{text}");
    let loaded = parse_and_validate_plan(&text).expect("it loads");
    let kept = loaded
        .overrides
        .stone_choice(0, 1)
        .expect("the rich choice");
    assert!(kept.locked && kept.free_pose == Some(free_pose()) && kept.reason == "keep");
    assert_eq!(loaded.overrides.stone_choice(0, 2).map(|c| c.pose), Some(3));

    // A stone the plan does not have, and a stone chosen twice, are refused.
    for (stones, wanted) in [
        (vec![stone_dto(1, 0, false)], "axis.stones[0].layout"),
        (vec![stone_dto(0, 3, false)], "axis.stones[0].stone"),
        (
            vec![stone_dto(0, 1, false), stone_dto(0, 1, true)],
            "a second time",
        ),
    ] {
        let text = edited(|dto| {
            dto.axis = Some(AxisDto {
                stones,
                ..AxisDto::default()
            });
        });
        let error = parse_and_validate_plan(&text).expect_err("refused");
        assert!(error.contains(wanted), "{error}");
    }
    let text = edited(|dto| {
        let mut stone = stone_dto(0, 0, false);
        stone.pose = Some(4);
        dto.axis = Some(AxisDto {
            stones: vec![stone],
            ..AxisDto::default()
        });
    });
    let error = parse_and_validate_plan(&text).expect_err("refused");
    assert!(error.contains("axis.stones[0].pose"), "{error}");
}

#[test]
fn free_pose_axes_must_be_orthonormal_and_right_handed() {
    for (axes, wanted) in [
        ([[0.0; 3]; 3], "unit vector"),
        (
            [[1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            "perpendicular",
        ),
        (
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
            "right-handed",
        ),
    ] {
        let text = edited(|dto| {
            let mut choice = stone_dto(0, 0, true);
            choice.free_pose.as_mut().expect("free pose fixture").axes = axes;
            dto.axis = Some(AxisDto {
                stones: vec![choice],
                ..AxisDto::default()
            });
        });
        let error = parse_and_validate_plan(&text).expect_err("invalid basis");
        assert!(
            error.contains("axis.stones[0].free_pose.axes") && error.contains(wanted),
            "{error}"
        );
    }
}

#[test]
fn overrides_from_nothing_are_the_default() {
    assert!(
        overrides_from_dtos(None, &[])
            .expect("nothing to read")
            .is_default()
    );
}

/// A planned table in the file is checked like the rules around it.
#[test]
fn a_planned_table_with_a_bad_rule_is_refused_with_its_path() {
    let mut bad = setting_to_dto(&busy_overrides().plan, None);
    bad.tolerance_deg = Some(120.0);
    let text = edited(|dto| {
        dto.axis = Some(AxisDto {
            planned: Some(PlannedRulesDto {
                rule: Some(bad),
                designs: Vec::new(),
            }),
            ..AxisDto::default()
        });
    });
    let error = parse_and_validate_plan(&text).expect_err("refused");
    assert!(error.contains("axis.planned.rule.tolerance_deg"), "{error}");
}
