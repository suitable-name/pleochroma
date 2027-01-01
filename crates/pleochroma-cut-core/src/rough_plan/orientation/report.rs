//! What the results say about a stone's orientation, and what the design gets.
//!
//! # The TRUE orientation
//!
//! A stone's crystal orientation in its own (model) frame is the rough's orientation carried
//! through the rigid map of the stone's ACTUAL pose ([`stone_orientation_in_stone_frame`]): the
//! pose the cutter chose (a box-symmetric pose, or a free pose), at the scale and placement the
//! stone really has, never the rule's target. Open in Editor and Use Color write exactly this
//! to the design, so the design shows the crystal as it sits in the stone.
//!
//! # The rows
//!
//! [`stone_orientation_row`] is the data of a stone's row: the angle between the Crystal Axis
//! and the table normal, whether the stone follows the rule (a check mark), is off it ("15° off"),
//! or was overridden by the cutter (with the Reason), and for a biaxial material the angle
//! of the color direction to the table.

use pleochroma::optics::materials::GemMaterial;

use super::{ResolvedRule, StoneChoice};
use crate::{
    crystal_axis::{
        ColorPresetMemo, CrystalOrientation, OrientationRule, OrientationRuleKind,
        PrincipalDirection, preset_with_id, principal_angle_to_table_deg,
    },
    rough_plan::{
        fit::StonePose,
        placement::{DesignPlacement, rough_to_stone_map},
    },
};

/// Slack on "within the tolerance": a stone exactly at it (to rounding) follows the rule, as in
/// the search.
const RESOLVED_SLACK_DEG: f64 = 1e-9;

/// The stone's crystal orientation in its own model frame.
///
/// It comes from the rough's `rough` orientation and the ACTUAL pose of the stone (`pose`: the
/// chosen pose, at the stone's real scale) for a design placed by `placement`. `None` when the
/// pose or the placement is not usable.
#[must_use]
pub fn stone_orientation_in_stone_frame(
    rough: &CrystalOrientation,
    pose: &StonePose,
    placement: &DesignPlacement,
) -> Option<CrystalOrientation> {
    let map = rough_to_stone_map(pose, placement)?;
    Some(rough.transformed(map.rotation))
}

/// How a stone stands against the plan's rule.
#[derive(Debug, Clone, PartialEq)]
pub enum RuleStatus {
    /// No rule applies to the stone's design.
    NoRule,
    /// The stone follows the rule (within its tolerance).
    Followed,
    /// The stone is off the rule by this many degrees.
    Off {
        /// How far off, degrees.
        degrees: f64,
    },
    /// The cutter overrode the stone's pose; the Reason may be empty.
    Overridden {
        /// Why, as the cutter wrote it.
        reason: String,
    },
}

impl RuleStatus {
    /// The text of the rule column: a check mark, "15° off", "overridden (reason)", or empty
    /// without a rule.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::NoRule => String::new(),
            Self::Followed => "\u{2713}".to_string(),
            // Rounded up, so a stone that is a fraction of a degree beyond the tolerance never
            // reads as exactly on it ("15° off" for 15.3 degrees off a 15 degree rule).
            Self::Off { degrees } => format!("{:.0}\u{b0} off", (degrees - 1e-6).ceil().max(0.0)),
            Self::Overridden { reason } if reason.is_empty() => "overridden".to_string(),
            Self::Overridden { reason } => format!("overridden ({reason})"),
        }
    }
}

/// The data of one stone's row.
#[derive(Debug, Clone, PartialEq)]
pub struct OrientationRow {
    /// The stone's true orientation in its own frame.
    pub orientation: CrystalOrientation,
    /// The angle between the Crystal Axis and the table normal, degrees `[0, 90]`.
    pub axis_to_table_deg: f64,
    /// How the stone stands against the rule.
    pub status: RuleStatus,
    /// For a biaxial material: the angle between the color direction (the principal direction
    /// the rule's color-named preset puts through the table, else alpha) and the table normal,
    /// degrees `[0, 90]`.
    pub color_direction_deg: Option<f64>,
}

/// The row of a stone.
///
/// `rough` is the rough's orientation, `pose` the stone's ACTUAL pose (see
/// [`StoneChoice::pose_for`]), `rule` the rule of its design (if any), `choice` the cutter's
/// choice for it. A color-named rule takes its presets from `memo`, the one of whoever shows
/// the rows. `None` when the pose or the placement is not usable.
#[must_use]
pub fn stone_orientation_row(
    rough: &CrystalOrientation,
    pose: &StonePose,
    placement: &DesignPlacement,
    material: &GemMaterial,
    rule: Option<&OrientationRule>,
    choice: Option<&StoneChoice>,
    memo: &ColorPresetMemo,
) -> Option<OrientationRow> {
    let orientation = stone_orientation_in_stone_frame(rough, pose, placement)?;
    let presets = match rule.map(|rule| rule.kind) {
        Some(OrientationRuleKind::FaceUp(_)) => Some(memo.presets(material)),
        _ => None,
    };
    let presets = presets.as_deref().unwrap_or_default();
    let status = match (choice, rule) {
        (Some(choice), _) if choice.is_overridden() => RuleStatus::Overridden {
            reason: choice.reason.clone(),
        },
        (_, None) => RuleStatus::NoRule,
        // The search's own rule decides: it folds the tilt into 0..=90 and clamps the tolerance,
        // so the row agrees with what the planner aimed at. A rule the search does not resolve
        // (no weight, no such color preset) falls back to the rule's own test.
        (_, Some(rule)) => ResolvedRule::from_rule_with_presets(rule, *rough, presets).map_or_else(
            || match rule.deviation_deg_with_presets(&orientation, presets) {
                None => RuleStatus::NoRule,
                Some(degrees) if degrees <= rule.tolerance_deg + RESOLVED_SLACK_DEG => {
                    RuleStatus::Followed
                }
                Some(degrees) => RuleStatus::Off { degrees },
            },
            |resolved| {
                let deviation = resolved.deviation_for_orientation(&orientation);
                if deviation <= resolved.tolerance_deg + RESOLVED_SLACK_DEG {
                    RuleStatus::Followed
                } else {
                    RuleStatus::Off { degrees: deviation }
                }
            },
        ),
    };
    let color_direction_deg = material.biaxial_delta_beta_alpha.is_some().then(|| {
        let direction = match rule.map(|rule| rule.kind) {
            Some(OrientationRuleKind::FaceUp(id)) => preset_with_id(presets, id)
                .map_or(PrincipalDirection::Alpha, |preset| preset.through_table),
            _ => PrincipalDirection::Alpha,
        };
        principal_angle_to_table_deg(&orientation, direction)
    });
    Some(OrientationRow {
        axis_to_table_deg: orientation.axis.tilt_deg(),
        orientation,
        status,
        color_direction_deg,
    })
}
