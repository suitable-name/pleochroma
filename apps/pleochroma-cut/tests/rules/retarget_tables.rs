//! The tables of the Retarget dialog and of Compare to Baseline, in both apps, decide by a
//! typed state and take their colors from the theme.

use pleochroma_cut_test_support::app_source::{app_root, source, sources};
use pleochroma_rules::{SlintTree, SourceText};

const PROPOSAL: &str = "ui/components/retarget_dialog/proposal_table.slint";
const BASELINE: &str = "ui/components/retarget_dialog/baseline_compare.slint";
const WEB_PROPOSAL: &str = "../pleochroma-web/ui/editor/retarget_dialog.slint";
const WEB_BASELINE: &str = "../pleochroma-web/ui/editor/baseline_compare.slint";
const PARTS: &str = "ui/components/retarget_dialog/parts.slint";

/// The lines of `code` (comments blank) on which something is compared with a text.
fn text_comparisons(code: &str) -> Vec<String> {
    code.match_indices("==")
        .filter(|&(at, _)| {
            let rest = code[at + 2..].trim_start();
            rest.starts_with('"') && !rest.starts_with("\"\"")
        })
        .map(|(at, _)| {
            let start = code[..at].rfind('\n').map_or(0, |end| end + 1);
            code[start..].lines().next().unwrap_or_default().trim().to_owned()
        })
        .collect()
}

/// The types of the fields of the struct `name` in `code`.
fn field_types(code: &str, name: &str) -> Vec<String> {
    let head = format!("export struct {name} {{");
    let (_, rest) = code
        .split_once(&head)
        .unwrap_or_else(|| panic!("no struct {name}"));
    let body = rest.split('}').next().unwrap_or_default();
    body.split(',')
        .filter_map(|field| field.split_once(':'))
        .map(|(_, kind)| kind.trim().to_owned())
        .collect()
}

/// The `color` binding of the element whose `text` is `text`.
fn color_of(file: &SourceText, text: &str) -> Option<String> {
    let tree = SlintTree::new(file);
    (0..tree.blocks().len()).find_map(|id| {
        let bindings = tree.bindings(id);
        bindings
            .iter()
            .any(|binding| binding.name == "text" && binding.value == text)
            .then(|| {
                bindings
                    .iter()
                    .find(|binding| binding.name == "color")
                    .map(|binding| binding.value.clone())
            })
            .flatten()
    })
}

/// Whether `text` says that every listed candidate can be used.
fn promises_too_much(text: &str) -> bool {
    let every = text.contains("very option") || text.contains("very candidate");
    (every && text.contains("is valid")) || text.contains("none of them loses the girdle")
}

#[test]
fn the_retarget_texts_promise_no_more_than_the_list_holds() {
    assert!(promises_too_much("Every option it offers is valid."));

    assert_eq!(
        color_of(&source(PARTS), "root.item.verdict").as_deref(),
        Some("RetargetInk.verdict(root.item.valid)")
    );
    let mut files = sources("ui/components/retarget_dialog", "slint");
    files.push(source("ui/components/retarget_dialog.slint"));
    let found: Vec<String> = files
        .iter()
        .flat_map(SourceText::literals)
        .map(|literal| literal.text)
        .filter(|text| promises_too_much(text))
        .collect();
    assert_eq!(found, [] as [String; 0]);
}

#[test]
fn no_retarget_table_compares_a_word() {
    assert_eq!(
        text_comparisons("x: row.risk_label == \"Safe\";"),
        ["x: row.risk_label == \"Safe\";"]
    );
    assert_eq!(text_comparisons("visible: text == \"\";"), [] as [String; 0]);

    for path in [PROPOSAL, BASELINE, WEB_PROPOSAL] {
        let found = text_comparisons(&source(path).code_and_strings());
        assert_eq!(found, [] as [String; 0], "{path}");
    }
    let hints = source(PROPOSAL).literals();
    let hint = hints
        .iter()
        .find(|literal| literal.text.starts_with("Risk: Safe is a margin"))
        .expect("the hint of the column Risk");
    assert!(
        hint.text.contains("shows the relation beside its margin"),
        "{}",
        hint.text
    );
    assert!(!hint.text.contains("Follows marks"), "{}", hint.text);
}

/// The hints of both tables, the manual and the lesson name every status a row can have.
#[test]
fn every_text_about_the_comparison_names_the_five_statuses() {
    let manual =
        std::fs::read_to_string(app_root().join(
            "docs/manual/14-retarget-snapshot-compare-tilt-curves.md",
        ))
        .expect("the chapter is there");
    let manual = pleochroma_rules::flat(&manual);
    let badges = manual
        .split_once("and a status badge:")
        .and_then(|(_, rest)| rest.split_once("**Close** ends"))
        .map(|(badges, _)| badges)
        .expect("the sentence about the badges");
    let mut texts = vec![badges.to_owned()];
    for (path, start) in [
        (BASELINE, "Same, Changed"),
        (WEB_BASELINE, "Same, Changed"),
        (
            "../../crates/pleochroma-editor/src/guide/tutorials/solving/compare.rs",
            "Read the table: one row per tier",
        ),
    ] {
        let text = source(path)
            .literals()
            .into_iter()
            .find(|literal| literal.text.starts_with(start))
            .unwrap_or_else(|| panic!("{path}: no text about the statuses"));
        texts.push(text.text);
    }
    for text in texts {
        for word in ["Same", "Changed", "Moved", "Added", "Removed"] {
            assert!(text.contains(word), "{word}: {text}");
        }
    }
}

#[test]
fn no_row_of_a_table_carries_a_color() {
    for (path, name) in [
        ("ui/types.slint", "RetargetRowItem"),
        ("ui/types.slint", "BaselineDiffItem"),
        (WEB_PROPOSAL, "RetargetRow"),
        (WEB_BASELINE, "DiffRow"),
    ] {
        let types = field_types(&source(path).code(), name);
        assert!(!types.is_empty(), "{name}");
        assert!(!types.iter().any(|kind| kind == "color"), "{name}: {types:?}");
    }
    for path in [
        "../../crates/pleochroma-editor/src/comparison.rs",
        "../../crates/pleochroma-editor/src/retarget/view.rs",
    ] {
        let code = source(path).code();
        assert!(!code.contains("fn rgb("), "{path}");
        assert!(!code.contains("risk_label_and_rgb"), "{path}");
    }
    for (path, text, color) in [
        (PROPOSAL, "row.risk_label", "RetargetInk.risk(row.risk)"),
        (BASELINE, "row.status_label", "RetargetInk.status(row.status)"),
        (WEB_PROPOSAL, "row.risk-label", "RetargetInk.risk(row.risk)"),
        (WEB_BASELINE, "row.status-label", "root.status-ink(row.status)"),
    ] {
        assert_eq!(
            color_of(&source(path), text).as_deref(),
            Some(color),
            "{path}"
        );
    }
}
