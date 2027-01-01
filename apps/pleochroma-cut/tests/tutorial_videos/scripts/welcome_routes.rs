//! Real-input actions that let the Welcome Tour show the window parts it names.

use crate::{director::Film, pacing, targets};
use pleochroma_cut::{
    EditorModel, LibraryModel, ManipulateModel, SolidPreviewModel, harness_routes::clear_area,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

impl Film<'_> {
    pub(super) fn film_welcome_library(&mut self) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        if library.get_panel_collapsed() {
            let show = targets::role_label(
                &self.view(),
                "Show the Library List",
                AccessibleRole::Button,
                None,
            )
            .ok_or("Show the Library List button is missing")?;
            self.click_and_invoke(&show)?;
            if !pacing::wait_real(pacing::START_TIMEOUT, || !library.get_panel_collapsed()) {
                return Err("Show the Library List did not expand the Library panel".into());
            }
        }
        if !pacing::wait_real(pacing::LIBRARY_LOAD, || {
            library.get_diagram_list().row_count() > 0
        }) {
            return Err("Welcome Tour needs at least one listed Library design".into());
        }
        let initial = library
            .get_diagram_list()
            .row_data(0)
            .ok_or("first Library design row disappeared")?;
        let query: String = initial.title.trim().chars().take(4).collect();
        if query.trim().is_empty() {
            return Err("first Library design has no searchable title text".into());
        }
        let search = targets::text_input(&self.view(), "Search the Library")
            .ok_or("Search the Library input is missing")?;
        self.click_and_type(&search, &query)?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            library.get_search_text().as_str() == query
                && library.get_diagram_list().row_count() > 0
                && library.get_matched_count() > 0
        }) {
            return Err(format!(
                "Library search {query:?} did not produce matching designs"
            ));
        }
        let selected = library
            .get_diagram_list()
            .row_data(0)
            .ok_or("Library search produced no row to select")?;
        let id = selected.id;
        let editor = self.ui.global::<EditorModel>();
        if editor.get_has_design() && editor.get_is_dirty() {
            return Err(
                "the open design has unsaved changes, so a click on a library row would not open its design"
                    .into(),
            );
        }
        self.click_library_row(0, id)?;
        // The click opens the design by itself once the selection has rested.
        if !self.rec.wait_while_recording(pacing::PREPARE_TIMEOUT, || {
            editor.get_has_design()
                && editor.get_tiers().row_count() > 0
                && !editor.get_solve_running()
        })? {
            return Err("the click on the library row did not open a design with tiers".into());
        }
        if editor.get_unsaved_dialog_open() {
            return Err("opening the selected design raised an unsaved-changes question".into());
        }
        self.hold(Duration::from_secs(1))
    }

    pub(super) fn film_welcome_tier(&mut self) -> Result<(), String> {
        let editor = self.ui.global::<EditorModel>();
        let first = editor
            .get_tiers()
            .row_data(0)
            .ok_or("Welcome Tour design has no tier to select")?;
        let name = first.name.to_string();
        self.film_select_tier(&name)?;
        self.hold(Duration::from_secs(1))
    }

    pub(super) fn film_welcome_viewport(&mut self) -> Result<(), String> {
        if self.ui.global::<SolidPreviewModel>().get_view_mode() != 0 {
            self.press_view_key("1", 0)?;
        }
        let editor = self.ui.global::<EditorModel>();
        if let Some(row) = usize::try_from(editor.get_selected_tier_index())
            .ok()
            .and_then(|index| editor.get_tiers().row_data(index))
        {
            // The tier table handles Escape as the visible command for clearing its selection.
            self.film_select_tier(&row.name)?;
            self.key("Escape")?;
        }
        let manipulate = self.ui.global::<ManipulateModel>();
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            editor.get_selected_tier_index() == -1 && !manipulate.get_handles_visible()
        }) {
            return Err(format!(
                "Escape did not clear the selected tier and its handles: selected={}, handles_visible={}",
                editor.get_selected_tier_index(),
                self.ui.global::<ManipulateModel>().get_handles_visible()
            ));
        }
        let start = clear_area::drag_start(self.ui, (42.0, 22.0))?;
        let before = harness_support::camera_pose();
        self.gesture(start, (start.0 + 42.0, start.1 + 22.0), None)?;
        let after = harness_support::camera_pose();
        if (after.0 - before.0).abs() < 0.01 && (after.1 - before.1).abs() < 0.01 {
            return Err("Welcome Tour viewport drag did not change the camera pose".into());
        }
        self.hold(Duration::from_secs(1))?;
        self.press_view_key("4", 3)?;
        self.hold(Duration::from_secs(1))?;
        self.press_view_key("1", 0)?;
        self.hold(Duration::from_secs(1))
    }

    pub(super) fn film_welcome_help(&mut self) -> Result<(), String> {
        self.film_palette_introduction()?;
        self.hold(Duration::from_secs(1))
    }
}
