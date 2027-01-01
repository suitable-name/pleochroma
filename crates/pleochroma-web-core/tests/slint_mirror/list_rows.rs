//! A list row that leaves room for the scroll bar has to say where it starts: Slint centers an
//! element that is narrower than its parent, so half of the room ends up on the left and the
//! bar lies over the end of the row.

use super::parser::{Tree, parse};
use crate::common::sources;
use std::path::Path;

/// The elements in the rows of a `ListView` whose width is less than something and that have
/// no `x`.
fn centered_rows(tree: &Tree) -> Vec<String> {
    let kind_above = |id: usize| tree.elements[id].parent.map(|up| (up, &tree.elements[up]));
    let mut centered = Vec::new();
    for (id, element) in tree.elements.iter().enumerate() {
        let in_a_row = kind_above(id)
            .filter(|(_, row)| !row.kind.ends_with("Layout"))
            .and_then(|(row, _)| kind_above(row))
            .is_some_and(|(_, list)| list.kind == "ListView");
        let bound = |name: &str| element.bindings.iter().find(|own| own.name == name);
        let narrower =
            bound("width").is_some_and(|width| width.value.iter().any(|token| token.is("-")));
        if in_a_row && narrower && bound("x").is_none() {
            centered.push(element.kind.clone());
        }
    }
    centered
}

/// Fails when a narrower row without a place passes, or when one that has its place, fills the
/// row or lies in a layout is reported.
#[test]
fn a_centered_list_row_is_found() {
    let list = |row: &str, own: &str| {
        let text = format!(
            "component Rows inherits Rectangle {{ list := ListView {{ for entry in root.rows: {row} {{ Item {{ {own} }} }} }} }}"
        );
        centered_rows(&parse(&text))
    };
    let narrow = "width: parent.width - 14px;";
    assert_eq!(list("Rectangle", narrow), ["Item"]);
    let none: [String; 0] = [];
    assert_eq!(list("Rectangle", &format!("x: 0px; {narrow}")), none);
    assert_eq!(list("Rectangle", "width: parent.width;"), none);
    assert_eq!(list("HorizontalLayout", narrow), none);
}

/// Every list row of the desktop, the browser, the phone and the worker starts at the left
/// edge of its list and stays clear of the scroll bar.
#[test]
fn every_list_row_with_room_for_the_scroll_bar_starts_at_the_left() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (app, at_least) in [
        ("pleochroma-cut", 5),
        ("pleochroma-web", 3),
        ("pleochroma-mobile-android", 0),
        ("pleochroma-worker", 0),
    ] {
        let folder = root.join("../../apps").join(app);
        if !folder.join("ui").is_dir() {
            return;
        }
        let trees: Vec<(String, Tree)> = sources(&folder, "ui", "slint")
            .into_iter()
            .map(|(path, text)| (path, parse(&text)))
            .collect();
        let lists = trees
            .iter()
            .flat_map(|(_, tree)| &tree.elements)
            .filter(|element| element.kind == "ListView")
            .count();
        assert!(lists >= at_least, "{app}: {lists} lists");
        let centered: Vec<String> = trees
            .iter()
            .flat_map(|(path, tree)| {
                centered_rows(tree)
                    .into_iter()
                    .map(move |kind| format!("{path}: {kind}"))
            })
            .collect();
        assert!(centered.is_empty(), "{app}:\n  {}", centered.join("\n  "));
    }
}
