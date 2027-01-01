//! A module doc that lists the submodules names every one of them.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SourceText, flat, module_doc};

#[test]
fn the_render_jobs_doc_names_every_module() {
    let unnamed = unnamed_modules(&source("src/gui/render_jobs/mod.rs"));
    assert_eq!(unnamed, Vec::<String>::new());
    let text = "//! Holds [`a`].\n\nmod a;\npub(in crate::gui) mod b;\n";
    let sample = SourceText::new("m.rs", text).unwrap_or_else(|| panic!("read sample"));
    assert_eq!(unnamed_modules(&sample), ["b"]);
}

#[test]
fn the_executor_doc_names_both_kinds_of_job() {
    let executor = source("src/gui/render_jobs/execute.rs");
    let doc = flat(&module_doc(executor.text()).unwrap_or_default());
    for entry in [
        "a **still** is rendered and written by `run_export_tapped`",
        "a **tilt video** locks its folder",
    ] {
        assert!(doc.contains(entry), "{doc}");
    }
    let folder = source("src/gui/render_jobs/mod.rs");
    let doc = flat(&module_doc(folder.text()).unwrap_or_default());
    assert!(doc.contains("A still is `run_export_tapped`"), "{doc}");
    let code = executor.code();
    assert!(code.contains("run_export_tapped("), "the executor calls another function");
}

/// The modules a file declares outside its tests and does not name in backticks in its doc.
fn unnamed_modules(source: &SourceText) -> Vec<String> {
    let doc = module_doc(source.text()).unwrap_or_default();
    let code = source.without_test_items(&[]).code();
    code.lines()
        .filter_map(declared_module)
        .filter(|name| !doc.contains(&format!("`{name}`")))
        .map(str::to_owned)
        .collect()
}

/// The name of the `mod name;` line `line`, with or without a visibility.
fn declared_module(line: &str) -> Option<&str> {
    let line = line.trim();
    let line = match line.strip_prefix("pub") {
        Some(rest) => match rest.strip_prefix('(') {
            Some(scope) => scope.split_once(')')?.1.trim_start(),
            None => rest.trim_start(),
        },
        None => line,
    };
    line.strip_prefix("mod ")?.strip_suffix(';').map(str::trim)
}

#[test]
fn the_live_render_doc_names_every_module() {
    let unnamed = unnamed_modules(&source("src/bridge/render_thread/mod.rs"));
    assert_eq!(unnamed, Vec::<String>::new());
}

#[test]
fn the_batch_module_doc_names_every_module() {
    let unnamed = unnamed_modules(&source("src/gui/batch/mod.rs"));
    assert_eq!(unnamed, Vec::<String>::new());
}

#[test]
fn the_module_doc_of_the_queue_tests_is_true() {
    let tests = source("src/gui/render_jobs/ui_tests.rs");
    let doc = flat(&module_doc(tests.text()).unwrap_or_default());
    let sentence = "Only the test of the script facts needs a window, and none needs a graphics card. \
                    Some tests open an in-memory library or a temp folder.";
    assert!(doc.contains(sentence), "{doc}");
    assert!(!doc.contains("a database or a renderer"), "{doc}");
}

#[test]
fn the_loading_module_doc_names_the_reexports_used_by_the_app() {
    let loading = source("src/gui/editor/loading/mod.rs");
    let doc = module_doc(loading.text()).expect("loading has a module doc");
    let live = loading.without_test_items(&[]).code();
    let exports = live
        .split_once("pub(in crate::gui::editor) use pleochroma_editor::loading::{")
        .and_then(|(_, tail)| tail.split_once("};"))
        .map(|(names, _)| names)
        .expect("the shared loading helpers are re-exported");
    let has_export = |name| exports.split(',').map(str::trim).any(|export| export == name);
    for name in [
        "parse_new_design_form",
        "parse_preform_form",
        "design_from_asc_text",
        "material_selection_for_accepted_suggestion",
    ] {
        assert!(has_export(name), "missing re-export {name}");
        assert!(doc.contains(&format!("`{name}`")), "{doc}");
    }
    assert!(has_export("parse_design_material_form") || !doc.contains("material-form"), "{doc}");
    assert!(doc.contains("re-exported here only for tests"), "{doc}");
}

#[test]
fn a_module_is_named_only_in_backticks_of_the_module_doc() {
    let body = "\n\nmod one;\npub mod two;\npub(super) mod three;\n#[cfg(test)]\nmod tests;\n// `three`\n";
    let cases = [
        (format!("//! Holds `one`.{body}"), vec!["two", "three"]),
        (format!("//! Holds one.{body}"), vec!["one", "two", "three"]),
        ("mod one;\n".to_owned(), vec!["one"]),
        ("//! Holds nothing.\n\nmod inline { }\n".to_owned(), Vec::new()),
    ];
    for (text, expected) in cases {
        let sample = SourceText::new("m.rs", &text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(unnamed_modules(&sample), expected, "{text}");
    }
}
