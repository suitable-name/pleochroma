//! The filmed setup of a lesson that works on "the design you have open": the clicks a learner
//! makes to get one (File, New Design..., a template card, Create), under a "Setup" chapter.
//! Nothing is created through a model callback, off camera or otherwise.

use crate::{director::Film, pacing, routes::OPEN_DESIGN_CARD, support::app::pump, targets};
use pleochroma_cut::{EditorModel, TemplateGalleryModel};
use slint::{ComponentHandle, Model};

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
        let pill = targets::design_pill(&self.view()).ok_or("Design tab is missing")?;
        self.click_and_invoke(&pill)?;
        pump(30);
        if self.ui.get_active_tab() != 0 {
            // The header's content can change while the cursor is on its way (a design just
            // picked in the library fills in its title), which moves the pills under the click.
            // A pill that moved is clicked once more where it is now.
            let again = targets::design_pill(&self.view()).ok_or("Design tab is missing")?;
            if (again.x - pill.x).abs() > 1.0 || (again.y - pill.y).abs() > 1.0 {
                self.click_and_invoke(&again)?;
                pump(30);
            }
        }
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
        let editor = self.ui.global::<EditorModel>();
        if !editor.get_new_dialog_open() {
            self.ensure_design_place()?;
            let file = targets::file_button(&self.view()).ok_or("File menu is missing")?;
            self.click_and_invoke(&file)?;
            self.hold(pacing::MENU_HOLD)?;
            let item = targets::menu_item(&self.view(), "New Design...")
                .ok_or("New Design menu item is missing")?;
            self.click_and_invoke(&item)?;
            pump(150);
            if !editor.get_new_dialog_open() {
                return Err("New Design menu click did not open the dialog".into());
            }
            self.hold(pacing::STAGE_HOLD)?;
        }
        let gallery = self.ui.global::<TemplateGalleryModel>();
        let card = gallery
            .get_shapes()
            .iter()
            .chain(gallery.get_variants().iter())
            .chain(gallery.get_blank().iter())
            .find(|card| card.template_index == OPEN_DESIGN_CARD)
            .ok_or_else(|| format!("template card {OPEN_DESIGN_CARD} is not in the gallery"))?;
        let label = if card.shape.is_empty() {
            card.name.to_string()
        } else {
            format!("{}, {}", card.name, card.shape)
        };
        let spot = targets::run_label(&self.view(), &label)
            .ok_or_else(|| format!("template card {label:?} is not visible"))?;
        self.click_and_invoke(&spot)?;
        if editor.get_new_template_index() != OPEN_DESIGN_CARD {
            return Err(format!(
                "template card click did not select {OPEN_DESIGN_CARD}"
            ));
        }
        pump(80);
        self.hold(pacing::STAGE_HOLD)?;
        let create = self.scoped_button("NewDesignDialog", "Create")?;
        self.click_and_invoke(&create)?;
        pump(100);
        if editor.get_new_dialog_open() {
            return Err("Create click left the New Design dialog open".into());
        }
        if !pacing::wait_lapse(&mut self.rec, pacing::PREPARE_TIMEOUT, || {
            editor.get_has_design() && !editor.get_solve_running()
        })? {
            return Err("the design the tutorial needs could not be created".into());
        }
        self.rec.caption("");
        Ok(())
    }
}
