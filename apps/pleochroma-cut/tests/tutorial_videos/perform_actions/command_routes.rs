//! The two ways a filmed command is found on screen: through the command palette, or as the
//! visible control of the command bar.

use crate::{
    director::Film,
    pacing,
    targets::{self, Resolved, Spot},
};
use pleochroma_cut::{
    CommandPaletteModel,
    harness_lessons::film_command::FilmCommand,
    harness_support::{self, SecondaryWindow},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

impl Film<'_> {
    /// Films running `command` through the command palette: Ctrl+K, the command's title typed
    /// into the search field and a click on its row.
    pub(super) fn film_palette_command(&mut self, command: FilmCommand) -> Result<(), String> {
        let title = harness_support::command_title(command.id())
            .ok_or_else(|| format!("the command palette has no command {}", command.id()))?;
        let palette_model = self.ui.global::<CommandPaletteModel>();
        if !palette_model.get_open() {
            self.rec
                .press_keys(self.ui.window(), "Ctrl+K")
                .map_err(|e| format!("open command palette: {e:?}"))?;
        }
        if !pacing::wait_real(pacing::START_TIMEOUT, || palette_model.get_open()) {
            return Err("Ctrl+K did not open the command palette".into());
        }
        let search = targets::text_input(&self.view(), "Search Commands")
            .ok_or("command palette search input is missing")?;
        self.click_and_type(&search, title)?;
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            palette_model.get_query() == title
                && palette_model
                    .get_rows()
                    .iter()
                    .any(|row| row.title == title && row.reason.is_empty())
        }) {
            return Err(format!(
                "palette command {title:?} did not become available"
            ));
        }
        // Scope the result to the palette: a title can also occur in a
        // menu or elsewhere behind its modal backdrop.
        let palette = self
            .view()
            .root
            .query_descendants()
            .match_inherits("CommandPalette")
            .find_first()
            .ok_or("command palette is not visible")?;
        let row_spot = palette
            .query_descendants()
            .match_inherits("PaletteRowView")
            .find_all()
            .into_iter()
            .filter(|row| row.accessible_label().is_some_and(|label| label == title))
            .map(|row| Spot::of(&row))
            .find(|spot| spot.usable(self.view().size))
            .ok_or_else(|| format!("palette command {title:?} is not visible"))?;
        self.click_and_invoke(&row_spot)?;
        if palette_model.get_open() {
            return Err(format!(
                "clicking palette command {title:?} did not activate it"
            ));
        }
        self.hold(Duration::from_millis(500))?;
        if command == FilmCommand::Manual {
            self.attach_window(SecondaryWindow::Help)?;
        }
        Ok(())
    }

    /// The visible control a command route clicks, `None` while it is off screen.
    pub(super) fn command_spot(&self, command: FilmCommand) -> Option<Spot> {
        let view = self.view();
        let resolved = |t: &str| match targets::resolve(self.ui, &view, t) {
            Resolved::Found(s) => Some(s),
            _ => None,
        };
        match command {
            FilmCommand::Solve => resolved("solve_button"),
            // The command bar's own button: the Solid view's "Facets were cut away" notice has
            // an Undo button too, and it goes away when the next verdict lands.
            FilmCommand::Undo => targets::role_label(
                &view,
                "Undo",
                uiprobe::AccessibleRole::Button,
                Some("EditorCommandBar"),
            ),
            FilmCommand::SetBaseline => resolved("snapshot_button"),
            FilmCommand::Compare => resolved("compare_button"),
            FilmCommand::ShowDesign => targets::design_pill(&view),
            // Clicked through a menu or a toolbar toggle, or run through the palette.
            FilmCommand::AdoptAll
            | FilmCommand::DeleteTier
            | FilmCommand::Snap
            | FilmCommand::Slice
            | FilmCommand::DuplicateTier
            | FilmCommand::MoveTierUp
            | FilmCommand::MoveTierDown
            | FilmCommand::Manual
            | FilmCommand::HelpForScreen
            | FilmCommand::Shortcuts
            | FilmCommand::Tutorials
            | FilmCommand::BuildLibraryDesign
            | FilmCommand::PlanRough
            | FilmCommand::AngleSweep => None,
        }
    }
}
