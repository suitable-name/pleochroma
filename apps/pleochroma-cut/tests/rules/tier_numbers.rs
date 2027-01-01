//! A tier is called by the number the tier form uses, which counts from 1. That number is
//! made in Rust (or added in the Slint expression), so no text of the desktop or the browser
//! puts a value directly behind `#`, where a 0-based position would be read as a number.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::SourceText;

/// How many literals of `source` print a value directly behind `#`. The source text is asked,
/// not the decoded text, which shows a value as `{..}`.
fn prints_a_position(source: &SourceText) -> usize {
    source
        .literals()
        .iter()
        .filter(|literal| source.text()[literal.span.clone()].contains("#\\{"))
        .count()
}

/// The number of positions printed by the Slint sample `text`.
fn sample(text: &str) -> usize {
    let source = SourceText::new("sample.slint", text).expect("a Slint sample is read");
    prints_a_position(&source)
}

#[test]
fn no_text_of_the_ui_prints_a_position_as_a_number() {
    for folder in ["ui", "../pleochroma-web/ui"] {
        let files = sources(folder, "slint");
        assert!(!files.is_empty(), "{folder} holds Slint files");
        for file in &files {
            assert_eq!(prints_a_position(file), 0, "{}", file.path());
        }
    }

    let printed = r#"component A { out property <string> t: "Tier #\{row.tier_index} \"\{row.name}\""; }"#;
    assert_eq!(sample(printed), 1);
    let added = r#"component B { out property <string> t: "Tier #" + (i + 1); }"#;
    assert_eq!(sample(added), 0);

    // The browser app has no unit test at this place, so its two files are read here.
    let compare = source("../pleochroma-web/src/editor/baseline/compare.rs");
    assert!(compare.code().contains("place_text()"));
    let table = source("../pleochroma-web/ui/editor/baseline_compare.slint");
    assert!(table.code_and_strings().contains("row.place"));
}
