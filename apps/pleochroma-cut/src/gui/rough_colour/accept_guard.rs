//! What Accept checks before a fitted rough color is stored against a saved plan (the
//! desktop review): the rough and the plan the planner holds now are the ones the fit was made
//! for, and the stored plan is still the plan of that mesh.

use crate::gui::rough_plan::StoredPlan;

mod write;

pub(super) use write::{AcceptError, ConflictKind, FitWrite, StoredConflict, write_fit};

/// The rough and plan the wizard fitted, and the planner holds now, as `(mesh id, plan id)`.
/// Returns the sentence that refuses Accept, or `None` when they agree.
///
/// A planner that holds another rough (the scan was replaced), no rough, or another plan (or
/// none) than the fit was made for must not receive the color: it would be stored against the
/// wrong plan.
pub(super) fn accept_refusal(
    fitted: Option<(u64, Option<i64>)>,
    live: Option<(u64, Option<i64>)>,
) -> Option<&'static str> {
    let (fitted_mesh, fitted_plan) = fitted?;
    let Some((live_mesh, live_plan)) = live else {
        return Some("The Rough Planner no longer holds this rough. Open the wizard again.");
    };
    if live_mesh != fitted_mesh {
        return Some(
            "The rough in the Rough Planner changed since the fit. Fit the new rough, then accept.",
        );
    }
    if fitted_plan.is_some() && live_plan != fitted_plan {
        return Some(
            "The saved plan in the Rough Planner is not the plan this fit was made for. Open the wizard again.",
        );
    }
    None
}

/// Checks what the text of the saved plan says about its mesh against the mesh that was fitted.
///
/// # Errors
///
/// The plan is gone, or it was made for another rough.
pub(super) fn check_plan_mesh(stored: StoredPlan, mesh_id: u64) -> Result<(), String> {
    match stored {
        StoredPlan::Gone => {
            Err("The saved plan is gone. Save the plan in the Rough Planner again.".to_owned())
        }
        StoredPlan::Mesh(id) if id == mesh_id => Ok(()),
        StoredPlan::Mesh(_) | StoredPlan::NotMesh => Err(
            "The saved plan was made for another rough than the one that was fitted, so the color was not stored."
                .to_owned(),
        ),
    }
}

#[cfg(test)]
mod tests;
