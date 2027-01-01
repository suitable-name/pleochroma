//! Tests take their temporary folders from `tempfile`.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::SourceText;

use crate::hits;

/// Where tests take their folders from `tempfile`, which removes them also after a failed assertion.
/// A folder stands for every `.rs` file below it, a path that ends in `.rs` for itself.
const FOLDERS: &[&str] = &[
    "src/settings",
    "src/gui/editor/native_io",
    "src/publish",
    "src/gui/main_window",
    "src/gui/main_window.rs",
    "src/gui/material_reference",
];

/// The entries of [`FOLDERS`] that hold the window's wiring, its library and the Material Reference.
const WINDOW: &[&str] = &[
    "src/gui/main_window",
    "src/gui/main_window.rs",
    "src/gui/material_reference",
];

/// A call that asks the system for its temporary folder.
const FORMS: &[&str] = &["temp_dir("];

fn entry_sources(entry: &str) -> Vec<SourceText> {
    if std::path::Path::new(entry).extension().is_some_and(|ext| ext == "rs") {
        vec![source(entry)]
    } else {
        sources(entry, "rs")
    }
}

/// The lines of `entries`, test items included, that ask for the system's temporary folder.
fn asking_lines(entries: &[&str]) -> Vec<String> {
    let mut lines = Vec::new();
    for entry in entries {
        let found = entry_sources(entry);
        assert!(!found.is_empty(), "no source in {entry}");
        for file in &found {
            let breaches = hits("temp_folder", file, FORMS);
            lines.extend(
                breaches
                    .iter()
                    .map(|hit| format!("{}:{}: {}", hit.path, hit.line, hit.text)),
            );
        }
    }
    lines
}

#[test]
fn no_test_of_the_window_writes_to_the_shared_temp_folder() {
    assert!(WINDOW.iter().all(|entry| FOLDERS.contains(entry)));
    let lines = asking_lines(WINDOW);
    assert!(lines.is_empty(), "use `tempfile`: {lines:#?}");

    for (sample, expected) in [
        ("let dir = std::env::temp_dir();", 1),
        ("let dir = env::temp_dir();", 1),
        ("// std::env::temp_dir() and env::temp_dir()", 0),
    ] {
        let text = SourceText::new("a.rs", sample).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(hits("temp_folder", &text, FORMS).len(), expected, "{sample}");
    }
}

#[test]
fn tests_make_no_temporary_folders_of_their_own() {
    assert_eq!(entry_sources("src/settings/persist.rs").len(), 1, "a single file");
    let lines = asking_lines(FOLDERS);
    assert!(lines.is_empty(), "use `tempfile`: {lines:#?}");

    for (sample, expected) in [
        (r#"std::env::temp_dir().join("x")"#, 1),
        ("std::env::\n    temp_dir\n    ()\n    .join(\"x\")", 1),
        (r#"// std::env::temp_dir().join("x")"#, 0),
        ("my_temp_dir(", 0),
    ] {
        let text = SourceText::new("a.rs", sample).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(hits("temp_folder", &text, FORMS).len(), expected, "{sample}");
    }
}
