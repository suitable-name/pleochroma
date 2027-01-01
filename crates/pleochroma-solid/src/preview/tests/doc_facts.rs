//! Doc-facts tests of the preview module: a doc says what the code does and names what
//! exists.

use crate::preview::view::panel_index_or_none;

/// The doc block (`///` lines) right above the first line of `source` that contains `marker`.
fn doc_above(source: &str, marker: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.contains(marker))
        .unwrap_or_else(|| panic!("`{marker}` is not in the source"));
    let mut doc: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map(|line| line.trim_start())
        .take_while(|line| line.starts_with("///") || line.starts_with("#["))
        .collect();
    doc.reverse();
    doc.join("\n")
}

/// The docs of the replan basis say that a chain always solves, also with an empty
/// dirty set, and that the dirty set does not make the solve cheaper.
///
/// Fails when the doc goes back to saying the chained masts are drawn as they are.
#[test]
fn the_replan_basis_docs_say_that_a_chain_always_solves() {
    let source = include_str!("../view.rs");
    let chain = doc_above(source, "Chain {");
    assert!(chain.contains("always solves"), "{chain}");
    let dirty = doc_above(source, "pub fn dirty_tiers");
    assert!(dirty.contains("does not make the solve cheaper"), "{dirty}");
}

/// The doc of `toggle_enlarged_panel` names the function that writes the result back
/// to the UI, and that function exists with the `-1` of the three-panel layout.
///
/// Fails when the doc names a function that was renamed or when the index convention moves.
#[test]
fn the_toggle_doc_names_the_index_writer_that_exists() {
    let doc = doc_above(
        include_str!("../view.rs"),
        "pub const fn toggle_enlarged_panel",
    );
    assert!(doc.contains("[`panel_index_or_none`]"), "{doc}");
    assert_eq!(panel_index_or_none(None), -1);
}

/// The doc of the `tint_preform` field of a plan job says the faces of the rough are
/// always drawn and only colored: it does not promise to hide them or to outline them.
///
/// Fails when the doc promises "hide" or "outline" again (the switch never opens the stone).
#[test]
fn the_tint_preform_doc_promises_no_hiding() {
    let doc = doc_above(include_str!("../request.rs"), "pub tint_preform: bool");
    let doc = doc.to_lowercase();
    assert!(doc.contains("always drawn"), "{doc}");
    assert!(!doc.contains("hide") && !doc.contains("outline"), "{doc}");
}
