//! The filmed setup of a lesson that works on "the design you have open": the clicks a learner
//! makes to get one (File, New Design..., a template card, Create), under a "Setup" chapter.
//! Nothing is created through a model callback, off camera or otherwise.

use crate::{director::Film, pacing, routes::OPEN_DESIGN_CARD, support::app::pump, targets};
use pleochroma_cut::EditorModel;
use slint::ComponentHandle;

impl Film<'_> {
    /// Brings the Design place up by a click on its pill: the command bar's File menu lives
    /// there, and the Cutting Instructions and Files & Downloads places have no File button.
    /// Nothing is clicked when the Design place is already showing.
    ///
    /// # Errors
    ///
    /// The Design pill is not on screen, or the click did not show the Design place.
    pub(crate) fn ensure_design_place(&mut self) -> Result<(), String> {
        if self.ui.get_active_tab() == 0 {
            return Ok(());
        }
        // The header's content can change while the cursor is on its way, so the click looks
        // again on arrival and follows a tab that moved.
        self.click_aimed("the Design tab", |film| {
            targets::design_pill(&film.view()).map(|pill| pill.center())
        })?;
        pump(30);
        if self.ui.get_active_tab() != 0 {
            return Err("the Design tab click did not show the Design place".to_owned());
        }
        self.stage_state.view_switches += 1;
        self.hold(pacing::VIEW_SWITCH_HOLD)
    }

    /// Opens the New Design dialog from the File menu, picks the gallery card
    /// [`OPEN_DESIGN_CARD`] and clicks Create, then waits for the design to be solved.
    pub(crate) fn film_design_setup(&mut self) -> Result<(), String> {
        self.rec.chapter("Setup");
        self.rec
            .caption("Create a design to work on: File, New Design, a template, Create.");
        self.open_new_design()?;
        self.pick_template_card(OPEN_DESIGN_CARD)?;
        self.click_create_design()?;
        let editor = self.ui.global::<EditorModel>();
        if !self.rec.wait_while_recording(pacing::PREPARE_TIMEOUT, || {
            editor.get_has_design() && !editor.get_solve_running()
        })? {
            return Err("the design the tutorial needs could not be created".into());
        }
        self.rec.caption("");
        Ok(())
    }
}
