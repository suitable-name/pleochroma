//! What the comments of the color editor say about the targets it edits.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SourceText, flat};

/// The comments of `file` as one line of text.
fn comments_of(file: &SourceText) -> String {
    let lines: Vec<String> = file
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&lines.join(" "))
}

#[test]
fn the_color_editors_comments_name_the_targets_it_has() {
    const MODEL: &str = "ui/models/body_color_editor.slint";
    let editor = comments_of(&source("src/gui/editor/render_color.rs").without_test_items(&[]));
    let rows = comments_of(&source("src/gui/editor/render_color/lch.rs").without_test_items(&[]));
    let model = comments_of(&source(MODEL));
    for (path, text) in [
        ("render_color.rs", &editor),
        ("lch.rs", &rows),
        (MODEL, &model),
    ] {
        for gone in ["zone color", "pattern zone"] {
            assert!(!text.contains(gone), "{path} names a {gone}: {text}");
        }
    }

    let (_, from_target) = model
        .split_once("Where \"Apply color\" stores the solve")
        .expect("the model says where Apply stores");
    let (targets, _) = from_target
        .split_once("Only Rust sets it")
        .expect("the model says who sets the target");
    for listed in [
        "0 =",
        "1 =",
        "2 = the view-only color of the picture's color popup",
    ] {
        assert!(targets.contains(listed), "{listed}: {targets}");
    }
    assert!(
        editor.contains("for an isotropic material it edits one single color"),
        "{editor}"
    );
}
