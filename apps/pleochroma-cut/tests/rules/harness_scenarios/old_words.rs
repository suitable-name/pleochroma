//! Sentences about an earlier program that the text rules cannot see stay out of the scenarios.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SourceText, flat};

use super::sample;

/// The words of `words` that stand in a comment or a string of `source`, also over a line break.
fn old_words(source: &SourceText, words: &[&str]) -> Vec<String> {
    let comments: Vec<String> = source.comments().into_iter().map(|c| c.text).collect();
    let literals: Vec<String> = source.literals().into_iter().map(|l| l.text).collect();
    let texts = [flat(&comments.join(" ")), flat(&literals.join(" "))];
    words
        .iter()
        .filter(|&&word| texts.iter().any(|text| text.contains(word)))
        .map(|&word| word.to_owned())
        .collect()
}

#[test]
fn the_scenarios_say_what_the_program_does_now() {
    let samples: [(&str, &[&str], &[&str]); 5] = [
        (
            "// shown over it,\n// as before.",
            &["as before"],
            &["as before"],
        ),
        ("// shown as\n// before.", &["as before"], &["as before"]),
        (
            "fn f() { let x = \"the obsolete Both button\"; }",
            &["obsolete Both"],
            &["obsolete Both"],
        ),
        ("fn as_before() {}", &["as before"], &[]),
        ("// as before.", &[], &[]),
    ];
    for (text, words, found) in samples {
        assert_eq!(old_words(&sample(text), words), found, "{text}");
    }

    let files: [(&str, &str); 5] = [
        ("hdr_design_order.rs", "as before"),
        ("main_window.rs", "obsolete Both"),
        ("material_reference.rs", "the removed Gem Data"),
        ("material_reference/stone_card.rs", "the removed Gem Data"),
        ("harness_infra.rs", "the old, silent code"),
    ];
    for (file, words) in files {
        let path = format!("tests/ui_harness/scenarios/{file}");
        assert_eq!(
            old_words(&source(&path), &[words]),
            [] as [String; 0],
            "{path}"
        );
    }
}
