//! The desktop's side of the shared command core (`pleochroma_editor::commands`): what a
//! desktop command runs, and the conditions the desktop adds to a command's requirements.
//!
//! The commands themselves are the single table in `table.rs`.

use super::context::needs_editor_design;
use crate::MainWindow;
use pleochroma_editor::commands::{
    registry::Command,
    rules::{Check, Reason},
    state::{CommandState, Fact},
};

/// The commands that run while the library is not open yet.
pub(super) const WITHOUT_LIBRARY: &[&str] = &[
    "edit.preferences",
    "help.manual",
    "help.context",
    // Their handlers are registered in `setup_without_library`.
    "help.glossary",
    "help.shortcuts",
];

/// The commands that run under an open question: they open another window.
pub(super) const UNDER_A_QUESTION: &[&str] = &["help.manual", "help.context"];

/// The commands that open a dialog of the main window or Cutting Mode, with the dialog's
/// name in `WindowState.open_dialog` (empty for Cutting Mode, which lies under every dialog).
pub(super) const OPENS_A_DIALOG: &[(&str, &str)] = &[
    ("file.new", "New Design"),
    ("edit.edit_as_text", "Edit as Text"),
    ("edit.preferences", "Preferences"),
    ("solve.retarget", "Retarget for Material"),
    ("solve.compare", "Compare to Baseline"),
    ("solve.tilt_curves", "Tilt Curves"),
    ("tools.angle_sweep", "Angle Sweep"),
    ("tools.cutting_mode", ""),
    ("tools.regenerate_previews", "Preview Images"),
    ("tools.regenerate_tilt", "Tilt Curves"),
    ("tools.regenerate_both", "Preview Images"),
    ("library.compute_ri_ranges", "Compute RI Ranges"),
    // Brings a batch dialog back, which must not come up underneath another dialog.
    ("library.show_batch", ""),
    ("tools.tilt_chart", "Tilt Performance"),
    ("tools.remote_rendering", "Remote Coordinator"),
    ("jobs.open", "Render Jobs"),
    ("library.generate_previews", "Preview Images"),
    ("library.compute_tilt_curves", "Tilt Curves"),
    ("help.glossary", "Glossary"),
    ("tools.material_editor", "Gem Material Editor"),
    ("tools.export_render", "Export High-Resolution Render"),
    ("jobs.load_view", "Render Jobs"),
    ("material.ri_chart", "RI Chart"),
    ("help.shortcuts", "Keyboard Shortcuts"),
    ("help.tutorials", "Tutorials"),
    ("help.welcome_tour", "Welcome to Pleochroma Cut"),
];

/// The run value of a desktop command. It invokes the same Slint callbacks and properties
/// the menu and the buttons use, so there is one behaviour per action.
pub type Run = fn(&MainWindow);

/// Whether a desktop command can run right now.
pub trait Availability {
    /// Whether the command can run in `state`; the error is the plain-English reason.
    ///
    /// # Errors
    ///
    /// Returns the reason of the first requirement that fails. Every command first needs the
    /// library open and no question waiting ([`WITHOUT_LIBRARY`], [`UNDER_A_QUESTION`] are
    /// exempt), and one that opens a dialog ([`OPENS_A_DIALOG`]) needs no other dialog open.
    /// A designing command also needs the editor's design on the picture
    /// ([`needs_editor_design`]), checked after its own list.
    fn availability(&self, state: &CommandState) -> Result<(), Reason>;
}

impl Availability for Command<Run> {
    fn availability(&self, state: &CommandState) -> Result<(), Reason> {
        if !WITHOUT_LIBRARY.contains(&self.id) {
            Check::LibraryOpen.verdict(state)?;
        }
        if !UNDER_A_QUESTION.contains(&self.id) {
            Check::NoQuestion.verdict(state)?;
        }
        let own = OPENS_A_DIALOG.iter().find(|(id, _)| *id == self.id);
        if let Some(&(_, dialog)) = own
            && state.explanation(Fact::DialogOpen) != Some(dialog)
        {
            Check::NoDialog.verdict(state)?;
        }
        self.requirements_hold(state)?;
        if needs_editor_design(self) {
            Check::EditorDesignShown.verdict(state)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{super::table::COMMANDS, *};

    #[test]
    fn a_blocked_start_offers_the_preferences_and_the_help_only() {
        const RUNS: [&str; 5] = [
            "edit.preferences",
            "help.manual",
            "help.context",
            "help.glossary",
            "help.shortcuts",
        ];
        let closed = CommandState::ready().with(Fact::LibraryOpen, false);
        for command in COMMANDS {
            let expected = if RUNS.contains(&command.id) {
                Ok(())
            } else {
                Err("The library is not open yet".into())
            };
            assert_eq!(command.availability(&closed), expected, "{}", command.id);
        }
        for id in WITHOUT_LIBRARY {
            assert!(COMMANDS.iter().any(|command| command.id == *id), "{id}");
        }
    }
}
