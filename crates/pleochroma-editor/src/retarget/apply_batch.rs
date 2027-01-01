//! The one undo step a Retarget Apply makes, for every front end.
//!
//! The angles and masts come first, then the material steps of
//! [`crate::material_pick::material_pick_edits`], so a Retarget to another material takes the
//! untouched look of the material it leaves away and brings the look of the new one, exactly as
//! a material pick does.

use pleochroma_cut_core::{Design, Edit, EditError, MaterialSelection};

use crate::{material_pick::material_pick_edits, session::edits_for_relation_session};

/// The edit a Retarget Apply makes on `design`.
///
/// `geometry` is the checked change of angles and masts, `target` the material to commit with
/// it. With no `target`, or the design's own material, the edit is `geometry`; else it is one
/// flat batch of the geometry steps followed by the material steps. Tiers that follow a relation
/// are left to the session ([`edits_for_relation_session`]).
#[must_use]
pub fn retarget_edit(design: &Design, geometry: Edit, target: Option<&MaterialSelection>) -> Edit {
    let steps = match target {
        Some(target) if *target != design.material => material_pick_edits(design, target.clone()),
        _ => Vec::new(),
    };
    let edit = if steps.is_empty() {
        geometry
    } else {
        let mut edits = match geometry {
            Edit::Batch(edits) => edits,
            single => vec![single],
        };
        edits.extend(steps);
        Edit::Batch(edits)
    };
    edits_for_relation_session(design, edit)
}

/// Puts `target` on a preview `design` as [`retarget_edit`] commits it: the material and the
/// look that goes with it.
///
/// # Errors
///
/// The edit engine's refusal.
pub fn take_target_material(
    design: &mut Design,
    target: &MaterialSelection,
) -> Result<(), EditError> {
    let edit = retarget_edit(design, Edit::Batch(Vec::new()), Some(target));
    design.apply_edit(edit).map(|_| ())
}

#[cfg(test)]
mod tests;
