//! The rules of the crystal-axis fields: how a typed angle changes the orientation, the notes
//! of a fit and the warning that the axis or the rules changed since planning.
//!
//! The desktop window and the browser screen share them.

use crate::rough_planner::inputs::parse_with_unit;
use pleochroma_cut_core::{
    crystal_axis::CrystalOrientation, rough_plan::orientation::PlanSettingsOverrides,
};

/// The fields of the axis panel, as `RoughPlanModel.axis_edit` numbers them: the tilt.
pub const FIELD_TILT: i32 = 0;
/// The azimuth field.
pub const FIELD_AZIMUTH: i32 = 1;
/// The Second Axis field.
pub const FIELD_SECOND: i32 = 2;

/// How clearly a longest direction must stand out for the fit to call it good, `0..=1`.
const GOOD_CONFIDENCE: f64 = 0.5;

/// `value` as the text a field shows: at most two decimals, none for a whole number.
#[must_use]
pub fn number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    format!("{rounded}")
}

/// Parses an angle field `text` that must lie in `low..=high` degrees.
///
/// # Errors
///
/// The sentence for a text that is no number or lies outside the range.
pub fn angle(text: &str, label: &str, low: f64, high: f64) -> Result<f64, String> {
    let value = parse_with_unit(text, label, "degrees")?;
    if (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(format!("{label} must be between {low} and {high} degrees."))
    }
}

/// The orientation after `text` was typed into `field` of the panel (`current` is what the panel
/// showed).
///
/// # Errors
///
/// The message for a value the field cannot take.
pub fn edited_orientation(
    current: &CrystalOrientation,
    field: i32,
    text: &str,
) -> Result<CrystalOrientation, String> {
    let (mut tilt, mut azimuth, mut second) = (
        current.axis.tilt_deg(),
        current.axis.azimuth_deg(),
        current.second_turn_deg,
    );
    match field {
        FIELD_TILT => tilt = angle(text, "Tilt", 0.0, 90.0)?,
        FIELD_AZIMUTH => azimuth = angle(text, "Turn", 0.0, 360.0)?,
        FIELD_SECOND => {
            second = if text.trim().is_empty() {
                None
            } else {
                Some(angle(text, "Second Axis", 0.0, 180.0)?)
            };
        }
        _ => return Err("That field does not exist.".to_string()),
    }
    Ok(CrystalOrientation::from_angles(tilt, azimuth, second))
}

/// The note under the panel after a Fit to Crystal Length: how clearly the longest direction
/// stands out, and the level of the note (`1` good, `2` weak).
#[must_use]
pub fn fit_note(confidence: f64, elongation: f64) -> (String, i32) {
    let percent = confidence * 100.0;
    if confidence >= GOOD_CONFIDENCE {
        (
            format!(
                "Fitted to the rough's length. Confidence {percent:.0} % (the rough is {elongation:.1} times longer than wide)."
            ),
            1,
        )
    } else {
        (
            format!(
                "Fitted to the rough's longest direction, but it hardly stands out. Confidence {percent:.0} %: check the axis against the crystal."
            ),
            2,
        )
    }
}

