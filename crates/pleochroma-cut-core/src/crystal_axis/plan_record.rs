//! The orientation rule a stone was planned under, as its design file keeps it.
//!
//! The Rough Planner's hand-off writes it ([`CrystalAxisPlan`], the file's optional
//! `[crystal_axis_plan]` table): the rule the stone was cut under, where that rule came from and
//! the Reason of an override. The cutting sheet reads it back, so the sheet names the plan's rule
//! (for example "Table Across (plan, within 15 deg)") and prints the Reason in place of the
//! material's default rule. A design without the record writes no such table.

use pleochroma_formats::native::design::CrystalAxisPlanTable;

use super::{
    ColorPresetId, DEFAULT_TOLERANCE_DEG, DEFAULT_WEIGHT_PER_DEG, OrientationRule,
    OrientationRuleKind, RuleStrength,
};

/// Where the rule a stone was planned under came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanRuleOrigin {
    /// The plan's own rule (the material's default or the cutter's setting for the whole plan).
    Plan,
    /// A rule the cutter set for this design.
    Design,
    /// The material's default rule, untouched.
    MaterialDefault,
}

impl PlanRuleOrigin {
    /// The word the file stores.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Design => "design",
            Self::MaterialDefault => "material_default",
        }
    }

    /// The origin a stored word names; an unknown word reads as the material's default.
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        match key {
            "plan" => Self::Plan,
            "design" => Self::Design,
            _ => Self::MaterialDefault,
        }
    }
}

/// The rule a stone was planned under and the Reason of an override.
#[derive(Debug, Clone, PartialEq)]
pub struct CrystalAxisPlan {
    /// The rule; `None` when the cutter chose to ignore the axis.
    pub rule: Option<OrientationRule>,
    /// Where the rule came from.
    pub origin: PlanRuleOrigin,
    /// Why the cutter overrode the rule (a plan, design or stone Reason); empty when none.
    pub reason: String,
}

