//! The export dialog's card has one width that fits the smallest window.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SlintTree, SourceText};

/// The pixels `binding` gives the block named or declared `name`, when its value is a number
/// and `px` and nothing else.
fn plain_px(tree: &SlintTree, name: &str, binding: &str) -> Option<f32> {
    let id = tree
        .blocks()
        .iter()
        .position(|block| block.name == name || block.component.as_deref() == Some(name))?;
    let value = tree
        .bindings(id)
        .into_iter()
        .find(|found| found.name == binding)?
        .value;
    value
        .trim()
        .trim_end_matches(';')
        .trim_end()
        .strip_suffix("px")?
        .parse()
        .ok()
}

#[test]
fn the_export_card_fits_the_smallest_window() {
    let window = SlintTree::new(&source("ui/app.slint"));
    let dialog = source("ui/components/export_dialog.slint");
    let smallest = plain_px(&window, "MainWindow", "min-width");
    let card = plain_px(&SlintTree::new(&dialog), "card", "width");
    assert_eq!(smallest, Some(720.0));
    assert_eq!(card, Some(420.0));
    assert!(
        card.zip(smallest)
            .is_some_and(|(card, window)| card + 40.0 <= window)
    );
    for comment in dialog.comments() {
        for phrase in ["full-viewport", "Full viewport", "viewport it opens over"] {
            assert!(
                !comment.text.contains(phrase),
                "line {}: {}",
                comment.line,
                comment.text
            );
        }
    }

    for (text, expected) in [
        ("card := Rectangle { width: 420px; }", Some(420.0)),
        ("card := Rectangle { width: min(420px, 100%); }", None),
        ("panel := Rectangle { width: 420px; }", None),
    ] {
        let sample = SourceText::new("sample.slint", text).expect("a Slint sample");
        assert_eq!(
            plain_px(&SlintTree::new(&sample), "card", "width"),
            expected,
            "{text}"
        );
    }
}
