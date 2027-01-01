//! Save & Apply of the Material Editor on the open design: checked before anything is
//! written, applied after the material is stored.

use pleochroma_cut_core::{
    Edit, History, material::ColorModeError, native::CustomMaterialSnapshot,
};
use pleochroma_editor::{
    EditorSession,
    material_pick::{material_pick_edit, named_material},
};

use crate::design_state::DesignState;

/// The change Save & Apply makes to a design, already known to be accepted.
#[derive(Debug, Clone)]
pub struct PlannedApply {
    edit: Edit,
}

/// Plans making the material `name` the material of `design`.
///
/// `snapshot` is its design-file snapshot. Nothing is changed; the edit is tried on a copy of
/// the design. A material whose snapshot cannot be made is refused, since no file could carry
/// it.
///
/// # Errors
///
/// The sentence for the user when no design is open, the snapshot cannot be made or the design
/// refuses the edit.
pub fn plan_apply(
    design: Option<&DesignState>,
    name: &str,
    snapshot: Result<CustomMaterialSnapshot, ColorModeError>,
) -> Result<PlannedApply, String> {
    let state = design.ok_or("No design is open to apply the material to.")?;
    snapshot.map_err(|error| error.to_string())?;
    let current = &state.session.design;
    let selection = named_material(&current.material, current.meta.refractive_index, name);
    let edit = material_pick_edit(current, selection);
    EditorSession::with_history(current.clone(), History::new())
        .apply(edit.clone())
        .map(|_| ())
        .map_err(|error| error.to_string())?;
    Ok(PlannedApply { edit })
}

/// Makes `plan` one undoable edit of `design`.
///
/// # Errors
///
/// The edit's refusal; the design is then unchanged.
pub fn apply_plan(design: &mut DesignState, plan: PlannedApply) -> Result<(), String> {
    design
        .session
        .apply(plan.edit)
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{design::ConstraintTier, templates::TEMPLATES};
    use pleochroma_editor::material_editor::{prefill, resolve_material_save};

    use super::*;
    use crate::design_state::DesignSource;

    fn design() -> DesignState {
        let template = &TEMPLATES[0];
        let spec = template.fresh_spec(template.default_material_selection());
        let session = EditorSession::try_from_spec(spec).expect("a usable spec");
        DesignState::new(session, DesignSource::Asc)
    }

    fn snapshot() -> CustomMaterialSnapshot {
        let mut form = prefill(None).form;
        form.name = "My Garnet".to_owned();
        resolve_material_save(&form, None)
            .expect("saves")
            .record
            .as_library()
            .try_snapshot()
            .expect("snapshots")
    }

    /// A missing design, a refused snapshot and a refused edit
    /// each stop the apply before anything changes. Fails when one of them passes as success.
    #[test]
    fn each_refusal_stops_the_apply_before_any_change() {
        assert_eq!(
            plan_apply(None, "My Garnet", Ok(snapshot())).err(),
            Some("No design is open to apply the material to.".to_owned())
        );

        let mut state = design();
        let refused = ColorModeError::NonFinite {
            field: "last_recipe.strength",
        };
        assert_eq!(
            plan_apply(Some(&state), "My Garnet", Err(refused)).err(),
            Some("the color has a value that is not a number in last_recipe.strength".to_owned())
        );

        // A tier without an identity and no identity left to give it refuses every edit.
        state.session.design.tiers.push(ConstraintTier {
            angle_deg: 41.0,
            name: "P1".to_owned(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        state.session.design.next_tier_id = u64::MAX;
        let before = state.session.design.material.clone();
        assert!(plan_apply(Some(&state), "My Garnet", Ok(snapshot())).is_err());
        assert_eq!(state.session.design.material, before);
        assert_eq!(state.session.current_generation(), 0);
    }

    /// A fresh plan applies as one undo step.
    #[test]
    fn a_planned_apply_is_one_undo_step() {
        let mut state = design();
        let before = state.session.design.material.clone();
        let plan = plan_apply(Some(&state), "My Garnet", Ok(snapshot())).expect("plans");
        apply_plan(&mut state, plan).expect("applies");
        assert_eq!(
            state.session.design.material.name.as_deref(),
            Some("My Garnet")
        );
        assert!(state.session.undo().expect("undo").is_some());
        assert_eq!(state.session.design.material, before);
        assert!(state.session.undo().expect("undo").is_none());
    }
}