impl CrystalAxisPlan {
    /// Whether the record says nothing (no rule, nothing to explain): such a record is not kept.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.rule.is_none() && self.reason.trim().is_empty()
    }

    /// How the sheet names where the rule came from: `Sapphire default`, `plan` or `design`.
    #[must_use]
    pub fn source_text(&self, material_name: &str) -> String {
        match self.origin {
            PlanRuleOrigin::Plan => "plan".to_owned(),
            PlanRuleOrigin::Design => "design".to_owned(),
            PlanRuleOrigin::MaterialDefault => format!("{material_name} default"),
        }
    }

    /// The Reason, trimmed; `None` when there is none.
    #[must_use]
    pub fn reason_text(&self) -> Option<&str> {
        Some(self.reason.trim()).filter(|text| !text.is_empty())
    }

    /// The file table for this record.
    ///
    /// No rule is the word `none`. A rule whose kind is [`OrientationRuleKind::None`] is its own
    /// word, `rule_none`, with its tolerance and strength, so it reads back as the same record.
    #[must_use]
    pub fn to_table(&self) -> CrystalAxisPlanTable {
        let (rule, tilt_deg, azimuth_deg, preset) = match self.rule.map(|rule| rule.kind) {
            None => ("none", None, None, None),
            Some(OrientationRuleKind::None) => (RULE_WORD_KIND_NONE, None, None, None),
            Some(OrientationRuleKind::TableAcross) => ("table_across", None, None, None),
            Some(OrientationRuleKind::InTablePlane) => ("in_table_plane", None, None, None),
            Some(OrientationRuleKind::CustomAngle {
                tilt_deg,
                azimuth_deg,
            }) => ("custom_angle", Some(tilt_deg), azimuth_deg, None),
            Some(OrientationRuleKind::FaceUp(id)) => {
                ("face_up", None, None, Some(preset_key(id).to_owned()))
            }
        };
        let (strength, weight_per_deg) = match self.rule.map(|rule| rule.strength) {
            Some(RuleStrength::Preferred { weight_per_deg }) => ("preferred", Some(weight_per_deg)),
            Some(RuleStrength::Required) => ("required", None),
            None => ("", None),
        };
        CrystalAxisPlanTable {
            rule: rule.to_owned(),
            tilt_deg,
            azimuth_deg,
            preset,
            tolerance_deg: self.rule.map_or(0.0, |rule| rule.tolerance_deg),
            strength: strength.to_owned(),
            weight_per_deg,
            source: self.origin.key().to_owned(),
            reason: self.reason.trim().to_owned(),
            unknown: toml::Table::new(),
        }
    }

    /// The record a file table holds. A rule word this build does not know reads as "no rule" (the
    /// Reason and origin are still kept), and so does a `custom_angle` rule without a usable
    /// tilt: a rule that names no angle is not "through the table". [`Self::repair_notes`] says
    /// what a table holds that this record does not, and [`Self::holds_whole`] whether it holds
    /// all of it.
    #[must_use]
    pub fn from_table(table: &CrystalAxisPlanTable) -> Self {
        let kind = match table.rule.as_str() {
            "table_across" => Some(OrientationRuleKind::TableAcross),
            "in_table_plane" => Some(OrientationRuleKind::InTablePlane),
            RULE_WORD_KIND_NONE => Some(OrientationRuleKind::None),
            "custom_angle" => table.tilt_deg.filter(|tilt| tilt.is_finite()).map(|tilt| {
                OrientationRuleKind::CustomAngle {
                    tilt_deg: tilt.clamp(0.0, 90.0),
                    azimuth_deg: table.azimuth_deg.filter(|azimuth| azimuth.is_finite()),
                }
            }),
            "face_up" => table
                .preset
                .as_deref()
                .and_then(preset_from_key)
                .map(OrientationRuleKind::FaceUp),
            _ => None,
        };
        let rule = kind.map(|kind| OrientationRule {
            kind,
            tolerance_deg: if table.tolerance_deg.is_finite() && table.tolerance_deg > 0.0 {
                table.tolerance_deg.min(90.0)
            } else {
                DEFAULT_TOLERANCE_DEG
            },
            strength: if table.strength == "required" {
                RuleStrength::Required
            } else {
                RuleStrength::Preferred {
                    weight_per_deg: table
                        .weight_per_deg
                        .filter(|weight| weight.is_finite())
                        .unwrap_or(DEFAULT_WEIGHT_PER_DEG),
                }
            },
        });
        Self {
            rule,
            origin: PlanRuleOrigin::from_key(&table.source),
            reason: table.reason.clone(),
        }
    }

    /// Whether the record [`Self::from_table`] reads from `table` writes back as exactly
    /// `table`: no word, key or number was dropped or repaired.
    #[must_use]
    pub fn holds_whole(table: &CrystalAxisPlanTable) -> bool {
        Self::from_table(table).to_table() == *table
    }

    /// One sentence for each part of `table` that [`Self::from_table`] reads as something else:
    /// a rule or preset word it does not know, a `custom_angle` rule without a usable tilt or
    /// with a number outside its range, a tolerance or weight that is not usable, a strength or
    /// source word it does not know.
    #[must_use]
    pub fn repair_notes(table: &CrystalAxisPlanTable) -> Vec<String> {
        let mut notes = Vec::new();
        let rule_known = match table.rule.as_str() {
            "none" | "table_across" | "in_table_plane" | RULE_WORD_KIND_NONE => true,
            "custom_angle" => table.tilt_deg.is_some_and(f64::is_finite),
            "face_up" => table.preset.as_deref().and_then(preset_from_key).is_some(),
            _ => false,
        };
        if !rule_known {
            notes.push(format!(
                "The crystal axis rule \"{}\" cannot be used by this version: the design opens \
                 with no rule, and a save writes the stored rule back while the plan is unchanged.",
                table.rule
            ));
        }
        if rule_known && table.rule != "none" {
            notes.extend(Self::number_notes(table));
        }
        if !matches!(table.strength.as_str(), "" | "preferred" | "required") {
            notes.push(format!(
                "The crystal axis rule strength \"{}\" is not known to this version and reads \
                 as preferred.",
                table.strength
            ));
        }
        if !matches!(
            table.source.as_str(),
            "" | "plan" | "design" | "material_default"
        ) {
            notes.push(format!(
                "The crystal axis rule source \"{}\" is not known to this version and reads as \
                 the material default.",
                table.source
            ));
        }
        notes
    }

    /// One sentence for each number of a table with a rule that [`Self::from_table`] brings into
    /// range or leaves out.
    fn number_notes(table: &CrystalAxisPlanTable) -> Vec<String> {
        let mut notes = Vec::new();
        if table.rule == "custom_angle" {
            if let Some(tilt) = table
                .tilt_deg
                .filter(|tilt| tilt.is_finite() && !(0.0..=90.0).contains(tilt))
            {
                notes.push(format!(
                    "The crystal axis tilt {tilt} degrees is outside 0 to 90 and reads as {}.",
                    tilt.clamp(0.0, 90.0)
                ));
            }
            if table
                .azimuth_deg
                .is_some_and(|azimuth| !azimuth.is_finite())
            {
                notes.push(
                    "The crystal axis azimuth is not a number and was left out: the rule keeps \
                     its tilt and turns about the table normal freely."
                        .to_owned(),
                );
            }
        }
        if !(table.tolerance_deg.is_finite() && table.tolerance_deg > 0.0) {
            notes.push(format!(
                "The crystal axis tolerance {} degrees cannot be used and reads as \
                 {DEFAULT_TOLERANCE_DEG} degrees.",
                table.tolerance_deg
            ));
        } else if table.tolerance_deg > 90.0 {
            notes.push(format!(
                "The crystal axis tolerance {} degrees is above 90 and reads as 90 degrees.",
                table.tolerance_deg
            ));
        }
        if table.strength != "required"
            && table
                .weight_per_deg
                .is_some_and(|weight| !weight.is_finite())
        {
            notes.push(format!(
                "The crystal axis weight is not a number and reads as {DEFAULT_WEIGHT_PER_DEG}."
            ));
        }
        notes
    }
}

