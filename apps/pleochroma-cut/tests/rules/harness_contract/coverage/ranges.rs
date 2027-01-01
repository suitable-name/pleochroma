//! Source facts about the ranges table of the Optimize tab in the UI harness.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{Breach, SourceText};

use super::compacted;

/// The rule name of a ranges table that is opened and not filled.
const RANGES_TABLE: &str = "harness_ranges-table";

/// The statement that opens the ranges table, without white space.
const OPENS: &str = ".set_ranges_open(true);";

/// The end of the statement that fills the ranges table, without white space.
const FILLS: &str = ".invoke_ranges_toggled(true)";

/// Each place that opens the ranges table and does not fill it with the next statement.
///
/// The button of the app flips the flag and then calls the callback that builds the rows, so the
/// flag alone shows an empty table.
fn ranges_without_table(source: &SourceText) -> Vec<Breach> {
    let (compact, lines) = compacted(&source.code());
    let text: Vec<_> = source.text().lines().map(str::trim).collect();
    compact
        .match_indices(OPENS)
        .filter(|&(at, _)| !fills_next(&compact[at + OPENS.len()..]))
        .map(|(at, _)| {
            let line = lines[at];
            Breach {
                path: source.path().to_owned(),
                line,
                rule: RANGES_TABLE,
                text: text.get(line - 1).copied().unwrap_or_default().to_owned(),
                words: Vec::new(),
            }
        })
        .collect()
}

/// Whether the first statement of `rest` fills the ranges table.
fn fills_next(rest: &str) -> bool {
    rest.split_once(';')
        .is_some_and(|(statement, _)| statement.ends_with(FILLS))
}

#[test]
fn an_open_ranges_table_is_filled_by_the_app() {
    for (code, expected) in [
        (
            "o.set_ranges_open(true); o.invoke_ranges_toggled(true);",
            0,
        ),
        (
            "o.set_ranges_open(\n true);\n o.invoke_ranges_toggled(true);",
            0,
        ),
        ("o.set_ranges_open(true); pump(250);", 1),
        ("o.set_ranges_open(true);", 1),
        ("o.set_ranges_open(false); pump(250);", 0),
        ("// o.set_ranges_open(true);", 0),
    ] {
        let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
        assert_eq!(ranges_without_table(&sample).len(), expected, "{code}");
    }

    let files = sources("tests/ui_harness", "rs");
    let opened: usize = files
        .iter()
        .map(|file| compacted(&file.code()).0.matches(OPENS).count())
        .sum();
    assert!(opened > 0, "no harness file opens the ranges table");
    let breaches: Vec<_> = files.iter().flat_map(ranges_without_table).collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}
