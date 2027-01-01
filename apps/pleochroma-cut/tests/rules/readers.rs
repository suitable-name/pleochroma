//! Tests read source text and folders through the shared readers, not through their own.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{Breach, SourceText};

use crate::hits;

const PRIVATE_READER: &str = "PRIVATE_READER";

/// The definitions of readers that the shared modules replace.
const DEFINITIONS: &[&str] = &[
    "fn flat(",
    "fn squeezed(",
    "fn code_only(",
    "fn code_of(",
    // In two halves: no source names this removed reader in one piece.
    concat!("fn mask_", "comments("),
    "fn without_comments(",
    "fn slint_strings(",
    "fn slint_files(",
    "fn rust_files(",
    "fn body_of(",
    "fn block_at(",
    "fn section_lines(",
];

/// The folders whose tests work on folders the program writes.
const WALKING_TARGETS: &[&str] = &[
    "tests/ui_harness/",
    "tests/ui_screens/",
    "tests/tutorial_videos/",
];

/// Calls that are right: the file, how many, and why.
const ALLOWED: &[(&str, usize, &str)] = &[
    (
        "tests/tutorial_capture_workspace.rs",
        1,
        "counts the files of a folder the test wrote itself",
    ),
    (
        "tests/doc_facts/remote.rs",
        1,
        "lists the names of the documents, which are no source",
    ),
    (
        "tests/rules/icons.rs",
        1,
        "lists the pictures of the icon folder, which are no source",
    ),
    ("tests/rules/known.rs", 1, "lists the rule's own list files"),
    (
        "tests/rules/ui_inventory.rs",
        1,
        "checks that a folder holds nothing",
    ),
    (
        "tests/ui_units/fields/inspector.rs",
        1,
        "builds a tier row and reads no text",
    ),
];

/// Where `source` defines a reader of its own or walks a folder.
fn private_readers(source: &SourceText) -> Vec<Breach> {
    let mut found = hits(PRIVATE_READER, source, DEFINITIONS);
    let walks = WALKING_TARGETS
        .iter()
        .any(|folder| source.path().starts_with(folder));
    if !walks {
        found.extend(hits(PRIVATE_READER, source, &["read_dir("]));
    }
    found
}

/// Takes the allowed breaches out, and names each entry whose file has fewer than it allows.
fn without_allowed(
    mut breaches: Vec<Breach>,
    allowed: &[(&str, usize, &str)],
) -> (Vec<Breach>, Vec<String>) {
    let mut stale = Vec::new();
    for &(path, count, reason) in allowed {
        let mut taken = 0;
        breaches.retain(|hit| {
            let take = taken < count && hit.path == path;
            taken += usize::from(take);
            !take
        });
        if taken < count {
            stale.push(format!("{path}: allows {count} ({reason}), has {taken}"));
        }
    }
    (breaches, stale)
}

#[test]
fn no_test_brings_its_own_source_reader() {
    let found = sources("tests", "rs")
        .iter()
        .flat_map(private_readers)
        .collect();
    let (left, stale) = without_allowed(found, ALLOWED);
    assert_eq!(stale, [] as [String; 0]);
    assert_eq!(
        left,
        [] as [Breach; 0],
        "use pleochroma_cut_test_support::app_source, markdown and pleochroma_rules"
    );

    let read = |path: &str, text: &str| {
        SourceText::new(path, text).unwrap_or_else(|| panic!("read sample"))
    };
    let count = |path: &str, text: &str| private_readers(&read(path, text)).len();
    for (sample, breaches) in [
        ("fn flat(text: &str) -> String {", 1),
        ("pub fn section_lines<'a>(", 0),
        ("pub fn section_lines(", 1),
        ("flat(&text)", 0),
        ("fn flat_session(", 0),
        ("// fn flat(", 0),
    ] {
        assert_eq!(count("tests/a.rs", sample), breaches, "{sample}");
    }
    let walk = "for e in std::fs::read_dir(\ndir)";
    for (path, breaches) in [
        ("tests/a.rs", 1),
        ("tests/ui_harness/a.rs", 0),
        ("tests/ui_screens/a.rs", 0),
        ("tests/tutorial_videos/a.rs", 0),
    ] {
        assert_eq!(count(path, walk), breaches, "{path}");
    }

    let breach = |path: &str| Breach {
        path: path.to_owned(),
        line: 1,
        rule: PRIVATE_READER,
        text: String::new(),
        words: Vec::new(),
    };
    let entry: &[(&str, usize, &str)] = &[("tests/a.rs", 1, "x")];
    for (paths, left, named) in [
        (&["tests/a.rs", "tests/a.rs"][..], 1, 0),
        (&["tests/a.rs"][..], 0, 0),
        (&[][..], 0, 1),
        (&["tests/b.rs"][..], 1, 1),
    ] {
        let found = paths.iter().map(|path| breach(path)).collect();
        let (kept, stale) = without_allowed(found, entry);
        assert_eq!((kept.len(), stale.len()), (left, named), "{paths:?}");
    }
}
