//! Saved rough plans: the `.psrd` file format shared by the desktop and the browser.
//!
//! The desktop app and the browser read and write the same `.psrd` files through this
//! module: [`dto`] is the serde document, [`convert`] turns it into the core types checking
//! every number, [`checks`] cross-checks a layout against its rough and settings, [`axis`]
//! holds the Crystal Axis tables, [`sections`] checks the side sections of a plan (its
//! rough color and stone choices), [`hull_base`] converts an imported mesh or hull rough,
//! and [`format`] reads and writes whole documents.
//!
//! [`positions`] moves stone and pose choices to the layouts a save stores.
//!
//! [`staleness`] compares the designs of a saved plan with the library and [`naming`]
//! makes plan names and export file names.
//!
//! Nothing here reads the clock: dates, creation times and default names take Unix seconds
//! from the caller, so each platform supplies its own time source.

pub mod axis;
pub mod checks;
pub mod convert;
pub mod dto;
pub mod format;
pub mod hull_base;
pub mod naming;
pub mod positions;
pub mod sections;
pub mod staleness;

use crate::rough_plan::orientation::PlanSettingsOverrides;
use std::collections::BTreeSet;

impl format::LoadedPlan {
    /// The rules the plan's layouts were planned with: the file's `[axis.planned]` when it
    /// records them, else the plan's own rules; never the stone choices.
    #[must_use]
    pub fn planned_overrides(&self) -> PlanSettingsOverrides {
        let mut planned = self
            .planned_rules
            .clone()
            .unwrap_or_else(|| self.overrides.clone());
        planned.stones.clear();
        planned
    }
}

/// Sets the `[axis]` table's stone choices of `document` from the choices the loader keeps in
/// `plan.overrides.stones`: every choice except the box poses `pose_choices` already carries
/// (a stone with only a box pose stays in `[[pose_choices]]`).
fn set_axis_stones(document: &mut dto::SavedPlanDto, plan: &format::LoadedPlan) {
    let posed: BTreeSet<(u32, u32)> = plan
        .pose_choices
        .iter()
        .map(|choice| (choice.layout, choice.stone))
        .collect();
    let stones: Vec<axis::StoneChoiceDto> = plan
        .overrides
        .stones
        .iter()
        .filter(|&(&(layout, stone), _)| !posed.contains(&(layout, stone)))
        .map(|(&(layout, stone), choice)| axis::StoneChoiceDto {
            layout,
            stone,
            pose: (choice.pose != 0).then_some(choice.pose),
            locked: choice.locked,
            reason: choice.reason.clone(),
            free_pose: choice.free_pose.as_ref().map(axis::free_pose_to_dto),
        })
        .collect();
    if !stones.is_empty() {
        let table = document.axis.get_or_insert_with(axis::AxisDto::default);
        table.stones = stones;
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
pub mod fixtures;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_portable;
#[cfg(test)]
mod tests_shape;
