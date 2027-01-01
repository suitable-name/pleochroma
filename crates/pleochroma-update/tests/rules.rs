//! The rules test of `pleochroma-update` (the whole crate).
//!
//! The whole crate (`src`, this folder, the manifest) is held to every rule of
//! `pleochroma-rules`: no lint attributes, files at most 800 lines, the spelling "color", the
//! doc wording, UTF-8 with one line-ending style, and every `.rs` file reached by a module
//! declaration. The crate has no breach today, so the allow list is empty.

use std::path::Path;

use pleochroma_rules::{
    ENCODING, FILE_LENGTH, FORBIDDEN_SPELLING, FORBIDDEN_WORDS, LINT_ATTRIBUTE, LINTS_TABLE, Rules,
    SPELLING, Scan, WORDING, check_source,
};

pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[pleochroma_rules::RealNames {
        under: "",
        words: &["V0.7.3"],
        reason: "a sample release tag",
    }],
    stays: &[],
    ids: ("", 0),
    history: ("", 0),
    forbidden: ("", 0),
};

/// No comment, test name or file name carries the id of a board, no comment tells history and
/// none holds a name that is given up.
#[test]
fn comments_and_names_carry_no_ids_and_no_history() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    pleochroma_rules::assert_comment_rules(base, &COMMENT_RULES);
}

#[test]
fn the_crate_sources_follow_every_rule() {
    pleochroma_rules::assert_crate_clean(Path::new(env!("CARGO_MANIFEST_DIR")), &[]);
}

#[test]
fn the_scan_reads_the_sources_of_the_crate() {
    let files = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")))
        .walk()
        .expect("the crate sources can be read");
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    for expected in ["src/lib.rs", "src/tests.rs", "tests/rules.rs", "Cargo.toml"] {
        assert!(
            paths.contains(&expected),
            "the scan misses {expected}: {paths:?}"
        );
    }
}

/// Every rule that this test relies on finds a breach in a sample made for it, so a rule whose
/// pattern matches nothing cannot pass unnoticed.
#[test]
fn every_rule_matches_its_sample() {
    let lint = format!("#[{}(dead_code)]\nfn f() {{}}\n", "expect");
    let long = "fn f() {}\n".repeat(801);
    let spelling = format!("// a {FORBIDDEN_SPELLING} word\n");
    let word = FORBIDDEN_WORDS
        .iter()
        .find(|word| **word == concat!("be", "ta"))
        .expect("the word list names the status word");
    let wording = format!("a {word} here\n");
    let crlf_mixed = "a\r\nb\n";
    let cases: [(&str, &[u8], &str); 9] = [
        ("x.rs", lint.as_bytes(), LINT_ATTRIBUTE),
        ("x.rs", b"#[cfg(not(clippy))]\nfn f() {}\n", LINT_ATTRIBUTE),
        ("Cargo.toml", b"[package]\nname = \"x\"\n", LINTS_TABLE),
        ("x.rs", long.as_bytes(), FILE_LENGTH),
        ("x.rs", spelling.as_bytes(), SPELLING),
        ("x.md", wording.as_bytes(), WORDING),
        ("x.rs", crlf_mixed.as_bytes(), ENCODING),
        ("x.rs", b"\xFF\xFE", ENCODING),
        ("x.rs", b"a\rb", ENCODING),
    ];
    for (path, bytes, rule) in cases {
        let breaches = check_source(path, bytes, &Rules::DEFAULT);
        assert!(
            breaches.iter().any(|breach| breach.rule == rule),
            "rule {rule} found nothing in its sample {path}: {breaches:?}"
        );
    }
    let carriage_return = check_source("x.rs", b"a\rb", &Rules::DEFAULT);
    assert!(
        carriage_return
            .iter()
            .any(|b| b.rule == ENCODING && b.text.starts_with("lone carriage return")),
        "{carriage_return:?}"
    );
}

/// the manifest is held to the workspace lints; without the table the scan sees a breach.
#[test]
fn the_manifest_is_held_to_the_workspace_lints() {
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .expect("the manifest");
    let table = |text: &str| {
        check_source("Cargo.toml", text.as_bytes(), &Rules::DEFAULT)
            .into_iter()
            .filter(|breach| breach.rule == LINTS_TABLE)
            .count()
    };
    assert_eq!(table(&manifest), 0);
    let mut after_table = false;
    let mut dropped = false;
    let mut kept = Vec::new();
    for line in manifest.lines() {
        if line.trim() == "[lints]" {
            after_table = true;
        } else if after_table && !dropped && line.trim() == "workspace = true" {
            dropped = true;
            continue;
        }
        kept.push(line);
    }
    assert!(dropped, "the manifest has a [lints] workspace = true line");
    assert_eq!(table(&kept.join("\n")), 1);
}
