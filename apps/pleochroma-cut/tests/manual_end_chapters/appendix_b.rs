//! Facts of the hand-written text of appendix B, the keyboard shortcuts.

use pleochroma_cut_test_support::{
    app_source::{read, source},
    markdown::Page,
};
use pleochroma_rules::{SlintTree, flat};

use super::bound;

/// The sentence of appendix B names the menus that the menu bar of the window draws.
#[test]
fn appendix_b_names_the_menus_of_the_menu_bar() {
    let tree = SlintTree::new(&source("ui/app.slint"));
    let is_menu = |id: usize| tree.blocks()[id].kind == "Menu";
    let menus: Vec<String> = (0..tree.blocks().len())
        .filter(|&id| is_menu(id) && !tree.ancestors(id).into_iter().any(is_menu))
        .map(|id| bound(&tree, id, "title"))
        .collect();

    let page = Page::topic("appendix-b-keyboard-shortcuts");
    let (_, rest) = page
        .split_once("The menu bar has the menus ")
        .unwrap_or_else(|| panic!("no sentence on the menu bar: {page}"));
    let sentence = rest.split_once('.').map_or(rest, |(sentence, _)| sentence);
    let named: Vec<&str> = sentence.split("**").skip(1).step_by(2).collect();

    let expected = ["File", "Edit", "View", "Library", "Help"];
    assert_eq!(menus, expected);
    assert_eq!(named, expected);
}

/// The remark about the digits with Ctrl stands where the plain digits are described.
#[test]
fn the_plain_digit_section_says_what_ctrl_adds() {
    let page = Page::topic("appendix-b-keyboard-shortcuts");
    for gone in ["Tab switching", "the case described next"] {
        assert!(!page.contains(gone), "{gone}: {page}");
    }
    let section =
        Page::topic("appendix-b-keyboard-shortcuts#plain-1--2--3--4--5--picture-view-modes");
    assert!(
        section.contains(
            "Ctrl+1, Ctrl+2 and Ctrl+3 open Design, Cutting Instructions and Files & Downloads"
        ),
        "{section}"
    );
}

/// The hand-written text says library, tier table and picture.
#[test]
fn appendix_b_uses_the_names_of_the_window() {
    let text = read("docs/manual/appendix-b-keyboard-shortcuts.md");
    let pieces: Vec<&str> = text.split(":BEGIN -->").collect();
    assert_eq!(pieces.len(), 6, "five generated blocks");
    let written: String = pieces
        .iter()
        .enumerate()
        .map(|(at, &piece)| {
            if at == 0 {
                piece
            } else {
                piece.split_once(":END -->").map_or_else(
                    || panic!("a block has no end: {piece}"),
                    |(_, after)| after,
                )
            }
        })
        .collect();
    let written = flat(&written);

    for gone in [
        "tier list",
        "tier-list",
        "Tier List",
        "viewport",
        "The catalog list",
    ] {
        assert!(!written.contains(gone), "appendix B says {gone:?}");
    }
    for said in [
        "The library list",
        "are in the table under \"The Picture\".",
    ] {
        assert!(written.contains(said), "{said}: {written}");
    }
}
