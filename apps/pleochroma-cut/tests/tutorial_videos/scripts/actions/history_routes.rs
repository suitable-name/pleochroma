//! The History lesson's library step on the filmed app. Its History and Variants routes are
//! shared (`harness_routes::solving::history`).
use crate::{
    director::Film,
    pacing,
    settle_rules::{HistoryEditor, LibraryStep, TierFace, edit_after_undo},
};
use pleochroma_cut::EditorModel;
use slint::{ComponentHandle, Model};

/// The library step acts on the filmed app through the lesson's own visible input.
impl HistoryEditor for Film<'_> {
    fn tiers(&self) -> Vec<TierFace> {
        self.ui
            .global::<EditorModel>()
            .get_tiers()
            .iter()
            .map(|row| TierFace {
                name: row.name.to_string(),
                angle: row.angle_full.to_string(),
                indices: row.indices_full.to_string(),
            })
            .collect()
    }

    fn history(&self) -> (bool, bool) {
        let editor = self.ui.global::<EditorModel>();
        (editor.get_can_undo(), editor.get_can_redo())
    }

    fn type_angle(&mut self, tier: &str, angle: &str) -> Result<(), String> {
        self.inline_angle(tier, angle)
    }

    fn wait_until_no_redo(&mut self) -> bool {
        let editor = self.ui.global::<EditorModel>();
        pacing::wait_real(pacing::STEP_TIMEOUT, || !editor.get_can_redo())
    }
}

impl Film<'_> {
    /// Films a step whose behaviour the library defines, then holds its result.
    pub(in crate::scripts) fn film_library_step(
        &mut self,
        step: LibraryStep,
    ) -> Result<(), String> {
        match step {
            LibraryStep::EditAfterUndo => edit_after_undo(self)?,
        }
        self.hold(pacing::RESULT_HOLD)
    }
}
