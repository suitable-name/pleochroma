//! The rule editor's form and field edits for the planner's Crystal Axis.
//!
//! Shared by the desktop window and the browser screen.
//!
//! The rule is the way stones are oriented to the crystal axis ("Table Across", "In the Table
//! Plane", a custom angle, a color-named frame), how far a stone may be off (the tolerance) and
//! how hard the rule holds (Preferred, with a weight per degree, or Required). The plan's rule
//! is the material's default until the cutter changes it; a design may follow the plan, ignore
//! the axis or have a rule of its own.
//!
//! The pure half (the form and how a typed field changes a setting) is here; the window half
//! pushes the settings into its fields and reads the edits back.

use crate::rough_planner::{
    axis::panel::{angle, number},
    inputs::parse_with_unit,
};
use pleochroma_cut_core::{
    crystal_axis::{
        ColorPreset, DEFAULT_TOLERANCE_DEG, DEFAULT_WEIGHT_PER_DEG, OrientationRule,
        OrientationRuleKind, RuleStrength,
    },
    rough_plan::orientation::{RuleChoice, RuleSetting},
};

/// The fields of the rule editor, as its `rule_edit` numbers them: the choice.
pub const FIELD_CHOICE: i32 = 0;
/// The kind of rule (an index into the kind list).
pub const FIELD_KIND: i32 = 1;
/// Preferred (`0`) or Required (`1`).
pub const FIELD_HOLD: i32 = 2;
/// The tolerance, degrees.
pub const FIELD_TOLERANCE: i32 = 3;
/// The weight of a Preferred rule, percent per degree.
pub const FIELD_WEIGHT: i32 = 4;
/// The tilt of a custom angle, degrees.
pub const FIELD_TILT: i32 = 5;
/// The azimuth of a custom angle, degrees (empty for none).
pub const FIELD_AZIMUTH: i32 = 6;
/// The Reason.
pub const FIELD_REASON: i32 = 7;

/// How many kinds of rule come before the color-named ones in the kind list.
const FIXED_KINDS: usize = 3;

/// The longest Reason a plan stores, in characters.
const MAX_REASON_CHARS: usize = 500;

/// The most percent per degree a Preferred rule charges.
const MAX_WEIGHT_PERCENT: f64 = 100.0;

/// What the rule editor holds: the choice (`0` follow the level above, `1` ignore the axis, `2` a
/// rule of its own), the kind, Preferred or Required, and the typed fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleForm {
    /// `0` follow, `1` ignore the axis, `2` own rule.
    pub choice: i32,
    /// Index into the kind list.
    pub kind: i32,
    /// `0` Preferred, `1` Required.
    pub hold: i32,
    /// The tolerance text.
    pub tolerance: String,
    /// The weight text (percent per degree).
    pub weight: String,
    /// The custom angle's tilt text.
    pub tilt: String,
    /// The custom angle's azimuth text.
    pub azimuth: String,
    /// The Reason.
    pub reason: String,
}

/// The rule an own setting starts from when nothing else gives one: the usual Table Across,
/// Preferred, 15 degrees.
const fn fallback_rule() -> OrientationRule {
    OrientationRule {
        kind: OrientationRuleKind::TableAcross,
        tolerance_deg: DEFAULT_TOLERANCE_DEG,
        strength: RuleStrength::Preferred {
            weight_per_deg: DEFAULT_WEIGHT_PER_DEG,
        },
    }
}

/// The names of the rule kinds the material offers, in the order of the kind list.
///
/// The three plain ones, then the material's color-named ones (`presets`, worked out once by
/// the caller with `color_presets` and carried to every use).
#[must_use]
pub fn kind_names(presets: &[ColorPreset]) -> Vec<String> {
    let mut names = vec![
        "Table Across".to_string(),
        "In the Table Plane".to_string(),
        "A Custom Angle".to_string(),
    ];
    names.extend(presets.iter().map(|preset| preset.id.label().to_string()));
    names
}

