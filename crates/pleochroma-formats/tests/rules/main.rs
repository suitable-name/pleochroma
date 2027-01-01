//! The rules test of `pleochroma-formats`, on `pleochroma-rules`, and the rename guard.
//!
//! Scanned: the standard crate roots (`src`, `tests`, the README and the manifest; the crate
//! has no `benches`, `examples`, `build.rs` or `docs`, and the scan takes each root that
//! exists) with every rule of the rules crate: lint attributes, file length, the spelling
//! "color", the doc wording (`.md` files), encoding, the `[lints] workspace = true` table of
//! the manifest, and `.rs` files that no module declaration reaches.
//!
//! The one allow list is `rules/allow_wording.rs`: the lines that carry the legacy file key,
//! exact trimmed texts, one entry per breach, each with a reason. No lint attribute and no
//! long file is allowed. An entry that matches no breach fails the test. The files of
//! `HELD_TO_EVERY_RULE` are also checked on their own, with an empty allow list.
//!
//! The rename guard: the index wheel's offset is `gear_index_offset` in Rust and `.slint`, and
//! `gear_reference_angle` only as the key of the design file. The old name must not come back
//! as an identifier anywhere in the workspace's sources; the serde key and the test texts are
//! string literals, which the guard does not read.

mod allow_lints;
mod allow_wording;
mod comments;

use std::path::Path;

use pleochroma_rules::{
    Breach, ENCODING, FILE_LENGTH, FORBIDDEN_SPELLING, FORBIDDEN_WORDS, LINT_ATTRIBUTE,
    LINTS_TABLE, Rules, SPELLING, Scan, UNWIRED_FILE, WORDING, assert_breaches_allowed,
    assert_gcs_export_is_finished, check_source, code_identifiers, evaluate, module_doc,
};

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The old name of the index wheel's offset.
const OLD_NAME: &str = "gear_reference_angle";

/// Files that are also checked on their own, with no allow list.
const HELD_TO_EVERY_RULE: &[&str] = &[
    "src/asc/schedule.rs",
    "src/native/design/schema.rs",
    "src/native/design/numbers.rs",
    "src/native/design/tests.rs",
    "src/native/design/tests_index_offset.rs",
    "src/native/design/tests_file_edges.rs",
];

#[test]
fn the_crate_sources_follow_the_hard_rules_except_the_listed_places() {
    let breaches = Scan::standard(crate_dir())
        .check()
        .expect("the crate sources can be read");
    pleochroma_rules::assert_breaches_allowed_in_files(
        &breaches,
        allow_wording::ALLOW,
        allow_wording::FILES,
    );
}

/// README, comments and tests of the crate do not doubt the `.gcs` writer.
#[test]
fn no_text_of_the_formats_calls_the_gcs_writer_unfinished() {
    assert_gcs_export_is_finished(&Scan::standard(crate_dir()));
}

#[test]
fn every_source_file_is_wired_and_well_encoded() {
    let breaches: Vec<Breach> = Scan::standard(crate_dir())
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == UNWIRED_FILE || breach.rule == ENCODING)
        .collect();
    assert_breaches_allowed(&breaches, &[]);
}

// No module of the crate names its file with a path attribute.
pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

#[test]
fn the_scan_reads_the_whole_crate() {
    let files = Scan::standard(crate_dir())
        .walk()
        .expect("the crate sources can be read");
    let count_of = |ext: &str| files.iter().filter(|file| file.path.ends_with(ext)).count();
    assert!(
        count_of(".rs") > 50,
        "the scan read {} .rs files",
        count_of(".rs")
    );
    assert!(
        files.iter().any(|file| file.path == "README.md"),
        "the scan misses README.md"
    );
    assert!(
        files.iter().any(|file| file.path == "tests/rules/main.rs"),
        "the scan misses tests/rules/main.rs"
    );
    assert!(
        files.iter().any(|file| file.path == "src/lib.rs"),
        "the scan misses src/lib.rs"
    );
}

/// Every rule used here finds a breach in a sample made for it, so a rule whose pattern matches
/// nothing cannot pass unnoticed.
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
    let mixed = "a\r\nb\n";
    let cases: [(&str, &[u8], &str); 9] = [
        ("x.rs", lint.as_bytes(), LINT_ATTRIBUTE),
        ("x.rs", b"#[cfg(not(clippy))]\nfn f() {}\n", LINT_ATTRIBUTE),
        ("Cargo.toml", b"[package]\nname = \"x\"\n", LINTS_TABLE),
        ("x.rs", long.as_bytes(), FILE_LENGTH),
        ("x.rs", spelling.as_bytes(), SPELLING),
        ("x.md", wording.as_bytes(), WORDING),
        ("x.rs", mixed.as_bytes(), ENCODING),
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
    let carriage_only = check_source("x.rs", b"a\rb", &Rules::DEFAULT);
    assert!(
        carriage_only
            .iter()
            .any(|b| b.rule == ENCODING && b.text.starts_with("lone carriage return")),
        "{carriage_only:?}"
    );
}

