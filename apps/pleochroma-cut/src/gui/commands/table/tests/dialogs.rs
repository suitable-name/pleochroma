//! What waits for an open question or an open dialog, and what runs before the library is open.

use super::*;
use crate::gui::commands::registry::{OPENS_A_DIALOG, UNDER_A_QUESTION, WITHOUT_LIBRARY};

/// Every command waits for the library and for an open question, whatever else it lists.
#[test]
fn nothing_runs_under_a_question_or_without_the_library() {
    let ready = CommandState::ready;
    let question = ready().with(Fact::QuestionOpen, true);
    let closed = ready().with(Fact::LibraryOpen, false);
    let both = question.clone().with(Fact::LibraryOpen, false);
    // Exactly the commands whose handlers exist before the library.
    assert_eq!(
        WITHOUT_LIBRARY,
        [
            "edit.preferences",
            "help.manual",
            "help.context",
            "help.glossary",
            "help.shortcuts",
        ]
    );
    for command in COMMANDS {
        let asked = if UNDER_A_QUESTION.contains(&command.id) {
            Ok(())
        } else {
            Err("Answer the open question first".into())
        };
        assert_eq!(command.availability(&question), asked, "{}", command.id);
        if WITHOUT_LIBRARY.contains(&command.id) {
            assert_ne!(
                command.availability(&closed),
                Err("The library is not open yet".into()),
                "{}",
                command.id
            );
        } else {
            for state in [&closed, &both] {
                assert_eq!(
                    command.availability(state),
                    Err("The library is not open yet".into()),
                    "{}",
                    command.id
                );
            }
        }
    }
    assert_eq!(
        entry("file.save").availability(&question.with(Fact::Design, false)),
        Err("Answer the open question first".into())
    );
    for id in WITHOUT_LIBRARY.iter().chain(UNDER_A_QUESTION) {
        entry(id);
    }
}

/// The commands with three dots that open no dialog of the main window.
const OPENS_NO_DIALOG: &[(&str, &str)] = &[
    ("file.open", "a file dialog of the system"),
    ("file.save_as", "a file dialog of the system"),
    ("file.export_asc", "a file dialog of the system"),
    ("file.export_gcs", "a file dialog of the system"),
    ("file.export_cutting_sheet", "a file dialog of the system"),
    ("file.export_cutting_sheet_pdf", "a file dialog of the system"),
    ("file.export_diagram", "a file dialog of the system"),
    ("file.save_variant", "a form of the History tab"),
    ("tools.stone_properties", "a tab of the side panel"),
    ("tools.lighting_environment", "a tab of the side panel"),
    ("tools.render_output", "a tab of the side panel"),
    ("tools.render_settings", "a tab of the side panel"),
    ("tools.plan_rough", "its own window"),
    ("help.material_reference", "its own window"),
    ("library.delete_selected", "a question"),
];

/// A command that opens a dialog waits while another dialog is open, and names it.
#[test]
fn no_command_opens_a_dialog_underneath_another() {
    let dialog = |name: &str| {
        let mut state = CommandState::ready().with(Fact::DialogOpen, true);
        state.explain(Fact::DialogOpen, name);
        state
    };
    let busy = dialog("Render Jobs");
    for &(id, _) in OPENS_A_DIALOG {
        let expected = if ["jobs.load_view", "jobs.open"].contains(&id) {
            Ok(())
        } else {
            Err("Close \"Render Jobs\" first".into())
        };
        assert_eq!(entry(id).availability(&busy), expected, "{id}");
    }
    assert_eq!(entry("file.save").availability(&busy), Ok(()));
    assert_eq!(entry("edit.undo").availability(&busy), Ok(()));
    assert_eq!(
        entry("file.new").availability(&dialog("")),
        Err("Close the open dialog first".into())
    );

    let mut seen = HashSet::new();
    for &(id, _) in OPENS_A_DIALOG {
        entry(id);
        assert!(seen.insert(id), "{id} is listed twice");
    }
    for command in COMMANDS {
        if command.title.ends_with("...") {
            assert!(
                seen.contains(command.id)
                    || OPENS_NO_DIALOG.iter().any(|(id, _)| *id == command.id),
                "{} opens something: say what",
                command.id
            );
        }
    }
    assert_eq!(
        entry("file.new").availability(&busy.with(Fact::QuestionOpen, true)),
        Err("Answer the open question first".into())
    );

    for (name, open, shut) in [
        ("Compare to Baseline", "solve.compare", "solve.retarget"),
        ("Retarget for Material", "solve.retarget", "solve.compare"),
    ] {
        let state = dialog(name);
        assert_eq!(entry(open).availability(&state), Ok(()), "{name}");
        assert_eq!(
            entry(shut).availability(&state),
            Err(format!("Close \"{name}\" first").into())
        );
    }

    // The dialog is asked before the command's own list, and that list before whose design is
    // on the picture.
    let retarget = entry("solve.retarget");
    assert_eq!(
        retarget.availability(&dialog("Render Jobs").with(Fact::Design, false)),
        Err("Close \"Render Jobs\" first".into())
    );
    let elsewhere = CommandState::ready().with(Fact::EditorDesignShown, false);
    assert_eq!(
        retarget.availability(&elsewhere),
        Err("Go back to your own design first".into())
    );
    assert_eq!(
        retarget.availability(&elsewhere.with(Fact::Design, false)),
        Err("Open or create a design first".into())
    );
}
