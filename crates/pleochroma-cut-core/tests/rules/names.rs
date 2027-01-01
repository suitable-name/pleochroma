//! No sentence of the shared crates calls the cutting instructions by their retired name.
//!
//! The crate reads its neighbors too (the file formats and the geometry), because their
//! sentences reach the screen through this crate. A string without a space is an identifier or
//! the name of a field, and is no sentence.

use std::path::Path;

use pleochroma_rules::{AllowFile, Breach, SourceText, production_files, uncovered};

const RULE: &str = "shared_sentence";

/// The sentences that are right where they stand.
const ALLOWED: &[AllowFile] = &[AllowFile {
    path: "src/design/construct.rs",
    rule: RULE,
    term: "schedule",
    reason: "an assertion for developers",
}];

/// The folders that are read: the path before a file's own, the crate and the files of it.
const CRATES: &[(&str, &str, &str)] = &[
    ("", ".", "src/"),
    ("../pleochroma-formats/", "../pleochroma-formats", "src/"),
    ("../pleochroma/", "../pleochroma", "src/geometry/"),
];

/// Whether `text` holds the retired word as a word of its own. With a `_` beside it, it is part
/// of the name of a function.
fn says_schedule(text: &str) -> bool {
    let part = |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
    ["Schedule", "schedule", "schedules"].iter().any(|word| {
        text.match_indices(word).any(|(at, _)| {
            !part(text[..at].chars().next_back()) && !part(text[at + word.len()..].chars().next())
        })
    })
}

/// The literals with a space in the shipped code of `source`, with their lines.
fn sentences(source: &SourceText) -> Vec<(usize, String)> {
    source
        .without_test_items(&[])
        .literals()
        .into_iter()
        .filter(|literal| !literal.import && literal.text.contains(' '))
        .map(|literal| (literal.line, literal.text))
        .collect()
}

/// The sentences of the three crates that say the word, and the number of files read.
fn found() -> (Vec<Breach>, usize) {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut breaches = Vec::new();
    let mut read = 0;
    for &(prefix, folder, below) in CRATES {
        let files = production_files(&base.join(folder), &[])
            .unwrap_or_else(|error| panic!("cannot read {folder}: {error}"));
        for file in files.iter().filter(|file| file.path.starts_with(below)) {
            let text = file
                .text()
                .unwrap_or_else(|| panic!("{} is not UTF-8", file.path));
            let source = SourceText::new(&file.path, text)
                .unwrap_or_else(|| panic!("{}: unsupported source", file.path));
            read += 1;
            for (line, sentence) in sentences(&source) {
                if says_schedule(&sentence) {
                    breaches.push(Breach {
                        path: format!("{prefix}{}", file.path),
                        line,
                        rule: RULE,
                        text: "schedule".to_owned(),
                        words: Vec::new(),
                    });
                }
            }
        }
    }
    (breaches, read)
}

/// A source and whether the rule finds the word in it.
const SAMPLES: &[(&str, bool)] = &[
    (r#"const A: &str = "the schedule is empty";"#, true),
    (r#"const A: &str = "the schedules differ";"#, true),
    (
        r#"const A: &str = "to_asc_schedule_from_solved: not aligned";"#,
        false,
    ),
    (r#"const A: &str = "schedule.gear_teeth";"#, false),
    ("// the schedule is empty\n", false),
    (
        "#[cfg(test)]\nmod tests {\n    const A: &str = \"the schedule is empty\";\n}\n",
        false,
    ),
];

/// Pins that no sentence of the core, the formats or the geometry says the retired word.
#[test]
fn no_sentence_of_the_shared_crates_says_schedule() {
    let (breaches, read) = found();
    assert!(read > 50, "only {read} files were read");
    let (open, problems) = uncovered(&breaches, &[], ALLOWED);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let open: Vec<String> = open
        .iter()
        .map(|breach| format!("{}:{}", breach.path, breach.line))
        .collect();
    assert_eq!(open, [] as [String; 0]);

    for &(text, expected) in SAMPLES {
        let source = SourceText::new("sample.rs", text).unwrap_or_else(|| panic!("read {text}"));
        let says = sentences(&source)
            .iter()
            .any(|(_, sentence)| says_schedule(sentence));
        assert_eq!(says, expected, "{text}");
    }
}
