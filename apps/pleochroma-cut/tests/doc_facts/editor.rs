//! What the comments of the editor's modules say about its actions.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{Fact, Rel, check_facts, flat};

/// The comments of an app source file as one line of text.
fn comments_of(path: &str) -> String {
    let lines: Vec<String> = source(path)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&lines.join(" "))
}

/// A kept candidate is applied as one step, whatever the number of tiers it changes.
#[test]
fn the_module_doc_of_optimize_names_one_undo_step() {
    let comments = comments_of("src/gui/editor/optimize_solve.rs");
    assert!(comments.contains("as one undo step"), "{comments}");
    for wrong in ["Edit::ModifyTier", "per changed tier"] {
        assert!(!comments.contains(wrong), "{wrong}");
    }
}

/// The module doc of the editor state lists every file of the folder.
#[test]
fn every_file_of_the_editor_state_is_named_in_its_module_doc() {
    let module = source("src/gui/editor/state/mod.rs");
    let declared: BTreeSet<String> = module
        .code()
        .split("mod ")
        .skip(1)
        .filter_map(|rest| rest.split(';').next())
        .filter(|name| *name != "tests")
        .map(str::to_owned)
        .collect();
    let doc_lines: Vec<String> = module
        .comments()
        .into_iter()
        .filter(|comment| comment.doc)
        .map(|comment| comment.text)
        .collect();
    let named: BTreeSet<String> = flat(&doc_lines.join(" "))
        .split("[`")
        .skip(1)
        .filter_map(|rest| rest.split_once("`]"))
        .map(|(name, _)| name)
        .filter(|name| name.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_'))
        .map(str::to_owned)
        .collect();
    check_facts(&[Fact {
        row: "the files of the editor state",
        file: "src/gui/editor/state/mod.rs",
        stated: named.into_iter().collect(),
        rel: Rel::Equal,
        code: declared.into_iter().collect(),
    }]);
}

/// The comments of the editor wiring name what is there and the scale that is used.
#[test]
fn the_editor_module_doc_points_at_the_module_lines() {
    let module = "src/gui/editor/mod.rs";
    let comments = comments_of(module);
    // Not every `mod` line has a comment, so no comment may say that each one does.
    for wrong in ["Module split", "preform Y offset", "at each `mod` line"] {
        assert!(!comments.contains(wrong), "{wrong}");
    }
    let first: Vec<String> = source(module)
        .comments()
        .into_iter()
        .take_while(|comment| comment.doc && !comment.text.is_empty())
        .map(|comment| comment.text)
        .collect();
    let first = flat(&first.join(" "));
    assert!(first.contains("`pleochroma-editor`"), "{first}");

    let naming: Vec<String> = source(module)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .filter(|text| text.contains("setup_tier_cutoff_callback"))
        .collect();
    assert_ne!(naming, [] as [String; 0]);
    for text in &naming {
        assert!(text.contains("setup::"), "{text}");
    }
    let setup = source("src/gui/editor/setup.rs").code();
    assert!(setup.contains("fn setup_tier_cutoff_callback("));

    for path in [
        "src/gui/editor/manipulate/harness_explain.rs",
        "src/gui/editor/manipulate/diagram.rs",
        "src/gui/editor/manipulate/handles.rs",
        "ui/models/manipulate.slint",
    ] {
        let comments = comments_of(path);
        for wrong in [
            "times the scale factor",
            "window's scale factor)",
            "/ scale_factor",
        ] {
            assert!(!comments.contains(wrong), "{path}: {wrong}");
        }
    }
    let explain = comments_of("src/gui/editor/manipulate/harness_explain.rs");
    assert!(!explain.contains("the same checks"), "{explain}");
}

/// The comments of the editor and its state do not claim what the code does not do.
#[test]
fn the_wrong_sentences_are_gone() {
    let comments: Vec<String> = [
        "src/gui/editor/state/history.rs",
        "src/gui/editor/state/core.rs",
        "src/gui/editor/state/mod.rs",
        "src/gui/editor/state/tests/history.rs",
        "src/gui/editor/mod.rs",
        "src/gui/editor/callbacks/mod.rs",
    ]
    .into_iter()
    .map(comments_of)
    .collect();
    for wrong in [
        "`apply_optimize_outcome`/`is_dirty` are the session's own methods",
        "`apply_optimize_outcome`, `is_dirty`, Undo",
        "calls `EditorSession::redo_mapped` directly",
        "are the only functions that touch design and history together",
        "only the session touches design and history together",
        "The coalescing window of every `EditorState` history",
        "`History` is the only thing that mutates `Design`",
        "the only way this group mutates `design`",
        "EditorState::fresh_from_spec",
    ] {
        for text in &comments {
            assert!(!text.contains(wrong), "{wrong}");
        }
    }
}