/// A second use of the legacy key is a breach: one entry covers one line.
#[test]
fn a_second_use_of_the_legacy_key_is_a_breach() {
    let entry = allow_wording::ALLOW[0];
    let breaches: Vec<Breach> = (1..=2)
        .map(|line| Breach {
            path: entry.path.to_owned(),
            line,
            rule: SPELLING,
            text: entry.text.to_owned(),
            words: Vec::new(),
        })
        .collect();
    assert_eq!(evaluate(&breaches, &[entry]).len(), 1);
    for entry in allow_wording::ALLOW {
        assert_eq!(entry.rule, SPELLING);
        assert_ne!(entry.reason.trim(), "");
        assert!(
            entry.text.to_ascii_lowercase().contains(FORBIDDEN_SPELLING),
            "{}",
            entry.text
        );
    }
}

/// The manifest is held to the workspace lints; without the table the scan sees a breach.
#[test]
fn the_manifest_is_held_to_the_workspace_lints() {
    let manifest = std::fs::read_to_string(crate_dir().join("Cargo.toml")).expect("the manifest");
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

/// The docs of the rules files describe the lists they hold.
#[test]
fn the_rules_files_describe_the_lists_they_hold() {
    let read = |name: &str| {
        std::fs::read_to_string(crate_dir().join(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    };
    let wording = read("tests/rules/allow_wording.rs");
    let doc = module_doc(&wording).expect("allow_wording.rs has a module doc");
    assert!(doc.contains("exact trimmed text"), "{doc}");
    assert!(!doc.contains("The lines are not pinned"), "{doc}");
    assert!(!read("tests/rules/main.rs").contains(concat!("const ", "REASON_WORDING")));
}

#[test]
fn the_listed_files_follow_every_rule() {
    let mut scan = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")));
    for file in HELD_TO_EVERY_RULE {
        scan = scan.file(file);
    }
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule != LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

/// The words of the code of `text` that use the old name of the index wheel's offset: any word
/// that holds `gear_reference_angle` in snake or camel form (`GearReferenceAngleNotNumeric`,
/// `set_gear_reference_angle`, the Slint property `gear-reference-angle`), and `reference_angle`
/// or `ref_angle` as whole words. A Slint dash counts as an underscore.
fn old_name_uses(path: &str, text: &str) -> Vec<(usize, String)> {
    let is_slint = Path::new(path)
        .extension()
        .is_some_and(|ext| ext == "slint");
    let text = if is_slint {
        text.replace('-', "_")
    } else {
        text.to_owned()
    };
    code_identifiers(path, &text)
        .into_iter()
        .filter(|(_, word)| {
            let lower = word.to_ascii_lowercase();
            lower.replace('_', "").contains("gearreferenceangle")
                || lower == "reference_angle"
                || lower == "ref_angle"
        })
        .collect()
}

/// The guard sees each shape the old name takes: a Slint property with dashes, a compound
/// accessor, a CamelCase variant, and the two short names as whole words; and it does not read
/// comments, string literals or a longer unrelated word.
#[test]
fn the_old_name_guard_reports_every_shape_of_the_old_name() {
    let slint = "property <string> gear-reference-angle;\n";
    let accessor = "let a = model.get_gear_reference_angle();\n";
    let camel = "enum E { GearReferenceAngleNotNumeric }\n";
    let short = "let reference_angle = 1.0;\nlet ref_angle = 2.0;\n";
    assert_eq!(old_name_uses("x.slint", slint).len(), 1);
    assert_eq!(old_name_uses("x.rs", accessor).len(), 1);
    assert_eq!(old_name_uses("x.rs", camel).len(), 1);
    assert_eq!(old_name_uses("x.rs", short).len(), 2);
    let clean = "// the gear_reference_angle key\nlet key = \"gear_reference_angle\";\nlet reference_angle_deg = 1.0;\n";
    assert_eq!(old_name_uses("x.rs", clean), [] as [(usize, String); 0]);
}

#[test]
fn the_old_index_offset_name_is_not_an_identifier_anywhere() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scan = Scan::new(root).dir("crates").dir("apps");
    let files = scan.walk().expect("the workspace sources can be read");
    let mut found = Vec::new();
    let mut scanned = 0_usize;
    for file in &files {
        let is_source = Path::new(&file.path)
            .extension()
            .is_some_and(|ext| ext == "rs" || ext == "slint");
        let Some(text) = file.text().filter(|_| is_source) else {
            continue;
        };
        scanned += 1;
        for (line, word) in old_name_uses(&file.path, text) {
            found.push(format!("{}:{line}: {word}", file.path));
        }
    }
    assert!(scanned > 500, "the guard read only {scanned} source files");
    assert!(
        found.is_empty(),
        "`{OLD_NAME}` is used as an identifier (the field is `gear_index_offset`): {found:?}"
    );
}
