//! Comments of the library that say what the code does.

use pleochroma_cut_test_support::app_source::{parts, source};
use pleochroma_rules::flat;

/// A file and a sentence its comments must not hold.
const WRONG: &[(&str, &str)] = &[
    (
        "src/gui/library/search/mod.rs",
        "slow, performance-filtered local query",
    ),
    (
        "src/gui/library/search/fetch.rs",
        "Used by the post-write refresh",
    ),
    ("src/gui/library/remote.rs", "Browse library"),
    ("src/gui/library/remote.rs", "The UI disables"),
    (
        "src/gui/library/remote.rs",
        "The sort and tag filters are sent to the remote search",
    ),
    ("src/gui/library/remote.rs", "tier_actions::lifecycle"),
    (
        "src/gui/library/search/remote_search.rs",
        "is shown as a lower bound",
    ),
    ("src/gui/library/local/organize.rs", "update_diagram_metadata"),
    ("src/gui/library/local/organize.rs", "MetadataUpdate"),
    (
        "src/gui/library/local/organize/tests.rs",
        "update_diagram_metadata",
    ),
    ("src/gui/library/local/organize/tests.rs", "MetadataUpdate"),
    (
        "src/gui/library/status.rs",
        "a message another feature wrote directly",
    ),
    (
        "src/gui/editor/callbacks/tier_actions/lifecycle/selection.rs",
        "fetch_remote_design_source",
    ),
    ("ui/models/library.slint", "is a no-op in Rust"),
    ("ui/types.slint", "tags_by_entry"),
];

/// A file and a sentence its comments hold.
const RIGHT: &[(&str, &str)] = &[
    (
        "ui/models/library.slint",
        "Filtering by a name that no longer exists is an error on the list's status line",
    ),
    ("ui/types.slint", "Database::tags_for_entries"),
];

/// The comments of `path` as one line of words.
fn said(path: &str) -> String {
    let files = if path.ends_with("/tests.rs") {
        vec![source(path)]
    } else {
        parts(path)
    };
    let lines: Vec<String> = files
        .iter()
        .flat_map(pleochroma_rules::SourceText::comments)
        .map(|comment| comment.text)
        .collect();
    flat(&lines.join(" "))
}

#[test]
fn the_comments_of_the_library_say_what_the_code_does() {
    for &(path, sentence) in WRONG {
        assert!(!said(path).contains(sentence), "{path}: {sentence}");
    }
}

#[test]
fn the_comments_of_the_slint_types_say_what_rust_does() {
    for &(path, sentence) in RIGHT {
        assert!(said(path).contains(sentence), "{path}: {sentence}");
    }
}
