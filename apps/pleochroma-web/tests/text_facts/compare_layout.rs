//! The browser comparison uses the session's reasons and the shared presentation controls.

use std::path::Path;
use super::super::files_of;

#[test]
fn both_buttons_take_the_reason_of_the_session() {
    let pane = include_str!("../../ui/editor/optimizer_compare_pane.slint");
    let dialog = include_str!("../../ui/editor/compare_dialog.slint");
    for source in [pane, dialog] {
        let source = source.replace('_', "-");
        assert_eq!(source.matches("CompareModel.keep-problem").count(), 1);
        assert!(!source.contains("does not solve, so there is nothing to keep"));
    }

    let rust = include_str!("../../src/editor/compare/mod.rs");
    assert!(!rust.contains("set_can_keep("));
    assert_eq!(rust.matches("push_keep_problem(").count(), 4);
    assert!(rust.contains("let keep_problem = compare.keep_problem();"));
    assert!(rust.contains("push_keep_problem(&model, keep_problem);"));
}

#[test]
fn the_browser_has_no_wrapped_text_of_its_own() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let mut files = Vec::new();
    files_of(&root, "slint", &mut files);
    assert!(files.len() > 20, "the walk found {} files", files.len());
    let mut shared_wrapping = false;
    for file in files {
        let source = std::fs::read_to_string(&file).expect("a Slint source file reads");
        for removed in [
            "component WrapText", "PatternWrapText",
            "show_split", "show-split", "show_metrics", "show-metrics",
        ] {
            assert_eq!(source.matches(removed).count(), 0, "{}: {removed}", file.display());
        }
        shared_wrapping |= source.contains(
            r#"import { WrapText } from "@pleochroma-kit/components/kit/wrap_text.slint""#,
        );
    }
    assert!(shared_wrapping, "the page imports shared wrapped text");
}