/// The place of `kind` in the kind list of the material whose presets are `presets`.
fn kind_index(kind: OrientationRuleKind, presets: &[ColorPreset]) -> usize {
    match kind {
        OrientationRuleKind::None | OrientationRuleKind::TableAcross => 0,
        OrientationRuleKind::InTablePlane => 1,
        OrientationRuleKind::CustomAngle { .. } => 2,
        OrientationRuleKind::FaceUp(id) => presets
            .iter()
            .position(|preset| preset.id == id)
            .map_or(0, |position| position + FIXED_KINDS),
    }
}

/// The kind at place `index` of the kind list. A custom angle keeps the angle `previous` had when
/// it was one; `None` for a place the list does not have.
fn kind_at(
    index: usize,
    presets: &[ColorPreset],
    previous: OrientationRuleKind,
) -> Option<OrientationRuleKind> {
    match index {
        0 => Some(OrientationRuleKind::TableAcross),
        1 => Some(OrientationRuleKind::InTablePlane),
        2 => Some(match previous {
            OrientationRuleKind::CustomAngle { .. } => previous,
            _ => OrientationRuleKind::CustomAngle {
                tilt_deg: 45.0,
                azimuth_deg: None,
            },
        }),
        place => presets
            .get(place - FIXED_KINDS)
            .map(|preset| OrientationRuleKind::FaceUp(preset.id)),
    }
}

/// The form of `setting`.
///
/// `base` is the rule the level above gives (the material's default for the plan, the plan's
/// rule for a design); the form shows it while the setting follows it or ignores the axis, so
/// the fields always show a rule.
#[must_use]
pub fn form_of(
    setting: &RuleSetting,
    presets: &[ColorPreset],
    base: Option<OrientationRule>,
) -> RuleForm {
    let (choice, shown) = match setting.choice {
        RuleChoice::Default => (0, base),
        RuleChoice::Ignore => (1, base),
        RuleChoice::Set(rule) => (2, Some(rule)),
    };
    let rule = shown.unwrap_or_else(fallback_rule);
    let (tilt, azimuth) = match rule.kind {
        OrientationRuleKind::CustomAngle {
            tilt_deg,
            azimuth_deg,
        } => (
            number(tilt_deg),
            azimuth_deg.map_or_else(String::new, number),
        ),
        _ => (String::new(), String::new()),
    };
    let (hold, weight) = match rule.strength {
        RuleStrength::Preferred { weight_per_deg } => (0, number(weight_per_deg)),
        RuleStrength::Required => (
            1,
            number(setting.remembered_weight.unwrap_or(DEFAULT_WEIGHT_PER_DEG)),
        ),
    };
    RuleForm {
        choice,
        kind: i32::try_from(kind_index(rule.kind, presets)).unwrap_or(0),
        hold,
        tolerance: number(rule.tolerance_deg),
        weight,
        tilt,
        azimuth,
        reason: setting.reason.clone(),
    }
}

