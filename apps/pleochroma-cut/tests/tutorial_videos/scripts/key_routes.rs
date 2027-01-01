//! Filmed key presses of the Keyboard Shortcuts lesson: the digit keys that switch the Solid
//! viewport's view mode and Ctrl+E that folds and unfolds the side panel. The lesson teaches the
//! keys, so no pill, menu or palette stands in for them, and each press is followed by the
//! visible change it must cause. The ? key is the shared route
//! (`harness_routes::preferences::show_shortcuts`).

use crate::{director::Film, pacing, support::app::pump};
use pleochroma_cut::{ParametersModel, SolidPreviewModel};
use slint::ComponentHandle;
use std::time::Duration;

impl Film<'_> {
    /// Presses the digit `key` (1 to 4) and requires the Solid viewport to show view mode `mode`.
    pub(super) fn press_view_key(&mut self, key: &str, mode: i32) -> Result<(), String> {
        self.key(key)?;
        pump(80);
        let shown = self.ui.global::<SolidPreviewModel>().get_view_mode();
        if shown != mode {
            return Err(format!(
                "pressing {key} left the view mode at {shown}, not {mode}; the Design place must \
                 be open (with its own design on the picture for the Diagram) and no text box may \
                 have the keyboard"
            ));
        }
        // The picture of the new mode arrives a frame or two later (the Diagram's first frame
        // would otherwise be shot as the "Solve to preview" placeholder).
        let ui = self.ui;
        if !pacing::wait_real(Duration::from_secs(2), || {
            let solid = ui.global::<SolidPreviewModel>();
            if mode == 3 {
                solid.get_has_diagram()
            } else {
                solid.get_has_solid()
            }
        }) {
            return Err(format!("the picture of view mode {mode} never arrived"));
        }
        pump(30);
        self.hold(pacing::RESULT_HOLD)
    }

    /// Presses Ctrl+E to fold the side panel away to its rail and once more to unfold it, and
    /// requires the panel to change both times. The app restores its global shortcut scope after
    /// a place or tab change; a click on a tab would not focus it.
    pub(super) fn fold_panel_with_keys(&mut self) -> Result<(), String> {
        let panel = self.ui.global::<ParametersModel>();
        if self.ui.get_active_tab() != 0 || !panel.get_open() {
            return Err(format!(
                "Ctrl+E lesson must start in the Design place with the side panel open: top_tab={}, panel_open={}",
                self.ui.get_active_tab(),
                panel.get_open()
            ));
        }
        self.key("Ctrl+E")?;
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            self.ui.get_active_tab() == 0 && !panel.get_open()
        }) {
            return Err(format!(
                "Ctrl+E did not fold the side panel: top_tab={}, panel_open={}",
                self.ui.get_active_tab(),
                panel.get_open()
            ));
        }
        self.hold(pacing::RESULT_HOLD)?;
        self.key("Ctrl+E")?;
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            self.ui.get_active_tab() == 0 && panel.get_open()
        }) {
            return Err(format!(
                "the second Ctrl+E did not unfold the side panel: top_tab={}, panel_open={}",
                self.ui.get_active_tab(),
                panel.get_open()
            ));
        }
        self.hold(pacing::RESULT_HOLD)
    }
}
