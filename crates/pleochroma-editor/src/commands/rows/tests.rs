use super::*;
use crate::commands::{
    registry::{Category, command},
    rules::Check,
    state::{CommandState, Fact},
};

const DESIGN_ONLY: &[Check] = &[Check::Design];

#[test]
fn a_blocked_row_carries_the_first_failing_reason() {
    let commands = [command(
        "x.open",
        "X",
        Category::Edit,
        "",
        None,
        DESIGN_ONLY,
        (),
    )];
    let state = CommandState::ready().with(Fact::Design, false);
    let rows = rows_for(&[0], &commands, |command| command.requirements_hold(&state));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].reason, "Open or create a design first");
    assert_eq!(
        blocked_message(rows[0].title, &rows[0].reason),
        "X is not available right now. Open or create a design first."
    );
}

#[test]
fn an_available_row_carries_its_category_and_shortcut_without_a_reason() {
    let commands = [
        command(
            "file.save",
            "Save",
            Category::File,
            "write store",
            Some("Ctrl+S"),
            &[],
            (),
        ),
        command(
            "edit.undo",
            "Undo",
            Category::Edit,
            "history",
            None,
            &[],
            (),
        ),
    ];
    let state = CommandState::ready();
    let rows = rows_for(&[1, 0], &commands, |command| {
        command.requirements_hold(&state)
    });
    assert_eq!(
        rows,
        vec![
            PaletteRow {
                title: "Undo",
                category: "Edit",
                shortcut: "",
                reason: String::new(),
            },
            PaletteRow {
                title: "Save",
                category: "File",
                shortcut: "Ctrl+S",
                reason: String::new(),
            },
        ]
    );
}

/// A reason that already ends in a full stop does not get a second one.
#[test]
fn a_blocked_message_has_one_full_stop() {
    assert_eq!(
        blocked_message("Compare", "Set a Baseline first"),
        "Compare is not available right now. Set a Baseline first."
    );
    assert_eq!(
        blocked_message("Compare", "Press Set as Baseline first."),
        "Compare is not available right now. Press Set as Baseline first."
    );
    assert!(blocked_message("Compare", "Wait...").ends_with("Wait..."));
}

#[test]
fn an_index_outside_the_table_is_skipped() {
    let commands = [command(
        "help.manual",
        "User Manual",
        Category::Help,
        "",
        None,
        &[],
        (),
    )];
    let state = CommandState::ready();
    let rows = rows_for(&[usize::MAX, 0], &commands, |command| {
        command.requirements_hold(&state)
    });
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "User Manual");
}

#[test]
fn the_entries_carry_each_commands_search_fields() {
    let commands = [command(
        "file.save",
        "Save",
        Category::File,
        "write store",
        Some("Ctrl+S"),
        &[],
        (),
    )];
    let view = entries(&commands);
    assert_eq!(view.len(), 1);
    assert_eq!(
        (
            view[0].id,
            view[0].title,
            view[0].keywords,
            view[0].category
        ),
        ("file.save", "Save", "write store", "File")
    );
}
