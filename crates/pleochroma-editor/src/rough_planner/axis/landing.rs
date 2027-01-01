//! How the answer of a re-fit and the end of a turn by hand reach a layout: the history and the
//! notes of the stones only, so both apps do the same.

use super::{
    notes::{StoneKey, StoneNotes},
    stone::{STONE_CHANGED_NOTE, after_refit},
};
use crate::rough_planner::history::ModelHistory;
use pleochroma_cut_core::rough_plan::{
    PlacedStone, RoughLayout,
    job::replace_stone,
    orientation::{PlanSettingsOverrides, StoneChoice},
};
use serde::{Deserialize, Serialize};

/// What the worker of a re-fit brings back.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Refitted {
    /// The stone fitted into the piece.
    pub stone: PlacedStone,
    /// The volume of the rough, `None` when it cannot be measured.
    pub rough_volume_mm3: Option<f64>,
}

/// How the answer of a re-fit ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landed {
    /// The stone was replaced, as one undo step; a stone fitted again just as it stood is no
    /// step.
    Applied,
    /// Nothing was changed; the stone's note says why.
    Noted,
    /// The list the answer is for is gone.
    ListGone,
}

/// Puts a fitted stone into its layout as one undo step.
///
/// `shown` is the layout as it is on screen, `None` when the list the job was started for is
/// gone. After [`Landed::Applied`] the caller mirrors the history and then tells
/// [`FITTED_AGAIN_NOTE`](super::stone::FITTED_AGAIN_NOTE).
pub fn land_refit(
    history: &mut ModelHistory,
    notes: &mut StoneNotes,
    shown: Option<&RoughLayout>,
    key: StoneKey,
    before: &PlacedStone,
    answer: Result<Refitted, String>,
) -> Landed {
    let Some(layout) = shown else {
        return Landed::ListGone;
    };
    let Refitted {
        stone: mut fitted,
        rough_volume_mm3,
    } = match answer {
        Ok(refitted) => refitted,
        Err(message) => {
            notes.tell(key, message, 3);
            return Landed::Noted;
        }
    };
    // The new stone keeps the id the layout uses for the design.
    fitted.entry_id = before.entry_id;
    let mut changed: RoughLayout = layout.clone();
    // The stone the answer is for must still be the one on screen.
    let applied = layout.stones.get(key.stone as usize) == Some(before)
        && replace_stone(&mut changed, key.stone as usize, fitted, rough_volume_mm3);
    if !applied {
        notes.tell(key, STONE_CHANGED_NOTE, 2);
        return Landed::Noted;
    }
    history.edit_stones(|overrides, edits| {
        // A layout that is not in `edits` is as the planner made it: an equal one stays out, or
        // Undo would take back a step that changed nothing.
        if changed != *layout {
            edits.insert(key.result, changed);
        }
        if let Some(choice) = overrides.stone_choice(key.result, key.stone).cloned() {
            overrides.set_stone_choice(key.result, key.stone, after_refit(&choice));
        }
    });
    Landed::Applied
}

/// Whether a turn by hand goes on: same list, its layout still selected, the stone not locked.
#[must_use]
pub fn turn_goes_on(
    same_list: bool,
    selected_result: i32,
    key: StoneKey,
    overrides: &PlanSettingsOverrides,
) -> bool {
    same_list
        && u32::try_from(selected_result).is_ok_and(|result| result == key.result)
        && !overrides
            .stone_choice(key.result, key.stone)
            .is_some_and(|choice| choice.locked)
}

/// Makes the stone `key`, turned by hand to `turned`, one undo step: the layout, and its pose as
/// the choice for the stone.
///
/// `false`, and nothing is written, when `turned` is the layout the history has, or has no such
/// stone.
pub fn commit_turn(
    history: &mut ModelHistory,
    committed: &RoughLayout,
    turned: &RoughLayout,
    key: StoneKey,
) -> bool {
    if committed == turned {
        return false;
    }
    let Some(pose) = turned.stones.get(key.stone as usize).map(|stone| stone.pose) else {
        return false;
    };
    history.edit_stones(|overrides, edits| {
        let current = overrides
            .stone_choice(key.result, key.stone)
            .cloned()
            .unwrap_or_default();
        edits.insert(key.result, turned.clone());
        overrides.set_stone_choice(
            key.result,
            key.stone,
            StoneChoice {
                pose: 0,
                free_pose: Some(pose),
                ..current
            },
        );
    })
}

#[cfg(test)]
mod tests;
