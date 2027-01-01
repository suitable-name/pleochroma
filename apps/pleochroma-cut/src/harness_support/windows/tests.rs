//! The window inventory against the app's `.slint` sources.

use super::{SecondaryWindow, WINDOW_TYPES, WindowReading, privacy_verdict};
use std::{fs, path::Path};

fn reading(label: &'static str, popups: &[usize], texts: &[&str]) -> WindowReading {
    WindowReading {
        label,
        elements: 3,
        popups: popups.to_vec(),
        texts: texts.iter().map(|&text| text.to_owned()).collect(),
    }
}

/// A finding names the window and the kind of thing, never the private text,
/// and a window or popup without an element is refused. Fails when the sentence echoes the
/// text, or an unreadable popup or window passes as clean.
#[test]
fn a_privacy_finding_never_repeats_the_text_and_an_unreadable_popup_fails() {
    let words = ["zq7marker9x".to_owned()];
    let clean = reading("main", &[2], &["Open"]);
    let verdict = |windows: &[WindowReading]| privacy_verdict(&words, windows, &[]);
    assert_eq!(verdict(std::slice::from_ref(&clean)), Ok(()));
    let private = reading("Help", &[], &["C:/Users/zq7marker9x/a.asc"]);
    assert_eq!(
        verdict(&[clean.clone(), private]),
        Err("private text in the Help window".to_owned())
    );
    assert_eq!(
        verdict(&[reading("main", &[2, 0], &[])]),
        Err("a popup of the main window cannot be inspected".to_owned())
    );
    let empty = WindowReading {
        elements: 0,
        ..clean
    };
    assert_eq!(
        verdict(&[empty]),
        Err("the main window cannot be inspected".to_owned())
    );
}

#[test]
fn private_text_is_found_in_every_message() {
    let words = ["zq7marker9x".to_owned()];
    assert_eq!(privacy_verdict(&words, &[], &[]), Ok(()));
    assert_eq!(privacy_verdict(&words, &[], &["Saved.".to_owned()]), Ok(()));
    for private in ["Saved for zq7marker9x", "For ZQ7marker9x"] {
        assert_eq!(
            privacy_verdict(&words, &[], &["Saved.".to_owned(), private.to_owned()]),
            Err("private text in a message".to_owned())
        );
    }
}

/// The names of the components of `source` that inherit `Window`.
fn window_components(source: &str) -> Vec<String> {
    source
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix("export ").unwrap_or(line);
            let (name, parent) = rest.strip_prefix("component ")?.split_once(" inherits ")?;
            (parent.split(['{', ' ']).next() == Some("Window")).then(|| name.trim().to_owned())
        })
        .collect()
}

fn visit(folder: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).expect("the ui folder can be read") {
        let path = entry.expect("the ui folder entry can be read").path();
        if path.is_dir() {
            visit(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "slint") {
            let source = fs::read_to_string(&path).expect("the ui source can be read");
            found.extend(window_components(&source));
        }
    }
}

/// The debug log and the screenshots name a window from the inventory, so
/// every window type but the main window needs exactly one entry with a name of its own. Fails
/// when a window type has no name the log can resolve.
#[test]
fn every_window_type_has_a_name_the_log_can_resolve() {
    let mut names = vec!["main"];
    for type_name in &WINDOW_TYPES[1..] {
        let entries: Vec<SecondaryWindow> = SecondaryWindow::ALL
            .into_iter()
            .filter(|window| window.type_name() == *type_name)
            .collect();
        assert_eq!(entries.len(), 1, "{type_name}");
        assert!(!names.contains(&entries[0].name()), "{type_name}");
        names.push(entries[0].name());
    }
    assert_eq!(names.len(), SecondaryWindow::ALL.len() + 1);
}

/// A `Window` of the app that the privacy inventory does not list would be
/// filmed or captured unchecked. Fails when a window is added without joining `WINDOW_TYPES`
/// (or one of the ten is dropped from it).
#[test]
fn every_window_of_the_app_is_in_the_privacy_inventory() {
    assert_eq!(
        window_components("export component A inherits Window {\ncomponent B inherits Window{"),
        ["A", "B"]
    );
    assert_eq!(
        window_components("component C inherits PopupWindow {"),
        [] as [String; 0]
    );
    let mut declared = Vec::new();
    visit(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("ui"),
        &mut declared,
    );
    declared.sort();
    let mut listed = WINDOW_TYPES.map(str::to_owned).to_vec();
    listed.sort();
    assert_eq!(declared, listed);
}
