//! The export entries of the File menus: the names of the two `.asc` exports, the warning of
//! the File button and the hints of the two Gem Cut Studio entries.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SlintTree, flat};

const MENU_BAR: &str = "ui/app.slint";
const FILE_MENU: &str = "ui/components/editor_command_bar/file_menu.slint";
const PALETTE: &str = "src/gui/commands/table.rs";
const LIBRARY_HEADER: &str = "ui/components/detail_header_actions.slint";

/// The names of the `.asc` exports among the strings of `path`, without trailing dots.
fn asc_exports(path: &str) -> BTreeSet<String> {
    source(path)
        .literals()
        .into_iter()
        .map(|literal| literal.text.replace('\u{2026}', "..."))
        .filter(|text| text.starts_with("Export ") && text.contains(".asc"))
        .map(|text| text.trim_end_matches('.').to_owned())
        .collect()
}

/// The open design's export has one name in both File menus and in the palette, and the
/// library's button has another.
#[test]
fn the_two_asc_exports_have_different_names_and_each_has_one() {
    for (path, name) in [
        (MENU_BAR, "Export Edited .asc"),
        (FILE_MENU, "Export Edited .asc"),
        (PALETTE, "Export Edited .asc"),
        (LIBRARY_HEADER, "Export .asc"),
    ] {
        assert_eq!(asc_exports(path), BTreeSet::from([name.to_owned()]), "{path}");
    }
    for path in [MENU_BAR, FILE_MENU, PALETTE] {
        assert!(
            source(path)
                .literals()
                .iter()
                .any(|literal| literal.text == "Export Edited .asc..."),
            "{path}: the name has no dots"
        );
    }
}

/// The warning of the File button quotes the buttons of the two questions, and nothing else.
#[test]
fn the_file_warning_names_the_buttons_of_the_question() {
    let menu = source(FILE_MENU).literals();
    let notes: Vec<&str> = menu
        .iter()
        .map(|literal| literal.text.as_str())
        .filter(|text| text.contains("Anyway"))
        .collect();
    let [note] = notes[..] else {
        panic!("one string is the warning: {notes:?}");
    };
    let quoted: Vec<&str> = note.split('"').skip(1).step_by(2).collect();
    assert_eq!(quoted, ["Save Anyway", "Export Anyway"]);

    let asks: Vec<String> = [
        "src/gui/editor/native_io/save.rs",
        "src/gui/editor/native_io/export.rs",
    ]
    .into_iter()
    .flat_map(|path| source(path).literals())
    .map(|literal| literal.text)
    .collect();
    for button in quoted {
        assert!(asks.iter().any(|text| text == button), "{button}");
    }
    assert!(note.contains("needs a design that solves"), "{note}");
    assert!(note.contains("unless you switched it off"), "{note}");
    for literal in &menu {
        assert!(!literal.text.contains("Save as draft"), "{}", literal.text);
        assert!(!literal.text.contains("will still work"), "{}", literal.text);
    }
}

/// The tooltip and the screen reader get one property, not two wordings.
#[test]
fn the_file_warning_reads_the_same_for_eye_and_ear() {
    let code = flat(&source(FILE_MENU).code_and_strings());
    assert_eq!(code.matches("root.warning_note").count(), 1, "{code}");
    assert!(
        code.contains("warning: root.save_warning ? root.warning_note : \"\";"),
        "{code}"
    );
    assert!(!code.contains("Saving or exporting still works"));
    assert!(!code.contains("accessible-description: EditorModel.status_text"));
}

/// The value of the `hint` of the one element of `path` whose `text` is `text`.
fn hint_of(path: &str, text: &str) -> String {
    let tree = SlintTree::new(&source(path));
    let drawn = format!("\"{text}\"");
    let hints: Vec<String> = (0..tree.blocks().len())
        .map(|id| tree.bindings(id))
        .filter(|bindings| {
            bindings
                .iter()
                .any(|binding| binding.name == "text" && binding.value.trim() == drawn)
        })
        .flatten()
        .filter(|binding| binding.name == "hint")
        .map(|binding| binding.value)
        .collect();
    let [hint] = &hints[..] else {
        panic!("{path}: one entry {text:?} has one hint, found {hints:?}");
    };
    hint.trim().trim_matches('"').to_owned()
}

/// The hints of the two Gem Cut Studio entries, and the search words of the command.
#[test]
fn the_gcs_entries_say_what_they_write() {
    assert_eq!(
        hint_of(FILE_MENU, "Export as Gem Cut Studio (.gcs)..."),
        "Write the design as edited here to a Gem Cut Studio file. Your library is not updated."
    );
    assert_eq!(
        hint_of(LIBRARY_HEADER, "Export Gem Cut Studio File"),
        "Save the cutting instructions as a Gem Cut Studio (.gcs) file."
    );

    let palette: Vec<String> = source(PALETTE)
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect();
    let title = palette
        .iter()
        .position(|text| text == "Export as Gem Cut Studio (.gcs)...")
        .expect("the palette has the export");
    assert_eq!(
        palette.get(title + 1).map(String::as_str),
        Some("export gcs save")
    );
}