/// The setting after `text` was typed into `field`.
///
/// Editing any field but the choice and the Reason makes the setting a rule of its own, starting
/// from the rule it showed (`base`, or the plain default). Tilt and azimuth mean something only to
/// a custom angle, and the weight only to a Preferred rule: elsewhere they change nothing.
///
/// # Errors
///
/// The message for `text` that is not a valid value of the field.
pub fn apply_field(
    setting: &RuleSetting,
    field: i32,
    text: &str,
    presets: &[ColorPreset],
    base: Option<OrientationRule>,
) -> Result<RuleSetting, String> {
    let mut next = setting.clone();
    if field == FIELD_REASON {
        next.reason = text.trim().chars().take(MAX_REASON_CHARS).collect();
        return Ok(next);
    }
    let mut rule = match setting.choice {
        RuleChoice::Set(rule) => rule,
        _ => base.unwrap_or_else(fallback_rule),
    };
    if field == FIELD_CHOICE {
        next.choice = match text.trim() {
            "0" => RuleChoice::Default,
            "1" => RuleChoice::Ignore,
            "2" => RuleChoice::Set(rule),
            _ => return Err("Pick one of the three rule choices.".to_string()),
        };
        return Ok(next);
    }
    match field {
        FIELD_KIND => {
            let index: usize = text
                .trim()
                .parse()
                .map_err(|_| "Pick a kind of rule from the list.".to_string())?;
            rule.kind = kind_at(index, presets, rule.kind)
                .ok_or_else(|| "The material has no such rule.".to_string())?;
        }
        FIELD_HOLD => {
            rule.strength = match text.trim() {
                "0" => RuleStrength::Preferred {
                    weight_per_deg: match rule.strength {
                        RuleStrength::Preferred { weight_per_deg } => weight_per_deg,
                        // The weight Preferred had before it was made Required comes back.
                        RuleStrength::Required => next
                            .remembered_weight
                            .take()
                            .unwrap_or(DEFAULT_WEIGHT_PER_DEG),
                    },
                },
                "1" => {
                    if let RuleStrength::Preferred { weight_per_deg } = rule.strength {
                        next.remembered_weight = Some(weight_per_deg);
                    }
                    RuleStrength::Required
                }
                _ => return Err("Pick Preferred or Required.".to_string()),
            };
        }
        FIELD_TOLERANCE => rule.tolerance_deg = angle(text, "Tolerance", 0.0, 90.0)?,
        FIELD_WEIGHT => {
            let RuleStrength::Preferred { .. } = rule.strength else {
                return Ok(next);
            };
            let weight = parse_with_unit(text, "Weight", "percent per degree")?;
            if !(0.0..=MAX_WEIGHT_PERCENT).contains(&weight) {
                return Err(format!(
                    "Weight must be between 0 and {MAX_WEIGHT_PERCENT} percent per degree."
                ));
            }
            rule.strength = RuleStrength::Preferred {
                weight_per_deg: weight,
            };
        }
        FIELD_TILT | FIELD_AZIMUTH => {
            let OrientationRuleKind::CustomAngle {
                tilt_deg,
                azimuth_deg,
            } = rule.kind
            else {
                return Ok(next);
            };
            rule.kind = if field == FIELD_TILT {
                OrientationRuleKind::CustomAngle {
                    tilt_deg: angle(text, "Tilt", 0.0, 90.0)?,
                    azimuth_deg,
                }
            } else {
                OrientationRuleKind::CustomAngle {
                    tilt_deg,
                    azimuth_deg: if text.trim().is_empty() {
                        None
                    } else {
                        Some(angle(text, "Turn", 0.0, 360.0)?)
                    },
                }
            };
        }
        _ => return Err("That field does not exist.".to_string()),
    }
    next.choice = RuleChoice::Set(rule);
    Ok(next)
}

/// Whether an edit addressed to `entry` (negative: the plan's rule) may be applied while
/// `selected` is the selected design.
#[must_use]
pub fn edit_targets_selection(entry: i32, selected: Option<i64>) -> bool {
    entry < 0 || selected == Some(i64::from(entry))
}

