//! A button with a label is as wide as the label needs, and the header's buttons draw icons.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SlintTree, SourceText, slint_heirs};

/// Whether `value` is only digits, an optional fraction and `px`.
fn is_bare_px(value: &str) -> bool {
    value.strip_suffix("px").is_some_and(|number| {
        let parts: [&str; 2] = number.split_once('.').unwrap_or((number, "0")).into();
        parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    })
}

/// Every button of `heirs` whose width is a bare number, as `path:line: value`.
fn fixed_button_widths(trees: &[(String, SlintTree)], heirs: &BTreeSet<String>) -> Vec<String> {
    let mut found = Vec::new();
    for (path, tree) in trees {
        for (id, block) in tree.blocks().iter().enumerate() {
            if !heirs.contains(&block.kind) {
                continue;
            }
            for binding in tree.bindings(id) {
                let value = binding.value.trim().trim_end_matches(';').trim_end();
                if binding.name == "width" && is_bare_px(value) {
                    found.push(format!("{path}:{}: {value}", binding.line));
                }
            }
        }
    }
    found
}

/// The fixed button widths of `files`, with the heirs of `ActionButton` among them.
fn button_breaches(files: &[SourceText]) -> Vec<String> {
    let all: Vec<SlintTree> = files.iter().map(SlintTree::new).collect();
    let heirs = slint_heirs(&all, "ActionButton");
    let trees: Vec<(String, SlintTree)> = files
        .iter()
        .map(|file| file.path().to_owned())
        .zip(all)
        .collect();
    fixed_button_widths(&trees, &heirs)
}

/// A header button draws its icon and has no branch for a word in its place.
#[test]
fn the_header_buttons_have_no_word_branch() {
    let file = source("ui/components/detail_header_actions.slint");
    assert!(!file.code().contains("word"), "{}", file.path());
    let texts: Vec<String> = file
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect();
    assert!(!texts.iter().any(|text| text == "gcs"), "{texts:?}");
    assert!(
        texts.iter().any(|text| text == "Export Gem Cut Studio File"),
        "{texts:?}"
    );
}

#[test]
fn an_action_button_is_never_narrower_than_its_label() {
    for (body, hits) in [
        ("ActionButton { width: 130px; }", 1),
        ("} component RowButton inherits ActionButton { width: 74px; ", 1),
        (
            "RowButton { width: 80px; } } component RowButton inherits ActionButton { ",
            1,
        ),
        ("ActionButton { width: max(130px, self.natural_width); }", 0),
        ("ActionButton { width: parent.width; }", 0),
        ("ActionButton { horizontal-stretch: 1; }", 0),
        ("Rectangle { width: 130px; }", 0),
        ("ActionButton { icon := Rectangle { width: 12px; } }", 0),
    ] {
        let text = format!("component Sample inherits Rectangle {{ {body} }}");
        let sample = SourceText::new("sample.slint", &text).expect("a Slint sample");
        assert_eq!(button_breaches(&[sample]).len(), hits, "{body}");
    }
    assert_eq!(
        button_breaches(&sources("ui", "slint")),
        Vec::<String>::new()
    );
}
