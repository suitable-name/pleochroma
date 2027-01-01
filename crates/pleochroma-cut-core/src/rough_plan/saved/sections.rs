//! The checks of the side sections of a plan file: its rough color and the cutter's stone
//! choices (schema versions 4 and 5).
//!
//! A file carries them as the `[colour]` table, the `[[pose_choices]]` tables (a stone with
//! only a box pose) and the `[[axis.stones]]` tables (a stone with a free pose, a lock or a
//! Reason; the rest of the `[axis]` table, the rules, is part of the payload). The desktop
//! library also keeps them in side tables beside a stored plan; reading and writing those
//! stays in the desktop app.
//!
//! [`check_sections`], called by the loader ([`super::format`]), checks the sections against
//! the plan they are in.

use super::{
    axis::{StoneChoiceDto, check_stone_choices},
    dto::{COLOUR_SCHEMA_VERSION, PoseChoiceDto, RoughColourDto},
};
use crate::rough_plan::{
    POSE_COUNT, RoughLayout,
    zoned_plan::{check_version, decode_zoned},
};
use std::collections::BTreeSet;

/// Checks the sections of a plan document against the plan.
///
/// Fails when a color or pose table is in a version older than 4, a color this build cannot
/// use (a format version it does not read, or zones that do not decode and validate), a pose
/// or stone choice names a layout or stone the plan does not have, a pose does not exist, or a
/// stone is chosen twice. `layouts` are the plan's layouts as the loader returns them.
///
/// # Errors
///
/// Returns a message naming the section and the field that disagrees with the plan.
pub fn check_sections(
    version: u32,
    colour: Option<&RoughColourDto>,
    pose_choices: &[PoseChoiceDto],
    wizard_pose_choices: &[PoseChoiceDto],
    axis_stones: &[StoneChoiceDto],
    layouts: &[RoughLayout],
) -> Result<(), String> {
    if colour.is_none()
        && pose_choices.is_empty()
        && wizard_pose_choices.is_empty()
        && axis_stones.is_empty()
    {
        return Ok(());
    }
    let has_colour_section =
        colour.is_some() || !pose_choices.is_empty() || !wizard_pose_choices.is_empty();
    if version < COLOUR_SCHEMA_VERSION && has_colour_section {
        let section = if colour.is_some() {
            "colour"
        } else if pose_choices.is_empty() {
            "wizard_pose_choices"
        } else {
            "pose_choices"
        };
        let needed = COLOUR_SCHEMA_VERSION;
        return Err(format!(
            "{section} needs plan version {needed}; this plan declares version {version}."
        ));
    }
    if let Some(colour) = colour {
        check_colour(colour)?;
    }
    check_poses(pose_choices, layouts)?;
    check_poses_in("wizard_pose_choices", wizard_pose_choices, layouts)?;
    check_stone_choices(pose_choices, axis_stones, layouts)
}

/// Fails when the color was written in a format this build does not read or its zones do not
/// decode and validate (`decode_zoned`).
fn check_colour(colour: &RoughColourDto) -> Result<(), String> {
    check_version(colour.version).map_err(|e| format!("colour: {e}"))?;
    decode_zoned(&colour.zoned_json).map_err(|e| format!("colour.zoned_json: {e}"))?;
    Ok(())
}

/// Fails when a choice names a layout or stone `layouts` do not have, a pose of `POSE_COUNT`
/// or more, or a stone a second time.
///
/// # Errors
///
/// Returns a message naming the choice that does not fit the plan.
pub fn check_poses(pose_choices: &[PoseChoiceDto], layouts: &[RoughLayout]) -> Result<(), String> {
    check_poses_in("pose_choices", pose_choices, layouts)
}

/// [`check_poses`] for the list the file calls `section`.
fn check_poses_in(
    section: &str,
    pose_choices: &[PoseChoiceDto],
    layouts: &[RoughLayout],
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for (i, choice) in pose_choices.iter().enumerate() {
        let path = format!("{section}[{i}]");
        let Some(layout) = usize::try_from(choice.layout)
            .ok()
            .and_then(|index| layouts.get(index))
        else {
            return Err(format!(
                "{path}.layout {} names no layout; the plan has {}",
                choice.layout,
                layouts.len()
            ));
        };
        let has_stone =
            usize::try_from(choice.stone).is_ok_and(|index| index < layout.stones.len());
        if !has_stone {
            return Err(format!(
                "{path}.stone {} names no stone of layouts[{}]; it has {}",
                choice.stone,
                choice.layout,
                layout.stones.len()
            ));
        }
        if choice.pose >= POSE_COUNT {
            return Err(format!(
                "{path}.pose {} does not exist; a stone has {POSE_COUNT} poses",
                choice.pose
            ));
        }
        if !seen.insert((choice.layout, choice.stone)) {
            return Err(format!(
                "{path} chooses layouts[{}].stones[{}] a second time",
                choice.layout, choice.stone
            ));
        }
    }
    Ok(())
}