/// What changed since the shown results were planned, as the warning under the rule.
///
/// `None` when nothing did. `planned_axis` and `planned_rules` are what the results were planned with, `axis`
/// and `rules` what the window holds now.
#[must_use]
pub fn changed_since_planning(
    planned_axis: Option<CrystalOrientation>,
    axis: Option<CrystalOrientation>,
    planned_rules: &PlanSettingsOverrides,
    rules: &PlanSettingsOverrides,
) -> Option<String> {
    let axis_changed = planned_axis != axis;
    let rules_changed = planned_rules.plan != rules.plan || planned_rules.designs != rules.designs;
    match (axis_changed, rules_changed) {
        (false, false) => None,
        (true, false) => Some(
            "The crystal axis changed since planning. The stones keep the orientation they were planned with; plan again to apply it."
                .to_string(),
        ),
        (false, true) => Some(
            "Rules changed since planning. The stones keep the orientation they were planned with; plan again to apply them."
                .to_string(),
        ),
        (true, true) => Some(
            "The crystal axis and the rules changed since planning. The stones keep the orientation they were planned with; plan again to apply them."
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::rough_plan::orientation::{RuleChoice, RuleSetting, StoneChoice};

    fn axis(tilt: f64, azimuth: f64) -> CrystalOrientation {
        CrystalOrientation::from_angles(tilt, azimuth, None)
    }

    #[test]
    fn the_axis_fields_accept_their_range_and_refuse_the_rest() {
        const TILT: &str = "Tilt must be between 0 and 90 degrees.";
        const TURN: &str = "Turn must be between 0 and 360 degrees.";
        const SECOND: &str = "Second Axis must be between 0 and 180 degrees.";
        let current = CrystalOrientation::from_angles(10.0, 40.0, None);
        for (field, text, refused) in [
            (FIELD_TILT, "0", None),
            (FIELD_TILT, "90", None),
            (FIELD_TILT, "-0.1", Some(TILT)),
            (FIELD_TILT, "90.1", Some(TILT)),
            (FIELD_AZIMUTH, "0", None),
            (FIELD_AZIMUTH, "360", None),
            (FIELD_AZIMUTH, "360.5", Some(TURN)),
            (FIELD_SECOND, "0", None),
            (FIELD_SECOND, "180", None),
            (FIELD_SECOND, "180.1", Some(SECOND)),
            (FIELD_SECOND, "", None),
        ] {
            let answer = edited_orientation(&current, field, text).err();
            assert_eq!(answer.as_deref(), refused, "field {field}, {text:?}");
        }
        assert!(edited_orientation(&current, FIELD_TILT, "").is_err());
        for (value, text) in [
            (0.0, "0"),
            (12.344, "12.34"),
            (12.346, "12.35"),
            (12.0, "12"),
            (89.999, "90"),
        ] {
            assert_eq!(number(value), text);
        }
    }

    #[test]
    fn the_limits_of_an_angle_are_taken() {
        let current = axis(30.0, 0.0);
        for (field, name, text, taken) in [
            (FIELD_TILT, "Tilt", "0", true),
            (FIELD_TILT, "Tilt", "90", true),
            (FIELD_TILT, "Tilt", "90.1", false),
            (FIELD_TILT, "Tilt", "-0.1", false),
            (FIELD_AZIMUTH, "Turn", "0", true),
            (FIELD_AZIMUTH, "Turn", "360", true),
            (FIELD_AZIMUTH, "Turn", "360.1", false),
            (FIELD_SECOND, "Second Axis", "", true),
            (FIELD_SECOND, "Second Axis", "180", true),
            (FIELD_SECOND, "Second Axis", "180.1", false),
        ] {
            let answer = edited_orientation(&current, field, text);
            assert_eq!(answer.is_ok(), taken, "{name} {text}");
            if let Err(message) = answer {
                assert!(message.contains(name), "{message}");
            }
        }
        let none = edited_orientation(&current, FIELD_SECOND, "").expect("empty is none");
        assert_eq!(none.second_turn_deg, None);
    }

    #[test]
    fn a_typed_tilt_changes_only_the_tilt() {
        let current = CrystalOrientation::from_angles(10.0, 40.0, Some(30.0));
        let next = edited_orientation(&current, FIELD_TILT, "25").expect("a valid tilt");
        assert_eq!(next.axis.tilt_deg(), 25.0);
        assert_eq!(next.axis.azimuth_deg(), 40.0);
        assert_eq!(next.second_turn_deg, Some(30.0));
    }

    #[test]
    fn the_azimuth_and_the_second_axis_are_typed_the_same_way() {
        let current = axis(30.0, 0.0);
        let turned = edited_orientation(&current, FIELD_AZIMUTH, "120").expect("an azimuth");
        assert_eq!(turned.axis.azimuth_deg(), 120.0);
        let second = edited_orientation(&turned, FIELD_SECOND, "45").expect("a second axis");
        assert_eq!(second.second_turn_deg, Some(45.0));
        let cleared = edited_orientation(&second, FIELD_SECOND, "  ").expect("empty is none");
        assert_eq!(cleared.second_turn_deg, None);
    }

    #[test]
    fn a_value_outside_the_range_or_not_a_number_is_refused_with_its_name() {
        let current = axis(30.0, 0.0);
        for (field, text, name) in [
            (FIELD_TILT, "95", "Tilt"),
            (FIELD_AZIMUTH, "400", "Turn must be between 0 and 360 degrees."),
            (FIELD_AZIMUTH, "x", "Turn must be a number in degrees."),
            (FIELD_SECOND, "190", "Second Axis"),
            (FIELD_TILT, "steep", "Tilt"),
        ] {
            let message = edited_orientation(&current, field, text).expect_err("refused");
            assert!(message.contains(name), "{message}");
        }
        assert!(edited_orientation(&current, 9, "1").is_err());
    }

    #[test]
    fn the_fit_says_how_clearly_the_length_stands_out() {
        let (good, level) = fit_note(0.9, 3.2);
        assert_eq!(level, 1);
        assert!(good.contains("90 %") && good.contains("3.2"), "{good}");
        let (weak, level) = fit_note(0.2, 1.1);
        assert_eq!(level, 2);
        assert!(weak.contains("20 %") && weak.contains("hardly"), "{weak}");
    }

    #[test]
    fn nothing_changed_since_planning_means_no_warning() {
        let rules = PlanSettingsOverrides::default();
        assert_eq!(
            changed_since_planning(Some(axis(10.0, 0.0)), Some(axis(10.0, 0.0)), &rules, &rules),
            None
        );
        // A choice for a stone is not a rule.
        let mut with_stone = PlanSettingsOverrides::default();
        with_stone.stones.insert(
            (0, 0),
            StoneChoice {
                locked: true,
                ..Default::default()
            },
        );
        assert_eq!(
            changed_since_planning(None, None, &rules, &with_stone),
            None
        );
    }

    #[test]
    fn a_changed_rule_or_axis_is_named_in_the_warning() {
        let planned = PlanSettingsOverrides::default();
        let mut edited = PlanSettingsOverrides::default();
        edited.set_plan(RuleSetting {
            choice: RuleChoice::Ignore,
            reason: String::new(),
            remembered_weight: None,
        });
        let rules = changed_since_planning(None, None, &planned, &edited).expect("a warning");
        assert!(rules.starts_with("Rules changed since planning"), "{rules}");
        let moved = changed_since_planning(
            Some(axis(0.0, 0.0)),
            Some(axis(5.0, 0.0)),
            &planned,
            &planned,
        )
        .expect("a warning");
        assert!(moved.contains("axis changed"), "{moved}");
        let both = changed_since_planning(None, Some(axis(5.0, 0.0)), &planned, &edited)
            .expect("a warning");
        assert!(both.contains("axis and the rules"), "{both}");
    }
}
