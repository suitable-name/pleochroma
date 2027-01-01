//! Tests of the line diff between the base text and the edited text.

use super::*;
use std::fmt::Write as _;

#[test]
fn a_line_diff_pairs_a_changed_line_as_removed_then_added() {
    let diff = diff_lines("a\nb\nc\n", "a\nx\nc\n");
    assert_eq!((diff.added, diff.removed, diff.same), (1, 1, 2));
    let kinds: Vec<DiffKind> = diff.rows.iter().map(|row| row.kind).collect();
    assert_eq!(
        kinds,
        [
            DiffKind::Same,
            DiffKind::Removed,
            DiffKind::Added,
            DiffKind::Same
        ]
    );
    assert_eq!(diff.rows[1].old_line, Some(2));
    assert_eq!(diff.rows[1].new_line, None);
    assert_eq!(diff.rows[2].old_line, None);
    assert_eq!(diff.rows[2].new_line, Some(2));
    assert_eq!(
        diff.summary(),
        "1 line added, 1 line removed, 2 lines unchanged."
    );
}

#[test]
fn a_line_diff_finds_an_insertion_and_numbers_both_sides() {
    let diff = diff_lines("a\nc\n", "a\nb\nc\n");
    assert_eq!((diff.added, diff.removed, diff.same), (1, 0, 2));
    let added = &diff.rows[1];
    assert_eq!(added.kind, DiffKind::Added);
    assert_eq!(added.new_line, Some(2));
    let last = &diff.rows[2];
    assert_eq!((last.old_line, last.new_line), (Some(2), Some(3)));
}

#[test]
fn identical_texts_say_so() {
    let diff = diff_lines("a\nb\n", "a\nb\n");
    assert!(diff.is_identical());
    assert_eq!(diff.summary(), "The two texts are identical.");
    let empty = diff_lines("", "");
    assert!(empty.is_identical() && empty.rows.is_empty());
    assert_eq!(empty.collapsed(2), Vec::<DiffRow>::new());
}

#[test]
fn a_line_diff_matches_a_shuffled_block_by_longest_common_subsequence() {
    let diff = diff_lines("a\nb\nc\nd\n", "b\nc\nd\na\n");
    assert_eq!((diff.added, diff.removed, diff.same), (1, 1, 3));
}

#[test]
fn collapsing_folds_unchanged_runs_far_from_a_change() {
    let lines: Vec<String> = (1..=20).map(|n| format!("l{n}")).collect();
    let old = lines.join("\n") + "\n";
    let new = old.replace("l10\n", "X\n");
    let diff = diff_lines(&old, &new);
    assert_eq!((diff.added, diff.removed, diff.same), (1, 1, 19));
    let rows = diff.collapsed(2);
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[0].kind, DiffKind::Skipped);
    assert_eq!(rows[0].text, "7 unchanged lines");
    assert_eq!(rows[7].kind, DiffKind::Skipped);
    assert_eq!(rows[7].text, "8 unchanged lines");
    assert_eq!(rows[3].text, "l10");
    assert_eq!(rows[4].text, "X");
}

#[test]
fn collapsing_with_the_largest_context_folds_nothing() {
    let lines: Vec<String> = (1..=20).map(|n| format!("l{n}")).collect();
    let old = lines.join("\n") + "\n";
    let new = old.replace("l10\n", "X\n");
    let diff = diff_lines(&old, &new);
    assert_eq!(diff.collapsed(usize::MAX), diff.rows);
}

#[test]
fn a_diff_over_the_cell_cap_is_one_removed_and_one_added_block() {
    let mut old = String::new();
    let mut new = String::new();
    for n in 0..2000 {
        writeln!(old, "old {n}").expect("writing to a String cannot fail");
        writeln!(new, "new {n}").expect("writing to a String cannot fail");
    }
    let diff = diff_lines(&old, &new);
    assert_eq!((diff.added, diff.removed, diff.same), (2000, 2000, 0));
    assert_eq!(diff.rows.len(), 4000);
    assert!(
        diff.rows[..2000]
            .iter()
            .all(|row| row.kind == DiffKind::Removed),
        "the old lines come first as one removed block"
    );
    assert!(
        diff.rows[2000..]
            .iter()
            .all(|row| row.kind == DiffKind::Added),
        "then the new lines as one added block"
    );
    assert_eq!(
        (diff.rows[0].text.as_str(), diff.rows[2000].text.as_str()),
        ("old 0", "new 0")
    );
    assert_eq!(diff.rows[3999].text, "new 1999");
}
