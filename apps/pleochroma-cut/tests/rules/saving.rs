//! Source rules about saving and exporting.

use pleochroma_cut_test_support::app_source::{production_sources, source};
use pleochroma_rules::{Breach, SourceText};

use super::hits;

const WINDOW_DISK: &str = "window_disk";
const AUTOSAVE_TICK: &str = "autosave_tick";
const TEST_ONLY: &str = "test_only";
const CUT_EXTENSION: &str = "cut_extension";
const SAVED_STATUS: &str = "saved_status";

/// A look at a file on disk, which belongs to the writer's thread.
const DISK_LOOKS: &[&str] = &["FinalTarget::observe(", "FileVersion::read(", "fs::metadata("];

/// The autosave tick takes the design as it is while a solve runs, and never applies text
/// that is still being typed.
#[test]
fn a_running_solve_does_not_hold_the_autosave_up() {
    let autosave = source("src/gui/editor/native_io/autosave.rs");
    for (form, expected) in [
        ("get_solve_running(", 0),
        ("drain_pending_edits(", 0),
        ("drain_queued_edits(", 1),
    ] {
        let found = hits(AUTOSAVE_TICK, &autosave, &[form]);
        assert_eq!(found.len(), expected, "{form}: {found:?}");
    }
}

/// Helpers for tests do not come back into the shipped files of the file names and the
/// autosave: only test modules are compiled for tests alone.
#[test]
fn the_file_names_and_the_autosave_have_no_test_only_functions() {
    let names = source("src/gui/editor/native_io/design_paths.rs");
    assert_eq!(hits(TEST_ONLY, &names, &["#[cfg(test)]"]), [] as [Breach; 0]);
    let autosave = source("src/gui/editor/native_io/autosave.rs");
    assert_eq!(
        hits(TEST_ONLY, &autosave, &["#[cfg(test)]"]).len(),
        hits(TEST_ONLY, &autosave, &["#[cfg(test)]mod"]).len()
    );
}

/// Nobody calls the look at a destination on the window thread: the one call is the worker's.
#[test]
fn the_disk_is_looked_at_only_inside_the_worker() {
    let mut plans = Vec::new();
    let mut looks = Vec::new();
    for file in production_sources().iter().filter(|file| {
        file.path().starts_with("src/gui/editor/native_io/")
            || file.path().starts_with("src/gui/library/")
    }) {
        for _ in hits(WINDOW_DISK, file, &["plan_final_path("]) {
            plans.push(file.path().to_owned());
        }
        for _ in hits(WINDOW_DISK, file, &["FinalTarget::observe("]) {
            looks.push(file.path().to_owned());
        }
    }
    let confirm = "src/gui/editor/native_io/confirm.rs";
    // The definition and the call inside the "destination-check" worker.
    assert_eq!(plans, [confirm, confirm]);
    assert_eq!(looks, [confirm]);
}

/// An export adds its extension to the typed name and never cuts one off at a dot.
#[test]
fn no_export_replaces_an_extension() {
    for path in [
        "src/gui/editor/native_io/export.rs",
        "src/gui/editor/native_io/export/schedule_text.rs",
        "src/gui/editor/cut_sheet/write.rs",
    ] {
        let found = hits(CUT_EXTENSION, &source(path), &["with_extension("]);
        assert!(found.is_empty(), "{path} cuts an extension off: {found:?}");
    }
}

/// "Saved:" names the design's own file: only the native save records it, and every export
/// records its file apart.
#[test]
fn only_a_native_save_names_the_saved_file() {
    let mut saved = Vec::new();
    let mut exported = Vec::new();
    for file in &production_sources() {
        for _ in hits(SAVED_STATUS, file, &["record_last_saved_path("]) {
            saved.push(file.path().to_owned());
        }
        for _ in hits(SAVED_STATUS, file, &["record_last_export("]) {
            exported.push(file.path().to_owned());
        }
    }
    let finish = "src/gui/editor/native_io/save_finish.rs";
    // The definition and the one call.
    assert_eq!(saved, [finish, finish]);
    // The definition and the calls of the schedule, the sheet and the diagram.
    assert_eq!(exported, ["src/gui/editor/native_io/export.rs"; 4]);
}

/// Which of `words` the comments of `file` hold, also across a line break.
fn named_in_comments(file: &SourceText, words: &[&str]) -> Vec<String> {
    let comments: Vec<String> = file.comments().into_iter().map(|comment| comment.text).collect();
    let text = comments.join(" ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words
        .iter()
        .filter(|word| text.contains(**word))
        .map(|word| format!("{}: {word}", file.path()))
        .collect()
}

/// The comments of the file code name nothing that does not exist and number no groups of
/// modules. The words are put together here, so that no text rule reads them in this file.
#[test]
fn no_comment_names_what_does_not_exist() {
    let gone = [
        concat!("PENDING", "_MISMATCH"),
        concat!("delete_leftover", "_autosave"),
        concat!("write", "_autosave"),
        concat!("Group ", "1"),
        concat!("Group ", "2"),
        concat!("Group ", "3"),
        concat!("Group ", "4"),
        concat!("why this is a ", "distinct path"),
    ];
    let mut breaches = Vec::new();
    for file in production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/editor/native_io/"))
    {
        breaches.extend(named_in_comments(file, &gone));
    }
    let meta_tests = source("src/gui/editor/native_io/design_meta_tests.rs");
    let assembly = [concat!("with no ", "assembly step")];
    breaches.extend(named_in_comments(&meta_tests, &assembly));
    assert!(breaches.is_empty(), "{breaches:#?}");

    let sample = SourceText::new("example.rs", "// see the\n// old name\nfn f() {}")
        .expect("a Rust sample");
    assert_eq!(named_in_comments(&sample, &["the old name", "fn f"]).len(), 1);
}

#[test]
fn a_quick_save_reads_no_disk_on_the_window_thread() {
    for path in [
        "src/gui/editor/native_io/save.rs",
        "src/gui/editor/native_io/save/writing.rs",
    ] {
        let found = hits(WINDOW_DISK, &source(path), DISK_LOOKS);
        assert!(found.is_empty(), "{path} looks at the disk on the window thread: {found:?}");
    }
    let sample = SourceText::new("example.rs", "fn f() { FinalTarget::observe(p, true); }")
        .expect("a Rust sample");
    assert_eq!(hits(WINDOW_DISK, &sample, DISK_LOOKS).len(), 1);
}