/// The visible line of the rules: what applies to the stones now, or why nothing does.
#[must_use]
pub fn rule_line_text(line: Option<String>, axis_set: bool) -> String {
    if !axis_set {
        return String::new();
    }
    line.unwrap_or_else(|| "Stones are not oriented to the crystal axis.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::{color_presets, default_rule};

    fn sapphire() -> GemMaterial {
        GemMaterial::by_name("Sapphire").expect("a built-in material")
    }

    fn tanzanite() -> GemMaterial {
        GemMaterial::by_name("Tanzanite").expect("a built-in material")
    }

    /// An edit of a design rule applies only to the selected design.
    #[test]
    fn a_design_rule_edit_must_name_the_selected_design() {
        assert!(
            edit_targets_selection(-1, None),
            "the plan's rule needs no selection"
        );
        assert!(edit_targets_selection(7, Some(7)));
        assert!(
            !edit_targets_selection(7, Some(8)),
            "the previous group is not edited"
        );
        assert!(!edit_targets_selection(7, None));
    }

    #[test]
    fn the_untouched_plan_setting_shows_the_materials_default_rule() {
        let material = sapphire();
        let form = form_of(
            &RuleSetting::default(),
            &color_presets(&material),
            default_rule(&material),
        );
        assert_eq!(form.choice, 0);
        assert_eq!(form.kind, 0, "Table Across");
        assert_eq!(form.hold, 0, "Preferred");
        assert_eq!(form.tolerance, "15");
        assert_eq!(form.weight, "0.5");
        assert_eq!(form.reason.len(), 0);
    }

    #[test]
    fn the_kind_list_has_three_plain_kinds_and_the_materials_color_presets() {
        assert_eq!(
            kind_names(&color_presets(&sapphire())),
            ["Table Across", "In the Table Plane", "A Custom Angle"]
        );
        let names = kind_names(&color_presets(&tanzanite()));
        assert!(
            names.len() > 3,
            "tanzanite has color-named rules: {names:?}"
        );
        assert_eq!(names[3], "Best Blue Face-Up");
    }

    #[test]
    fn typing_a_tolerance_makes_an_own_rule_that_keeps_the_rest() {
        let material = sapphire();
        let base = default_rule(&material);
        let next = apply_field(
            &RuleSetting::default(),
            FIELD_TOLERANCE,
            "20",
            &color_presets(&material),
            base,
        )
        .expect("a valid tolerance");
        let RuleChoice::Set(rule) = next.choice else {
            panic!("an own rule");
        };
        assert_eq!(rule.tolerance_deg, 20.0);
        assert_eq!(rule.kind, OrientationRuleKind::TableAcross);
        assert_eq!(
            rule.strength,
            RuleStrength::Preferred {
                weight_per_deg: DEFAULT_WEIGHT_PER_DEG
            }
        );
    }

    #[test]
    fn required_and_back_keeps_the_weight() {
        let material = sapphire();
        let required = apply_field(
            &RuleSetting::default(),
            FIELD_HOLD,
            "1",
            &color_presets(&material),
            default_rule(&material),
        )
        .expect("required");
        let RuleChoice::Set(rule) = required.choice else {
            panic!("an own rule");
        };
        assert_eq!(rule.strength, RuleStrength::Required);
        // The weight means nothing to a Required rule: the field changes nothing.
        let presets = color_presets(&material);
        let same = apply_field(&required, FIELD_WEIGHT, "2", &presets, None).expect("ignored");
        assert_eq!(same, required);
    }

    /// Preferred with a typed weight, Required, Preferred again gives the typed weight back,
    /// and the editor shows it while Required.
    #[test]
    fn preferred_required_preferred_restores_the_typed_weight() {
        let material = sapphire();
        let base = default_rule(&material);
        let typed = apply_field(
            &RuleSetting::default(),
            FIELD_WEIGHT,
            "2.5",
            &color_presets(&material),
            base,
        )
        .expect("a weight");
        let presets = color_presets(&material);
        let required = apply_field(&typed, FIELD_HOLD, "1", &presets, None).expect("required");
        assert_eq!(required.remembered_weight, Some(2.5));
        assert_eq!(
            form_of(&required, &color_presets(&material), None).weight,
            "2.5"
        );
        let back = apply_field(&required, FIELD_HOLD, "0", &presets, None).expect("preferred");
        let RuleChoice::Set(rule) = back.choice else {
            panic!("an own rule");
        };
        assert_eq!(
            rule.strength,
            RuleStrength::Preferred {
                weight_per_deg: 2.5
            }
        );
        assert_eq!(back, typed, "nothing is left over from the round trip");
    }

    #[test]
    fn the_custom_angle_fields_work_only_on_a_custom_angle() {
        let presets = color_presets(&sapphire());
        let across = apply_field(&RuleSetting::default(), FIELD_TILT, "30", &presets, None)
            .expect("ignored on Table Across");
        assert_eq!(across.choice, RuleChoice::Default, "nothing changed");

        let custom = apply_field(&RuleSetting::default(), FIELD_KIND, "2", &presets, None)
            .expect("a custom angle");
        let tilted = apply_field(&custom, FIELD_TILT, "30", &presets, None).expect("30 degrees");
        let turned = apply_field(&tilted, FIELD_AZIMUTH, "120", &presets, None).expect("120");
        let RuleChoice::Set(rule) = turned.choice else {
            panic!("an own rule");
        };
        assert_eq!(
            rule.kind,
            OrientationRuleKind::CustomAngle {
                tilt_deg: 30.0,
                azimuth_deg: Some(120.0)
            }
        );
        let cleared = apply_field(&turned, FIELD_AZIMUTH, " ", &presets, None).expect("empty");
        let RuleChoice::Set(rule) = cleared.choice else {
            panic!("an own rule");
        };
        assert_eq!(
            rule.kind,
            OrientationRuleKind::CustomAngle {
                tilt_deg: 30.0,
                azimuth_deg: None
            }
        );
    }

    #[test]
    fn the_choice_and_the_reason_edit_only_themselves() {
        let presets = color_presets(&sapphire());
        let ignored = apply_field(&RuleSetting::default(), FIELD_CHOICE, "1", &presets, None)
            .expect("ignore");
        assert_eq!(ignored.choice, RuleChoice::Ignore);
        let reasoned = apply_field(&ignored, FIELD_REASON, "  cut for color  ", &presets, None)
            .expect("a reason");
        assert_eq!(reasoned.choice, RuleChoice::Ignore);
        assert_eq!(reasoned.reason, "cut for color");
        assert!(apply_field(&ignored, FIELD_CHOICE, "7", &presets, None).is_err());
    }

    #[test]
    fn invalid_values_are_refused_with_a_message_naming_the_field() {
        let presets = color_presets(&sapphire());
        let setting = RuleSetting::default();
        for (field, text, name) in [
            (FIELD_TOLERANCE, "ninety", "Tolerance"),
            (FIELD_TOLERANCE, "120", "Tolerance"),
            (FIELD_WEIGHT, "-1", "Weight"),
            (FIELD_KIND, "9", "material"),
        ] {
            let message =
                apply_field(&setting, field, text, &presets, None).expect_err("not a valid value");
            assert!(message.contains(name), "{message}");
        }
    }

    /// The refusal names the field as it is drawn.
    #[test]
    fn a_refused_turn_is_called_turn() {
        let presets = color_presets(&sapphire());
        let custom = apply_field(&RuleSetting::default(), FIELD_KIND, "2", &presets, None)
            .expect("a custom angle");
        let message =
            apply_field(&custom, FIELD_AZIMUTH, "x", &presets, None).expect_err("no number");
        assert_eq!(message, "Turn must be a number in degrees.");
    }

    #[test]
    fn a_design_that_follows_the_plan_shows_the_plans_rule() {
        let material = sapphire();
        let plan = OrientationRule {
            kind: OrientationRuleKind::InTablePlane,
            tolerance_deg: 10.0,
            strength: RuleStrength::Required,
        };
        let form = form_of(
            &RuleSetting::default(),
            &color_presets(&material),
            Some(plan),
        );
        assert_eq!((form.choice, form.kind, form.hold), (0, 1, 1));
        assert_eq!(form.tolerance, "10");
    }

    #[test]
    fn the_visible_line_is_empty_for_an_unknown_axis_and_says_so_when_no_rule_applies() {
        assert_eq!(rule_line_text(Some("x".to_string()), false), "");
        assert_eq!(rule_line_text(Some("x".to_string()), true), "x");
        assert!(rule_line_text(None, true).contains("not oriented"));
    }
}
