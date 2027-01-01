//! The words of the design's gear index offset, in the desktop and the web page.
//!
//! The owner's decided texts (`pleochroma_editor::index_offset`) are the label "Index offset
//! (teeth)", the hint "Shifts every index by this many teeth" and the error "The index offset
//! must be a number of teeth." The Slint files repeat the label and the hint, so this test
//! compares them with the constants, and no text the user reads may still call the offset a
//! reference angle (it is a number of teeth, not an angle). The stored keys
//! `gear_reference_angle` and `gear_reference_angle_deg` keep their names: they are not
//! words a user reads.

use std::path::{Path, PathBuf};

use pleochroma_editor::index_offset::{INDEX_OFFSET_ERROR, INDEX_OFFSET_HINT, INDEX_OFFSET_LABEL};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(relative: &str) -> String {
    std::fs::read_to_string(workspace().join(relative))
        .unwrap_or_else(|error| panic!("{relative}: {error}"))
}

/// Every file under `relative` with one of the extensions, as `(path, text)`.
fn files_under(relative: &str, extensions: &[&str]) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut pending = vec![workspace().join(relative)];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            let entries = std::fs::read_dir(&path).expect("a folder can be read");
            pending.extend(entries.map(|entry| entry.expect("a directory entry").path()));
        } else if path
            .extension()
            .is_some_and(|ext| extensions.iter().any(|wanted| ext == *wanted))
        {
            let text = std::fs::read_to_string(&path).expect("a text file");
            found.push((path.display().to_string(), text));
        }
    }
    found
}

#[test]
fn the_decided_words_are_the_ones_in_the_constants() {
    assert_eq!(INDEX_OFFSET_LABEL, "Index offset (teeth)");
    assert_eq!(INDEX_OFFSET_HINT, "Shifts every index by this many teeth");
    assert_eq!(
        INDEX_OFFSET_ERROR,
        "The index offset must be a number of teeth."
    );
}

/// The desktop's field: the row label, the screen reader label and the hint read the decided
/// words, and the old degrees wording is gone. Fails when the sheet says degrees again.
#[test]
fn the_desktop_field_reads_the_decided_label_and_hint() {
    let sheet = read("apps/pleochroma-cut/ui/components/editor_design_sheet.slint");
    assert!(sheet.contains(&format!("label: \"{INDEX_OFFSET_LABEL}\";")));
    assert!(sheet.contains(&format!("reader_label: \"{INDEX_OFFSET_LABEL}\";")));
    assert!(sheet.contains(&format!("hint: \"{INDEX_OFFSET_HINT}\";")));
    assert!(!sheet.contains("in degrees around the stone"));
}

/// The web page's field reads the label, and its error is the decided one.
#[test]
fn the_web_field_reads_the_decided_label_and_error() {
    let page = read("apps/pleochroma-web/ui/editor/design_settings.slint");
    assert!(page.contains(&format!("label: \"{INDEX_OFFSET_LABEL}\";")));
    let reader = read("crates/pleochroma-web-core/src/typed_forms.rs");
    assert!(
        reader.contains("index_offset_from_text("),
        "the page's apply reads the field through the shared texts"
    );
    let settings = read("apps/pleochroma-web/src/editor/settings/mod.rs");
    assert!(!settings.contains("must be a finite number"));
}

/// Both pages and the desktop's apply give the error for text that is no number of teeth.
#[test]
fn text_that_is_no_number_of_teeth_gets_the_decided_error() {
    use pleochroma_editor::index_offset::index_offset_from_text;
    for text in ["", "abc", "NaN", "inf"] {
        assert_eq!(
            index_offset_from_text(text).unwrap_err(),
            INDEX_OFFSET_ERROR
        );
    }
    let sheet = read("apps/pleochroma-cut/src/gui/editor/callbacks/tier_actions/design_sheet.rs");
    assert!(sheet.contains("index_offset_from_text("));
}

/// No text a user reads calls the offset a reference angle: the Slint files of both apps, the
/// manual, the messages of the file readers and the editor's raw-text plan, the web page's
/// messages. Fails on "reference angle", "Ref. angle" or "reference-angle" in any of them.
#[test]
fn no_user_text_says_reference_angle() {
    let mut files = Vec::new();
    files.extend(files_under("apps/pleochroma-cut/ui", &["slint"]));
    files.extend(files_under("apps/pleochroma-web/ui", &["slint"]));
    files.extend(files_under("apps/pleochroma-cut/docs/manual", &["md"]));
    files.extend(files_under("crates/pleochroma-formats/src/asc", &["rs"]));
    files.extend(files_under(
        "crates/pleochroma-editor/src/raw_text",
        &["rs"],
    ));
    files.extend(files_under(
        "apps/pleochroma-web/src/editor/settings",
        &["rs"],
    ));
    for name in ["design_forms.rs", "design_sheet.rs"] {
        files.push((
            name.to_owned(),
            read(&format!(
                "apps/pleochroma-cut/src/gui/editor/callbacks/tier_actions/{name}"
            )),
        ));
    }
    assert!(
        files.len() > 100,
        "the scan read only {} files",
        files.len()
    );
    let mut found = Vec::new();
    for (path, text) in &files {
        for (number, line) in text.lines().enumerate() {
            let lower = line.to_ascii_lowercase();
            if ["reference angle", "ref. angle", "reference-angle"]
                .iter()
                .any(|banned| lower.contains(banned))
            {
                found.push(format!("{path}:{}", number + 1));
            }
        }
    }
    assert!(found.is_empty(), "the offset is called an angle: {found:?}");
}
