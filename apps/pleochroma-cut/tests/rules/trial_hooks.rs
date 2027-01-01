//! A hook that applied an edit and recorded its own trials tells the edit watch, so "Record
//! Every Change" does not record that edit again. A hook that only keeps a trial says nothing, or
//! the cutter's next edit would be missed.

use pleochroma_cut_test_support::app_source;
use pleochroma_rules::SourceText;

/// Each hook as file, item and whether its body calls `own_edit_recorded`.
const HOOKS: &[(&str, &str, bool)] = &[
    (
        "src/gui/editor/trials/entry.rs",
        "fn record_after_apply(",
        true,
    ),
    ("src/gui/editor/trials/actions.rs", "fn restore(", true),
    (
        "src/gui/editor/callbacks/retarget_actions/apply.rs",
        "fn finish_applied_retarget(",
        true,
    ),
    ("src/gui/editor/explore/apply.rs", "fn apply_selected(", true),
    ("src/gui/editor/explore/apply.rs", "fn keep_as_trial(", false),
    ("src/gui/editor/tune_panel/actions.rs", "fn accept(", false),
];

/// What is wrong with `item` of `source`, whose body should (`says`) or should not call
/// `own_edit_recorded`; `None` when it is right.
fn report(source: &SourceText, item: &str, says: bool) -> Option<String> {
    let Some(body) = crate::settle::body(source, item) else {
        return Some(format!("`{item}` is not found"));
    };
    let calls = body.contains("own_edit_recorded(");
    (calls != says).then(|| {
        if says {
            format!("`{item}` does not call `own_edit_recorded`")
        } else {
            format!("`{item}` calls `own_edit_recorded` and makes no edit")
        }
    })
}

#[test]
fn every_apply_hook_says_that_its_edit_is_recorded() {
    let reports: Vec<String> = HOOKS
        .iter()
        .filter_map(|&(file, item, says)| {
            report(&app_source::source(file), item, says).map(|why| format!("{file}: {why}"))
        })
        .collect();
    assert_eq!(reports, Vec::<String>::new());
}

#[test]
fn a_missing_call_a_needless_call_and_a_missing_item_are_reported() {
    let sample = |text: &str| SourceText::new("sample.rs", text).expect("a source file");
    let silent = sample("fn a() { record_trial(ui); }");
    let telling = sample("fn a() { own_edit_recorded(&state); }");
    assert!(report(&silent, "fn a(", true).is_some());
    assert!(report(&telling, "fn a(", false).is_some());
    assert!(report(&silent, "fn missing(", false).is_some());
    assert_eq!(report(&telling, "fn a(", true), None);
    assert_eq!(report(&silent, "fn a(", false), None);
}
