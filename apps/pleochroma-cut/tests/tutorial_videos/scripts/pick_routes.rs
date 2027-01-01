//! The filming around the shared facet picking (`harness_routes::cutting`): the camera pose
//! before the pointer looks for a facet, and the hover lesson's readable panel.

use crate::{
    debug_log::{debug_check, debug_check_with},
    director::Film,
};
use pleochroma_cut::{EditorModel, ManipulateModel, SolidPreviewModel, harness_routes::cutting};
use pleochroma_editor::guide::CameraFocus;
use slint::ComponentHandle;

/// The tier the drag handle and picking lessons start from.
const CROWN_MAIN: &str = "Crown Main";

impl Film<'_> {
    /// Frames the upper side of the stone, where the facets to point at are. The Diagram does
    /// not turn with the camera.
    pub(crate) fn frame_for_pick(&mut self) -> Result<(), String> {
        if self.ui.global::<SolidPreviewModel>().get_view_mode() == 3 {
            return Ok(());
        }
        self.frame(CameraFocus::Crown, true)
    }

    /// Hovers a Crown Main facet without clicking and keeps the identifying HUD readable.
    pub(crate) fn hover_crown_facet(&mut self) -> Result<(), String> {
        self.frame_for_pick()?;
        let editor = self.ui.global::<EditorModel>();
        let before = editor.get_selected_tier_index();
        cutting::hover_facet(self, "Crown Main facet", &|hover| {
            hover.contains(CROWN_MAIN) && hover.contains('°') && hover.contains("index")
        })?;
        let preview = self.ui.global::<SolidPreviewModel>();
        if preview.get_view_mode() == 3 {
            return Err(
                "Crown Main hover lesson requires the Solid, not Diagram, hover HUD".into(),
            );
        }
        let hover = preview.get_hover_text().to_string();
        let complete = hover.contains(CROWN_MAIN) && hover.contains('°') && hover.contains("index");
        debug_check_with("hover HUD names the facet", &CROWN_MAIN, &hover, complete);
        if !complete {
            return Err(format!("Crown Main hover HUD is incomplete: {hover:?}"));
        }
        if self.ui.get_active_tab() != 0 || self.ui.global::<ManipulateModel>().get_dragging() {
            return Err(
                "Crown Main hover HUD is not visible outside the active Solid viewport".into(),
            );
        }
        let selected = editor.get_selected_tier_index();
        debug_check("selected tier unchanged by the hover", &before, &selected);
        if editor.get_selected_tier_index() != before {
            return Err(format!(
                "hovering Crown Main changed the selected tier from {before} to {}",
                editor.get_selected_tier_index()
            ));
        }
        self.hold(std::time::Duration::from_secs(2))?;
        if editor.get_selected_tier_index() != before {
            return Err("Crown Main hover changed the tier selection during the hold".into());
        }
        Ok(())
    }
}