/// The file word of a rule whose kind is [`OrientationRuleKind::None`] (the word `none` is no
/// rule at all).
const RULE_WORD_KIND_NONE: &str = "rule_none";

/// The word the file stores for a color-named preset.
const fn preset_key(id: ColorPresetId) -> &'static str {
    match id {
        ColorPresetId::BestBlueFaceUp => "best_blue_face_up",
        ColorPresetId::VioletFaceUp => "violet_face_up",
        ColorPresetId::StrongestColorChange => "strongest_color_change",
        ColorPresetId::BestGreenFaceUp => "best_green_face_up",
    }
}

/// The preset a stored word names.
fn preset_from_key(key: &str) -> Option<ColorPresetId> {
    Some(match key {
        "best_blue_face_up" => ColorPresetId::BestBlueFaceUp,
        "violet_face_up" => ColorPresetId::VioletFaceUp,
        "strongest_color_change" => ColorPresetId::StrongestColorChange,
        "best_green_face_up" => ColorPresetId::BestGreenFaceUp,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(kind: OrientationRuleKind, strength: RuleStrength, reason: &str) -> CrystalAxisPlan {
        CrystalAxisPlan {
            rule: Some(OrientationRule {
                kind,
                tolerance_deg: 12.5,
                strength,
            }),
            origin: PlanRuleOrigin::Design,
            reason: reason.to_owned(),
        }
    }

    #[test]
    fn every_rule_kind_round_trips_through_the_table() {
        let preferred = RuleStrength::Preferred {
            weight_per_deg: 0.75,
        };
        let kinds = [
            OrientationRuleKind::None,
            OrientationRuleKind::TableAcross,
            OrientationRuleKind::InTablePlane,
            OrientationRuleKind::CustomAngle {
                tilt_deg: 40.0,
                azimuth_deg: None,
            },
            OrientationRuleKind::CustomAngle {
                tilt_deg: 40.0,
                azimuth_deg: Some(120.0),
            },
            OrientationRuleKind::FaceUp(ColorPresetId::BestBlueFaceUp),
            OrientationRuleKind::FaceUp(ColorPresetId::StrongestColorChange),
        ];
        for kind in kinds {
            for strength in [preferred, RuleStrength::Required] {
                let record = plan(kind, strength, "cut for the window");
                assert_eq!(CrystalAxisPlan::from_table(&record.to_table()), record);
                assert!(CrystalAxisPlan::holds_whole(&record.to_table()));
            }
        }
    }

    /// A rule of kind `None` survives the table, also with an empty Reason (the record is
    /// not dropped and a second save equals the first).
    #[test]
    fn a_rule_of_kind_none_and_no_rule_are_two_different_words() {
        let silent = plan(OrientationRuleKind::None, RuleStrength::Required, "");
        assert!(!silent.is_blank());
        let table = silent.to_table();
        assert_eq!(table.rule, "rule_none");
        let back = CrystalAxisPlan::from_table(&table);
        assert_eq!(back, silent);
        assert_eq!(back.to_table(), table);
        let ruled = plan(OrientationRuleKind::None, RuleStrength::Required, "kept");
        assert_eq!(ruled.to_table().rule, "rule_none");
        assert_eq!(CrystalAxisPlan::from_table(&ruled.to_table()), ruled);
        let unruled = CrystalAxisPlan {
            rule: None,
            ..ruled.clone()
        };
        assert_eq!(unruled.to_table().rule, "none");
        assert_eq!(CrystalAxisPlan::from_table(&unruled.to_table()), unruled);
        assert_ne!(ruled, unruled);
    }

    #[test]
    fn a_custom_angle_without_a_usable_tilt_reads_as_no_rule() {
        let base = plan(
            OrientationRuleKind::CustomAngle {
                tilt_deg: 40.0,
                azimuth_deg: None,
            },
            RuleStrength::Required,
            "",
        )
        .to_table();
        for tilt_deg in [None, Some(f64::NAN)] {
            let table = CrystalAxisPlanTable {
                tilt_deg,
                ..base.clone()
            };
            assert_eq!(CrystalAxisPlan::from_table(&table).rule, None);
            assert!(!CrystalAxisPlan::holds_whole(&table));
            assert_eq!(CrystalAxisPlan::repair_notes(&table).len(), 1);
        }
        assert!(
            CrystalAxisPlan::repair_notes(&base).is_empty(),
            "the intact table needs no repair note"
        );
    }

    /// A number of the plan table that is brought into range or left out is named.
    #[test]
    fn numbers_brought_into_range_are_named() {
        let base = plan(
            OrientationRuleKind::CustomAngle {
                tilt_deg: 40.0,
                azimuth_deg: Some(10.0),
            },
            RuleStrength::Preferred {
                weight_per_deg: 0.75,
            },
            "",
        )
        .to_table();
        assert!(
            CrystalAxisPlan::repair_notes(&base).is_empty(),
            "a table in range needs no repair"
        );
        let damaged = [
            CrystalAxisPlanTable {
                tilt_deg: Some(135.0),
                ..base.clone()
            },
            CrystalAxisPlanTable {
                azimuth_deg: Some(f64::NAN),
                ..base.clone()
            },
            CrystalAxisPlanTable {
                tolerance_deg: -3.0,
                ..base.clone()
            },
            CrystalAxisPlanTable {
                tolerance_deg: 120.0,
                ..base.clone()
            },
            CrystalAxisPlanTable {
                weight_per_deg: Some(f64::INFINITY),
                ..base.clone()
            },
        ];
        for table in damaged {
            assert_eq!(CrystalAxisPlan::repair_notes(&table).len(), 1, "{table:?}");
            assert!(!CrystalAxisPlan::holds_whole(&table), "{table:?}");
        }
        // A table without a rule has no tolerance to repair.
        let no_rule = CrystalAxisPlanTable {
            rule: "none".to_owned(),
            tolerance_deg: 0.0,
            ..base
        };
        assert!(
            CrystalAxisPlan::repair_notes(&no_rule).is_empty(),
            "a table without a rule has no tolerance to repair"
        );
    }

    #[test]
    fn the_words_this_build_does_not_know_are_named() {
        let base = plan(OrientationRuleKind::TableAcross, RuleStrength::Required, "").to_table();
        let table = CrystalAxisPlanTable {
            rule: "future".to_owned(),
            strength: "stiff".to_owned(),
            source: "elsewhere".to_owned(),
            ..base
        };
        assert_eq!(CrystalAxisPlan::repair_notes(&table).len(), 3);
        assert!(!CrystalAxisPlan::holds_whole(&table));
    }

    #[test]
    fn an_ignored_axis_keeps_its_reason() {
        let record = CrystalAxisPlan {
            rule: None,
            origin: PlanRuleOrigin::Plan,
            reason: "  cut for yield  ".to_owned(),
        };
        let back = CrystalAxisPlan::from_table(&record.to_table());
        assert_eq!(back.rule, None);
        assert_eq!(back.origin, PlanRuleOrigin::Plan);
        assert_eq!(back.reason_text(), Some("cut for yield"));
        assert!(!record.is_blank());
    }

    #[test]
    fn a_record_without_rule_or_reason_is_blank() {
        let record = CrystalAxisPlan {
            rule: None,
            origin: PlanRuleOrigin::MaterialDefault,
            reason: "   ".to_owned(),
        };
        assert!(record.is_blank());
    }

    #[test]
    fn the_sheet_names_the_source() {
        let mut record = plan(OrientationRuleKind::TableAcross, RuleStrength::Required, "");
        assert_eq!(record.source_text("Sapphire"), "design");
        record.origin = PlanRuleOrigin::Plan;
        assert_eq!(record.source_text("Sapphire"), "plan");
        record.origin = PlanRuleOrigin::MaterialDefault;
        assert_eq!(record.source_text("Sapphire"), "Sapphire default");
        assert_eq!(record.reason_text(), None);
    }

    #[test]
    fn unknown_words_read_as_no_rule_and_the_default_origin() {
        let table = CrystalAxisPlanTable {
            rule: "something_new".to_owned(),
            source: "elsewhere".to_owned(),
            reason: "kept".to_owned(),
            ..plan(OrientationRuleKind::TableAcross, RuleStrength::Required, "").to_table()
        };
        let record = CrystalAxisPlan::from_table(&table);
        assert_eq!(record.rule, None);
        assert_eq!(record.origin, PlanRuleOrigin::MaterialDefault);
        assert_eq!(record.reason, "kept");
    }
}
