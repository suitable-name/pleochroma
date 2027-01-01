//! The field contract of the UI notes names what exists.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_rules::words_with_prefix;

/// The components a Slint file exports.
fn exported_components(path: &str) -> Vec<String> {
    let code = app_source::source(path).code();
    code.lines()
        .filter_map(|line| line.strip_prefix("export component "))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_readme_names_the_three_kinds_of_field() {
    let section = Page::open("ui/README.md").section("Fields and controls that edit a value");
    let named: BTreeSet<String> = ["Typed", "Follow"]
        .iter()
        .flat_map(|prefix| words_with_prefix(&section, prefix))
        .filter(|word| word != "TypedDrafts")
        .collect();
    let declared: BTreeSet<String> = [
        "ui/components/typed_field.slint",
        "ui/components/follow_controls.slint",
    ]
    .iter()
    .flat_map(|path| exported_components(path))
    .collect();
    let expected = [
        "FollowCheck",
        "FollowCombo",
        "FollowField",
        "FollowSpin",
        "TypedField",
        "TypedText",
    ];
    assert!(named.iter().eq(expected), "{named:?}");
    assert!(declared.iter().eq(expected), "{declared:?}");
    for text in ["settle_typed", "ends at the first keystroke", "typed_field.slint"] {
        assert!(section.contains(text), "the section does not say {text:?}");
    }
}
