//! Facts of the screen that one function writes: a second writer brings its own rule, and the
//! screen then says two things.

use pleochroma_cut_test_support::app_source::production_sources;
use pleochroma_rules::SourceText;

/// The one file that writes the state of an Optimize result.
const RESULT_STATE: &str = "src/gui/editor/optimize_panel/result_state.rs";

/// The one file that writes the status line of Optimize.
const RUN_STATUS: &str = "src/gui/editor/optimize_panel/mod.rs";

/// The one file that applies the Preview Backdrop to the window and to the renderer.
const BACKDROP: &str = "src/gui/batch/preview/thumbnail_backdrop.rs";

/// `(call, the one shipped file that may make it)`.
const WRITERS: &[(&str, &str)] = &[
    ("set_optimize_stale(", RESULT_STATE),
    ("set_results_stale(", RESULT_STATE),
    ("set_optimize_can_apply(", RESULT_STATE),
    ("set_optimize_status(", RUN_STATUS),
    ("set_optimize_status_is_problem(", RUN_STATUS),
    ("set_run_state(", RUN_STATUS),
    ("set_thumbnail_backdrop(", BACKDROP),
    ("set_thumbnail_backdrop_index(", BACKDROP),
];

/// Whether `code` calls `call`; a declaration (`fn ` directly before the name) is no call.
fn calls(code: &str, call: &str) -> bool {
    code.match_indices(call)
        .any(|(at, _)| !code[..at].ends_with("fn "))
}

/// The calls of `source` that `writers` gives to another file, its test items left out.
fn breaches_of(writers: &[(&str, &str)], source: &SourceText) -> Vec<String> {
    let code = source.without_test_items(&[]).code();
    writers
        .iter()
        .filter(|(call, file)| source.path() != *file && calls(&code, call))
        .map(|(call, _)| format!("{}: {call}", source.path()))
        .collect()
}

/// The calls of `source` that belong to another file by the table of this rule.
fn breaches(source: &SourceText) -> Vec<String> {
    breaches_of(WRITERS, source)
}

/// Whether `source` writes the stale mark of the Retarget dialog. Other models have a `stale`
/// of their own, so a file counts only when it also names the dialog's model.
fn writes_retarget_mark(source: &SourceText) -> bool {
    let code = source.without_test_items(&[]).code();
    code.contains("RetargetModel") && code.contains(".set_stale(")
}

#[test]
fn only_the_stale_module_writes_the_mark() {
    let found: Vec<String> = production_sources()
        .iter()
        .filter(|source| writes_retarget_mark(source))
        .map(|source| source.path().to_string())
        .collect();
    assert_eq!(found, ["src/gui/editor/stale.rs"]);

    let sample = |model: &str| {
        let text = format!("fn f() {{ ui.global::<{model}>().set_stale(true); }}");
        SourceText::new("x.rs", &text).expect("a source file")
    };
    assert!(writes_retarget_mark(&sample("RetargetModel")));
    assert!(!writes_retarget_mark(&sample("VerdictModel")));
}

#[test]
fn one_place_writes_the_state_of_an_optimize_result() {
    let found: Vec<String> = production_sources().iter().flat_map(breaches).collect();
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn the_preview_backdrop_has_one_writer() {
    let rows: Vec<(&str, &str)> = WRITERS
        .iter()
        .copied()
        .filter(|(_, file)| *file == BACKDROP)
        .collect();
    assert_eq!(rows.len(), 2);
    let found: Vec<String> = production_sources()
        .iter()
        .flat_map(|source| breaches_of(&rows, source))
        .collect();
    assert_eq!(found, Vec::<String>::new());

    let row = [("set_x(", "other.rs")];
    let sample = |text: &str| SourceText::new("x.rs", text).expect("a source file");
    let declaration = sample("pub fn set_x(v: i32) {}");
    assert_eq!(breaches_of(&row, &declaration), Vec::<String>::new());
    let call = sample("fn f() { set_x(1); }");
    assert_eq!(breaches_of(&row, &call).len(), 1);
}

#[test]
fn a_call_elsewhere_counts_and_one_in_a_test_item_does_not() {
    let sample = |path: &str, text: &str| SourceText::new(path, text).expect("a source file");
    let elsewhere = sample("x.rs", "fn f() { model.set_results_stale(true); }");
    assert_eq!(breaches(&elsewhere).len(), 1);
    let test_item = sample(
        "x.rs",
        "#[cfg(test)]\nmod tests { fn f() { model.set_optimize_stale(true); } }",
    );
    assert_eq!(breaches(&test_item), Vec::<String>::new());
    let writer = sample(RESULT_STATE, "fn f() { model.set_optimize_can_apply(true); }");
    assert_eq!(breaches(&writer), Vec::<String>::new());
}
