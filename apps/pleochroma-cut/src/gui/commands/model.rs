//! The Rust side of `CommandModel` (`ui/models/commands.slint`): the command table asked by id,
//! for the menus, the buttons and the keys.
//!
//! The pure callback `reason` captures the facts with the ordinary property getters, which Slint
//! records like any property read, so a binding that calls it is evaluated again when a fact
//! changes.

use super::{
    registry::{Availability as _, Run},
    state::capture,
    table::COMMANDS,
};
use crate::{
    CommandModel, MainWindow,
    gui::{messages::MessageKind, show_toast},
};
use pleochroma_editor::commands::{registry::Command, rows::blocked_message, state::CommandState};
use slint::ComponentHandle;

/// The entry of the table called `id`.
fn command_of(id: &str) -> Option<&'static Command<Run>> {
    COMMANDS.iter().find(|command| command.id == id)
}

/// Why the command called `id` cannot run in `state`, as one sentence with its full stop, or
/// the empty text when it can.
fn reason_of(id: &str, state: &CommandState) -> String {
    let Some(command) = command_of(id) else {
        tracing::error!("there is no command {id:?}");
        return "There is no such command.".to_owned();
    };
    command.availability(state).map_or_else(
        |reason| format!("{}.", reason.strip_suffix('.').unwrap_or(&reason)),
        |()| String::new(),
    )
}

/// Runs the command called `id`, or says in a message why it cannot run. An unknown id is
/// logged and nothing happens.
pub(in crate::gui) fn run_by_id(ui: &MainWindow, id: &str) {
    let Some(command) = command_of(id) else {
        tracing::error!("there is no command {id:?}");
        return;
    };
    match command.availability(&capture(ui)) {
        Ok(()) => (command.run)(ui),
        Err(reason) => show_toast(
            ui,
            &blocked_message(command.title, &reason),
            MessageKind::Info,
        ),
    }
}

/// Answers `CommandModel.reason` and `run`, then tells the model that it can ask. Called once
/// while the main window is built, before the library is opened.
pub(in crate::gui) fn install_command_model(ui: &MainWindow) {
    let model = ui.global::<CommandModel>();
    let weak = ui.as_weak();
    model.on_reason(move |id| {
        weak.upgrade()
            .map_or_else(Default::default, |ui| reason_of(&id, &capture(&ui)).into())
    });
    let weak = ui.as_weak();
    model.on_run(move |id| {
        if let Some(ui) = weak.upgrade() {
            run_by_id(&ui, &id);
        }
    });
    model.set_ready(true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LibrarySessionModel, MessageModel, ShortcutsModel, gui::messages};
    use pleochroma_editor::commands::state::Fact;

    #[test]
    fn the_reason_for_slint_ends_with_one_full_stop() {
        let ready = CommandState::ready();
        assert_eq!(reason_of("file.save", &ready), "");
        let none = ready.clone().with(Fact::Design, false);
        assert_eq!(reason_of("file.save", &none), "Open or create a design first.");
        let mut anchored = ready.clone().with(Fact::OptimizeAvailable, false);
        anchored.explain(Fact::OptimizeAvailable, "Every tier is anchored.");
        assert_eq!(
            reason_of("solve.optimize", &anchored),
            "Every tier is anchored."
        );
        assert_eq!(reason_of("file.nope", &ready), "There is no such command.");
        assert!(command_of("file.nope").is_none());
    }

    #[test]
    fn the_command_model_answers_and_runs() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            messages::install(&ui);
            let model = ui.global::<CommandModel>();
            assert!(!model.invoke_can("help.shortcuts".into()));
            assert_eq!(
                model.invoke_why_not("help.shortcuts".into()),
                "The library is not open yet."
            );

            install_command_model(&ui);
            ui.global::<LibrarySessionModel>().set_blocked(false);
            assert!(model.invoke_can("help.shortcuts".into()));
            model.invoke_run("help.shortcuts".into());
            assert!(ui.global::<ShortcutsModel>().get_open());

            ui.global::<ShortcutsModel>().set_open(false);
            model.invoke_run("edit.undo".into());
            let messages = ui.global::<MessageModel>();
            assert_eq!(
                messages.get_text(),
                "Undo is not available right now. The editor is not ready yet."
            );
            assert_eq!(messages.get_kind(), "info");

            messages.set_text("".into());
            model.invoke_run("file.nope".into());
            assert_eq!(messages.get_text(), "");
        });
    }
}
