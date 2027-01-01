//! Typed concave drafts, shared parsing and atomic save/delete edits.

use pleochroma_cut_core::Edit;
use pleochroma_editor::{
    loading::{ConcaveTierFormFields, concave_tier_form_fields, parse_concave_tier_form},
    tier_save::{concave_name_clash, concave_tier_save_edit},
};

use crate::{app_state::AppState, design_state::DirtyScope};

/// Separate concave-list addressing; this index is never a flat tier index.
pub struct ConcaveDraft {
    document: u64,
    generation: u64,
    pub index: Option<usize>,
    pub fields: ConcaveTierFormFields,
}

impl ConcaveDraft {
    /// Opens a draft on an existing concave tier, or a blank one when `index` is `None`.
    ///
    /// A blank draft has no angle on purpose: the facet angle has no sensible default
    /// (0 is refused by the rule `0 < |angle| < 90`), so Save asks for it.
    ///
    /// # Errors
    ///
    /// A message when `index` no longer names a concave tier.
    pub fn capture(state: &AppState, index: Option<usize>) -> Result<Self, String> {
        let fields = match index {
            Some(index) => concave_tier_form_fields(
                state
                    .session
                    .design
                    .concave_tiers
                    .get(index)
                    .ok_or_else(|| "This concave tier no longer exists.".to_owned())?,
            ),
            None => ConcaveTierFormFields {
                tool: "CYL".into(),
                reciprocating: true,
                ..Default::default()
            },
        };
        Ok(Self {
            document: state.operations.document_id(),
            generation: state.session.current_generation(),
            index,
            fields,
        })
    }

    fn check_current(&self, state: &AppState) -> Result<(), String> {
        if self.document != state.operations.document_id()
            || self.generation != state.session.current_generation()
        {
            return Err(
                "The design changed while this draft was open. Cancel and reopen the form.".into(),
            );
        }
        Ok(())
    }

    /// Parses at full precision and records one edit; failure leaves the live design untouched.
    ///
    /// # Errors
    ///
    /// A message that names the field when the form does not parse or validate or another tier
    /// holds the name; the reason when the draft is stale; the edit engine's message when it
    /// refuses the edit.
    pub fn save(&self, state: &mut AppState) -> Result<(), String> {
        self.check_current(state)?;
        let tier = parse_concave_tier_form(&self.fields, state.session.design.meta.gear_teeth)?;
        if let Some(clash) = concave_name_clash(&state.session.design, self.index, &tier.name) {
            return Err(clash.message);
        }
        // A draft that describes the tier as it is makes no edit, only the selection.
        let edit = concave_tier_save_edit(&state.session.design, self.index, tier);
        let changed = edit.is_some();
        if let Some(edit) = edit {
            state
                .session
                .apply(edit)
                .map_err(|error| error.to_string())?;
        }
        state.session.selected_concave = Some(
            self.index
                .unwrap_or(state.session.design.concave_tiers.len() - 1),
        );
        state.selected_tier = None;
        if changed {
            self.invalidate(state);
        }
        Ok(())
    }

    /// Caller confirms destructive removal before calling this method.
    ///
    /// # Errors
    ///
    /// A message when the draft is stale, has not been added yet, or the edit is refused.
    pub fn remove(&self, state: &mut AppState) -> Result<(), String> {
        self.check_current(state)?;
        let index = self
            .index
            .ok_or_else(|| "This draft has not been added yet.".to_owned())?;
        state
            .session
            .apply(Edit::RemoveConcaveTier { index })
            .map_err(|error| error.to_string())?;
        self.invalidate(state);
        Ok(())
    }

