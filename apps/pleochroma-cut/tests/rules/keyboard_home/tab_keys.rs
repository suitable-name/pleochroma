//! A key handler that knows Tab knows Backtab too.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{SlintTree, SourceText};

/// The lines of the handlers that know `Key.Tab` and not `Key.Backtab`.
fn tab_without_backtab(tree: &SlintTree) -> Vec<usize> {
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|&(id, block)| {
            let text = tree.text(id);
            block.handler && text.contains("Key.Tab") && !text.contains("Key.Backtab")
        })
        .map(|(_, block)| block.line)
        .collect()
}

#[test]
fn no_key_handler_knows_tab_without_backtab() {
    for source in sources("ui", "slint") {
        let hit = tab_without_backtab(&SlintTree::new(&source));
        assert!(hit.is_empty(), "{}: lines {hit:?}", source.path());
    }
    for (text, hits) in [
        (
            "FocusScope { key-pressed(event) => { if event.text == Key.Tab { return reject; } return accept; } }",
            1,
        ),
        (
            "FocusScope { key-pressed(event) => { if event.text == Key.Tab || event.text == Key.Backtab { return reject; } return accept; } }",
            0,
        ),
        (
            "FocusScope { key-pressed(event) => {\n // Key.Tab\n return accept; } }",
            0,
        ),
        ("FocusScope { key-pressed(event) => { return accept; } }", 0),
    ] {
        let sample = SourceText::new("sample.slint", text).expect("a Slint sample");
        assert_eq!(
            tab_without_backtab(&SlintTree::new(&sample)).len(),
            hits,
            "{text}"
        );
    }
}
