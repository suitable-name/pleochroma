//! The command palette: the commands of the app, reachable from the keyboard.
//!
//! Ctrl+K (or Ctrl+Shift+P, or Edit > Command Palette...) opens a search box over one table
//! of commands. Typing narrows the list with a forgiving fuzzy search, Up and Down move the
//! highlight, Enter runs the highlighted command and Escape closes the palette.
//!
//! What a command is, when it can run, the fuzzy ranking, the recent commands and the listed
//! rows are the shared core in `pleochroma_editor::commands`. The desktop keeps:
//!
//! - [`table`] -- the one table of commands. Adding a command is one entry there.
//! - [`registry`] -- the desktop's run value and its own condition on top of a command's
//!   requirements.
//! - [`state`] -- the facts, read from the main window. A command the worked-example guide
//!   has locked is disabled with the reason "Locked by the guide".
//! - [`context`] -- which commands the palette offers on the page on screen: the designing
//!   commands (greyed while the picture is not the editor's design) and the picture's controls
//!   on the Design place, the instructions on the Cutting Instructions tab, and so on. A
//!   command that belongs to another page is not listed at all.
//! - [`run`] -- what the commands do beyond calling one Slint callback.
//! - [`palette`] -- the wiring to `ui/models/command_palette.slint`.
//! - [`model`] -- the wiring to `ui/models/commands.slint`, through which the menu bar, the
//!   keys and the buttons ask the same table.
//!
//! A command never reimplements an action: it invokes the same Slint callback or sets the
//! same property its menu item or button does.

mod context;
mod model;
mod palette;
mod registry;
mod run;
mod state;
mod table;

pub(in crate::gui) use palette::setup_command_palette;
// The command table as Slint asks it.
pub(in crate::gui) use model::install_command_model;
// The tier editor's reveal, which the Slint callbacks ask for.
pub(in crate::gui) use run::install_navigation;
// The facts as the table reads them, for the test of the tier rows that feed them.
#[cfg(test)]
pub(in crate::gui) use state::capture;
// What the guide's Next button does on an unfinished step goes through the same functions the
// buttons and the palette use.
pub(in crate::gui) use run::{
    add_tier, set_solid_view_mode, show_edit_view, show_history_view, show_inspector_tab,
};
// The navigation helpers, for the commit points of actions outside the palette (a tier shown
// from the Cutting Instructions, "Show Me Where", Edit as Text, the Optimize landing), so
// every "show this area" goes through one implementation.
pub(in crate::gui) use run::{
    PANE_3D, PANE_TIER_EDITOR, TAB_3D, TAB_FILES, edit_view_showing, request_pane,
    leave_tune_view, show_design_picture, show_optimize_view, show_tab, show_tier,
};
// Reveals at the commit points of the library import and the Material Editor's save.
pub(in crate::gui) use run::{open_stone_properties, show_library_panel};
// Read by the shortcut table's test, which checks every shortcut shown in the palette is a
// real row of that table.
#[cfg(test)]
pub(in crate::gui) use table::COMMANDS;

use crate::MainWindow;
use pleochroma_editor::commands::rows::blocked_message;
use registry::Availability as _;

/// The palette title of the command called `id`; `None` when the table has no such command.
#[cfg(any(test, feature = "ui-harness"))]
pub fn title_of(id: &str) -> Option<&'static str> {
    table::COMMANDS
        .iter()
        .find(|command| command.id == id)
        .map(|command| command.title)
}

/// Runs the command called `id` for the guide's Next button: the app doing the step, so the
/// guide's own control locks do not apply, while every other requirement (a design is open,
/// nothing else is solving) still does.
///
/// # Errors
///
/// A sentence for the learner: there is no such command, or it cannot run right now.
pub(in crate::gui) fn run_unlocked(ui: &MainWindow, id: &str) -> Result<(), String> {
    let command = table::COMMANDS
        .iter()
        .find(|command| command.id == id)
        .ok_or_else(|| format!("There is no command {id:?}."))?;
    command
        .availability(&state::capture(ui).without_guide_locks())
        .map_err(|reason| blocked_message(command.title, &reason))?;
    (command.run)(ui);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::guide::PERFORM_COMMANDS;

    #[test]
    fn every_command_a_guide_step_may_run_is_in_the_table() {
        for id in PERFORM_COMMANDS {
            assert!(
                table::COMMANDS.iter().any(|command| command.id == *id),
                "the guide may run {id}, which the command table does not have"
            );
        }
    }
}
