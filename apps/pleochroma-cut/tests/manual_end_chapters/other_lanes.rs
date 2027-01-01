//! Facts of these chapters that belong to a change of the program.

use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_editor::explore_view::{BaseKind, text::SERVER_FALLBACK_TEXT};

#[test]
fn the_paths_chapter_says_what_an_edit_does_to_a_result() {
    let running = Page::topic("31-design-paths#running-and-stopping");
    assert!(
        running.contains("the cards stay and are marked **Stale: Design Changed**"),
        "{running}"
    );
    assert!(
        !running.contains("Changing the design drops the result."),
        "{running}"
    );
    let further =
        Page::topic("31-design-paths#save-as-variant-keep-as-trial-explore-further-and-dismiss");
    assert!(further.contains(BaseKind::PathBefore.label()), "{further}");
}

#[test]
fn the_manual_names_the_keys_of_the_search_boxes() {
    let readme = Page::topic("README");
    assert!(
        readme.contains(
            "In the help window and in the glossary, Up, Down, Page Up and Page Down move the page or the list, also while the caret is in the search box."
        ),
        "{readme}"
    );
    let code = |name: &str| source(&format!("ui/components/{name}.slint")).code();
    assert!(code("scroll_keys").contains("Key.PageDown"));
    for name in ["help_window", "help_reader", "glossary_dialog"] {
        assert!(!code(name).contains("Key.PageDown"), "{name}");
    }
    for name in ["help_window", "glossary_dialog"] {
        assert!(code(name).contains("ScrollKeys.moves_beside_text"), "{name}");
    }
}

#[test]
fn the_manual_lists_the_card_menu_per_interface() {
    let page = Page::open("docs/manual/31-design-paths.md");
    let table = page.table("Simple and Advanced");
    let row = table
        .iter()
        .find(|row| row.first().is_some_and(|cell| cell == "Card menu"))
        .expect("the table has a row for the card menu");
    assert_eq!(
        row.get(1..),
        Some(
            &[
                "**Explore Further**, **Dismiss**".to_owned(),
                "The same, plus **Save as Variant...** and **Keep as Trial**".to_owned(),
            ][..]
        )
    );
    assert!(!page.flat().contains("is the same in both."), "{}", page.flat());
}

#[test]
fn the_manual_says_that_undo_makes_the_cards_current() {
    let running = Page::topic("31-design-paths#running-and-stopping");
    assert!(
        running.contains("The cards are current again when you undo the change."),
        "{running}"
    );
    assert!(running.contains("shows the kept result at once."), "{running}");
}

#[test]
fn the_fall_back_sentence_is_the_manuals() {
    let text = Page::topic("31-design-paths#scoring-on-a-render-server");
    assert!(
        text.contains(&format!("\"{SERVER_FALLBACK_TEXT}\"")),
        "{text}"
    );
    assert!(!text.contains("did not answer"), "{text}");
    assert_eq!(
        SERVER_FALLBACK_TEXT,
        "Render Server could not score the paths. Scored on this computer."
    );
}