    fn invalidate(&self, state: &mut AppState) {
        state.operations.invalidate();
        state.solve.note_edit(
            self.generation,
            state.session.current_generation(),
            DirtyScope::All,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform_mock::MockPlatform;
    use std::sync::Arc;

    #[test]
    fn stale_draft_cannot_cross_document_replacement() {
        let mut state = AppState::new(Arc::new(MockPlatform::default()));
        let draft = ConcaveDraft::capture(&state, None).unwrap();
        state.operations.replace_document();
        assert!(
            draft
                .save(&mut state)
                .unwrap_err()
                .contains("design changed")
        );
        assert_eq!(
            state.session.design.concave_tiers,
            [] as [pleochroma_cut_core::design::ConcaveTier; 0]
        );
    }

    #[test]
    fn an_untouched_draft_saves_as_nothing() {
        let mut state = AppState::new(Arc::new(MockPlatform::default()));
        let mut added = ConcaveDraft::capture(&state, None).unwrap();
        added.fields = ConcaveTierFormFields {
            name: "Tool".into(),
            angle_deg: "-42".into(),
            indices: "0 12".into(),
            tool: "CYL".into(),
            diameter_ratio: "0.2".into(),
            ..Default::default()
        };
        added.save(&mut state).unwrap();

        let draft = ConcaveDraft::capture(&state, Some(0)).unwrap();
        state.selected_tier = Some(0);
        let generation = state.session.current_generation();
        let steps = state.session.history().len_undo();
        assert_eq!(draft.save(&mut state), Ok(()));
        assert_eq!(state.session.current_generation(), generation);
        assert_eq!(state.session.history().len_undo(), steps);
        assert_eq!(state.session.selected_concave, Some(0));
        assert_eq!(state.selected_tier, None);
        assert_eq!(draft.save(&mut state), Ok(()), "its own save does not outdate it");
    }

    #[test]
    fn a_name_another_tier_holds_is_refused_with_the_shared_message() {
        let mut state = AppState::new(Arc::new(MockPlatform::default()));
        let fields = ConcaveTierFormFields {
            name: "Groove".into(),
            angle_deg: "-42".into(),
            indices: "0 12".into(),
            tool: "CYL".into(),
            diameter_ratio: "0.2".into(),
            ..Default::default()
        };
        let mut first = ConcaveDraft::capture(&state, None).unwrap();
        first.fields = fields.clone();
        first.save(&mut state).unwrap();

        let mut second = ConcaveDraft::capture(&state, None).unwrap();
        second.fields = fields;
        assert_eq!(
            second.save(&mut state),
            Err(
                "Name: Another tier is already named 'Groove' -- facet names must be unique so \
                 the cutting sheet and cutting mode can tell the tiers apart."
                    .to_owned()
            )
        );
        assert_eq!(state.session.design.concave_tiers.len(), 1);
    }

    #[test]
    fn each_supported_tool_and_motion_saves_as_one_undoable_edit() {
        for (tool, angle) in [
            ("CYL", ""),
            ("CON", "60"),
            ("CIR", ""),
            ("DSC", "90"),
            ("SPH", ""),
        ] {
            for reciprocating in [false, true] {
                let mut state = AppState::new(Arc::new(MockPlatform::default()));
                let mut draft = ConcaveDraft::capture(&state, None).unwrap();
                draft.fields = ConcaveTierFormFields {
                    name: "Tool".into(),
                    // A pavilion-side angle: the rule is 0 < |angle| < 90, so a zero angle
                    // (signed or not) is refused. The sign is what the assertion below reads.
                    angle_deg: "-42".into(),
                    indices: "0 12".into(),
                    tool: tool.into(),
                    tool_angle_deg: angle.into(),
                    diameter_ratio: "0.2".into(),
                    reciprocating,
                    ..Default::default()
                };
                draft.save(&mut state).unwrap();
                assert_eq!(state.session.design.concave_tiers.len(), 1);
                assert!(
                    state.session.design.concave_tiers[0]
                        .angle_deg
                        .is_sign_negative()
                );
                state.session.undo().unwrap();
                assert_eq!(
                    state.session.design.concave_tiers,
                    [] as [pleochroma_cut_core::design::ConcaveTier; 0]
                );
                state.session.redo().unwrap();
                assert_eq!(state.session.design.concave_tiers[0].tool.code(), tool);
            }
        }
    }
}
