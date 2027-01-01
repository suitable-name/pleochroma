//! What the comments of the Rough Planner's editing callbacks state about their functions.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{doc_block, flat};

#[test]
fn the_metrics_module_says_what_it_holds() {
    let file = source("src/gui/rough_plan/metrics.rs");
    let lines: Vec<&str> = file
        .text()
        .lines()
        .map_while(|line| line.strip_prefix("//!"))
        .collect();
    let doc = flat(&lines.join(" "));
    let doc = doc.trim_start();
    assert!(
        doc.starts_with("Slint types for the planner's palette and preview images"),
        "{doc}"
    );
    assert!(!doc.contains("weight check"), "{doc}");
}

#[test]
fn the_first_sentence_is_about_the_function_it_stands_at() {
    let file = source("src/gui/rough_plan/editing.rs");
    for (item, start) in [
        (
            "pub(super) fn install_base(",
            "Makes `base` the model's base as one undo step",
        ),
        ("fn remove_cut(", "The delete button of a cut row"),
        (
            "fn cut_faces_changed(",
            "The edge or corner menu of a cut row",
        ),
    ] {
        let doc = doc_block(file.text(), item).expect("the function has a doc");
        assert!(doc.starts_with(start), "{item}: {doc}");
    }
}
