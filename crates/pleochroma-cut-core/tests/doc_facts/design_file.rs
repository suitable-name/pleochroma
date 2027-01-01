//! Facts moved here from the tests of `pleochroma` (T9 Missed 3): a test of one crate reads the
//! files of that crate only. Rows about `design_file.rs`, the manifest and the sources of this
//! crate.

use std::path::{Path, PathBuf};

use pleochroma_rules::doc_block;

const DESIGN_FILE: &str = include_str!("../../src/native/design_file.rs");
const MANIFEST: &str = include_str!("../../Cargo.toml");

/// The text with the comment markers at the start of a line dropped and every run of white
/// space collapsed to one space.
fn flat(text: &str) -> String {
    let unmarked: Vec<&str> = text
        .lines()
        .map(|line| {
            let line = line.trim_start();
            ["//!", "///", "//", "#"]
                .iter()
                .find_map(|marker| line.strip_prefix(marker))
                .unwrap_or(line)
        })
        .collect();
    unmarked
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every `.rs` file under `dir`, as (path, text).
fn rust_files(dir: &Path, found: &mut Vec<(PathBuf, String)>) {
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("listing {}: {e}", dir.display()));
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs")
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            found.push((path, text));
        }
    }
}

/// The writer's `InvalidField` is covered by the doc of
/// `design_to_string`.
#[test]
fn design_to_string_documents_the_invalid_field_error() {
    let doc = doc_block(DESIGN_FILE, "pub fn design_to_string(")
        .expect("design_to_string has a doc block");
    assert!(
        doc.contains("[`DesignFileError::InvalidField`]"),
        "the doc of design_to_string does not name InvalidField: {doc}"
    );
}

/// `pleochroma-cut-core` takes `serde` as a plain
/// dependency (it has no `serde` feature of its own), asks `pleochroma` for the feature, with the
/// reason in a comment, and no source file of the crate calls serde optional. Read by lines: the
/// `[dependencies]` table has a `serde` line without `optional`, `[features]` has no `serde`
/// entry, and the `pleochroma` line holds `features = ["serde"]`.
#[test]
fn serde_is_a_plain_dependency_and_no_doc_calls_it_optional() {
    let table_lines = |header: &str| -> Vec<String> {
        MANIFEST
            .replace("\r\n", "\n")
            .lines()
            .skip_while(|line| line.trim() != header)
            .skip(1)
            .take_while(|line| !line.starts_with('['))
            .filter(|line| !line.trim_start().starts_with('#'))
            .map(str::to_owned)
            .collect()
    };
    let dependencies = table_lines("[dependencies]");
    let serde = dependencies
        .iter()
        .find(|line| line.starts_with("serde ="))
        .expect("cut-core: [dependencies] has a serde line");
    assert!(
        !serde.contains("optional"),
        "cut-core: serde is optional: {serde}"
    );
    assert!(
        table_lines("[features]")
            .iter()
            .all(|line| !line.starts_with("serde")),
        "cut-core has no serde feature, so no doc may call serde optional there"
    );
    let pleochroma = dependencies
        .iter()
        .find(|line| line.starts_with("pleochroma ="))
        .expect("cut-core: [dependencies] has a pleochroma line");
    assert!(
        pleochroma.contains("features = [\"serde\"]"),
        "{pleochroma}"
    );
    assert!(flat(MANIFEST).contains("`serde` because the rough "));
    let mut files = Vec::new();
    rust_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 50, "only {} sources read", files.len());
    for (path, text) in files {
        assert!(
            !flat(&text)
                .to_lowercase()
                .contains(concat!("optional ", "serde")),
            "{} calls serde optional",
            path.display()
        );
    }
}
