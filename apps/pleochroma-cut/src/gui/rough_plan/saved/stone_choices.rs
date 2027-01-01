//! The cutter's stone choices in the library: the side table beside a saved plan.
//!
//! The library keeps them in `stone_pose_choice` (see the vault's `stone_choice_store`): the box
//! pose, a free pose (stored as the JSON of [`FreePoseDto`]), the lock and the Reason. A plan
//! that has none writes nothing here.
//!
//! The results of a saved plan are indexed `(layout, stone)` as the plan lists them (best rank
//! first). The window's settings are indexed by the result row on screen, so a save that covers
//! only some of the rows moves the choices to the new positions
//! ([`remap_stone_choices`](super::positions::remap_stone_choices)).

use super::axis::{FreePoseDto, free_pose_from_dto, free_pose_to_dto};
use pleochroma_cut_core::rough_plan::orientation::StoneChoice;
use pleochroma_vault::{db::sqlite::Database, model::zoning::StoneChoiceRow};
use std::collections::BTreeMap;

/// The stone choices of a plan: `(layout, stone)` to the choice.
pub(super) type StoneChoices = BTreeMap<(u32, u32), StoneChoice>;

/// The library row of a choice.
///
/// # Errors
///
/// A message when the free pose cannot be written as text.
pub(super) fn row_of(
    layout: u32,
    stone: u32,
    choice: &StoneChoice,
) -> Result<StoneChoiceRow, String> {
    let free_pose_json = choice
        .free_pose
        .as_ref()
        .map(|pose| {
            serde_json::to_string(&free_pose_to_dto(pose))
                .map_err(|e| format!("A free pose could not be written: {e}"))
        })
        .transpose()?;
    Ok(StoneChoiceRow {
        layout_index: layout,
        stone_index: stone,
        pose: choice.pose,
        free_pose_json,
        locked: choice.locked,
        reason: choice.reason.clone(),
    })
}

/// The choice a library row holds.
///
/// # Errors
///
/// A message when the stored free pose cannot be read or is not usable.
pub(super) fn choice_of(row: &StoneChoiceRow) -> Result<StoneChoice, String> {
    let free_pose = row
        .free_pose_json
        .as_deref()
        .map(|text| {
            let dto: FreePoseDto = serde_json::from_str(text).map_err(|e| {
                format!(
                    "The free pose of stone {} of layout {} cannot be read: {e}",
                    row.stone_index + 1,
                    row.layout_index + 1
                )
            })?;
            free_pose_from_dto(&dto, "free_pose")
        })
        .transpose()?;
    Ok(StoneChoice {
        pose: row.pose,
        free_pose,
        locked: row.locked,
        reason: row.reason.clone(),
    })
}

/// The stored choices of plan `plan_id`.
///
/// # Errors
///
/// A message when the library cannot be read or a stored free pose is damaged.
pub(super) fn load_stone_choices(db: &Database, plan_id: i64) -> Result<StoneChoices, String> {
    let rows = db
        .stone_choices(plan_id)
        .map_err(|e| format!("Could not read the stone choices of plan #{plan_id}: {e:#}"))?;
    rows.iter()
        .map(|row| Ok(((row.layout_index, row.stone_index), choice_of(row)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A free pose that is not readable text names the stone and its layout, counted from 1.
    #[test]
    fn a_damaged_free_pose_names_its_stone_and_layout() {
        let mut row = StoneChoiceRow {
            layout_index: 1,
            stone_index: 0,
            free_pose_json: Some("{".into()),
            pose: 0,
            locked: false,
            reason: String::new(),
        };
        let error = choice_of(&row).expect_err("a damaged free pose is refused");
        assert!(
            error.starts_with("The free pose of stone 1 of layout 2 cannot be read: "),
            "{error}"
        );

        let pose = free_pose_from_dto(
            &FreePoseDto {
                center_mm: [1.0, 2.0, 3.0],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 2.0,
            },
            "free_pose",
        )
        .expect("a usable pose");
        row.free_pose_json =
            Some(serde_json::to_string(&free_pose_to_dto(&pose)).expect("the pose as text"));
        assert_eq!(
            choice_of(&row).expect("a good pose loads").free_pose,
            Some(pose)
        );

        row.free_pose_json = None;
        assert_eq!(choice_of(&row).expect("no pose loads").free_pose, None);
    }
}

