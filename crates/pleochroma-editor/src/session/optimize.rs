//! Applying a portable Optimize result through the same history as other edits.

use super::{EditorSession, SessionEditError};
use crate::depth_rule::{DepthSource, depth_source};
use pleochroma_cut_core::{
    AngleChange, Design, Edit, EditError, EditRefusal, OptimizeOutcome,
    optimize::{MaterializeError, materialize_outcome, optimize_label},
};

/// Use the same one-based tier and source parameter for both forms of Optimize
/// result. Whole-design diagnostics and failures unrelated to a changed parameter
/// keep their original wording.
pub fn stale_parameter(
    design: &Design,
    edit: &EditError,
    angles: &[AngleChange],
    mut masts: impl Iterator<Item = (usize, f64)>,
) -> Option<String> {
    if matches!(
        edit.reason,
        EditRefusal::WholeDesign | EditRefusal::FollowsRelation | EditRefusal::RelationUnsatisfied
    ) {
        return None;
    }
    let index = edit.index;
    let angle = angles.iter().find(|change| change.index == index);
    let mast = masts.find(|&(tier, _)| tier == index);
    let Some(tier) = design.tiers.get(index) else {
        if angle.is_none() && mast.is_none() {
            return None;
        }
        return Some(index.checked_add(1).map_or_else(
            || "A tier in this result no longer exists. Run Optimize again.".into(),
            |number| format!("Tier #{number} no longer exists. Run Optimize again."),
        ));
    };
    let parameter =
        if angle.is_some_and(|change| change.from_deg.to_bits() != tier.angle_deg.to_bits()) {
            "angle"
        } else if mast
            .is_some_and(|(_, from)| depth_source(design, index) != Some(DepthSource::Depth(from)))
        {
            "mast"
        } else {
            return None;
        };
    let name = crate::tier_label::shown_tier_name(design, index);
    Some(format!(
        "The {parameter} of tier #{} ({name}) has changed. Run Optimize again.",
        index + 1
    ))
}

/// Validate exactly the angles delivered by the solver before exposing a preview
/// or accepting even a no-op result. Never repair a scored candidate after the fact.
pub fn check_delivered_relations(design: &Design) -> Result<(), MaterializeError> {
    let refusal = |detail| {
        MaterializeError::Edit(
            EditError::whole_design(design.tiers.len())
                .because(EditRefusal::RelationUnsatisfied)
                .with_detail(detail),
        )
    };
    let updates = super::checked_relations(design)
        .map_err(|error| refusal(super::relation_message(&error)))?;
    for (index, angle) in updates {
        if design.tiers[index].angle_deg.to_bits() != angle.to_bits() {
            return Err(refusal(format!(
                "{} does not match its relation.",
                crate::tier_label::message_tier_label(design, index)
            )));
        }
    }
    Ok(())
}

impl EditorSession {
    /// Validates the source, parameters and geometry before applying the accepted
    /// angles and mast changes in a single undo step, including relation followers.
    /// Returns the changed tier count. A positive count advances generation once.
    /// `Ok(0)` leaves the session untouched.
    ///
    /// # Errors
    ///
    /// A stale parameter identifies its tier. A provenance or geometry failure
    /// carries the reason for the whole design. A refused edit preserves the session,
    /// including the saved mark and any waiting notice. The caller owns the pending
    /// outcome and can discard it on refusal.
    pub fn apply_optimize_outcome(
        &mut self,
        outcome: &OptimizeOutcome,
    ) -> Result<usize, EditError> {
        let (_, batch, changed) = materialize_outcome(&self.design, outcome)
            .and_then(|result| {
                check_delivered_relations(&result.0)?;
                Ok(result)
            })
            .map_err(|error| {
                let MaterializeError::Edit(edit) = error else {
                    return EditError::whole_design(self.design.tiers.len())
                        .with_detail(error.to_string());
                };
                let masts = outcome
                    .provenance
                    .iter()
                    .flat_map(|source| &source.masts)
                    .map(|&(index, from, _)| (index, from));
                match stale_parameter(&self.design, &edit, &outcome.changes, masts) {
                    Some(detail) => edit.with_detail(detail),
                    None => edit,
                }
            })?;
        self.apply_materialized(batch, changed)
            .map_err(|error| self.legacy_edit_error(error))
    }

    /// Commits an already validated outcome or candidate as a single labeled step.
    pub(crate) fn apply_materialized(
        &mut self,
        batch: Edit,
        changed: usize,
    ) -> Result<usize, SessionEditError> {
        if changed == 0 {
            return Ok(0);
        }

        // The accepted batch includes the followers' final angles. The session
        // computes those itself, so only submit their independent mast changes.
        let edit = if self.design.tier_relations.is_empty() {
            batch
        } else {
            super::edits_for_relation_session(&self.design, batch)
        };
        self.try_apply_mapped(edit, Some(&optimize_label(changed)))?;
        Ok(changed)
    }
}
