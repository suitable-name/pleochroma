//! Structure facts of the Variants section (`variants_section.slint`) that a long list and the
//! keyboard depend on. They are facts about the source's structure, not about behaviour; the
//! behaviour of the rows behind it is tested in `gui::editor::variants`.

use pleochroma_cut_test_support::app_source::{parts, parts_text};
use pleochroma_rules::{SlintTree, SourceText};

const SECTION: &str = "ui/components/editor_inspector/variants_section.slint";

/// The condition and the call of each key arm of a card.
const ROW_KEYS: [(&str, &str); 5] = [
    (
        "if event.text == Key.Return && root.can_open",
        "root.open_requested();",
    ),
    (
        "if event.text == Key.F2 && root.can_edit",
        "VariantsModel.begin_rename(root.entry.key);",
    ),
    (
        "if event.text == Key.Delete && root.can_edit",
        "VariantsModel.begin_delete(root.entry.key);",
    ),
    ("if event.text == Key.Space", "menu.show();"),
    ("if event.text == Key.Escape", "root.question_cancelled();"),
];

/// One line for each pair that the key handler of `element` does not answer.
fn key_actions(source: &SourceText, element: &str, pairs: &[(&str, &str)]) -> Vec<String> {
    let tree = SlintTree::new(source);
    let blocks = tree.blocks();
    let name = element.replace('_', "-");
    let handler = blocks
        .iter()
        .position(|block| block.name == name && !block.kind.is_empty())
        .and_then(|id| {
            tree.descendants(id).into_iter().find(|&child| {
                blocks[child].parent == Some(id) && blocks[child].name == "key-pressed"
            })
        })
        .and_then(|handler| SourceText::new("handler.slint", tree.text(handler)));
    let Some(handler) = handler else {
        return vec![format!("{element}: no key handler")];
    };
    pairs
        .iter()
        .filter(|(condition, call)| {
            handler
                .block_after(condition)
                .is_none_or(|arm| !arm.contains(call))
        })
        .map(|(condition, call)| format!("{element}: {condition} does not call {call}"))
        .collect()
}

/// The variants are the repeater of a `ListView` (only the cards on
/// screen exist), not a `for` inside the page's layout, which instantiates every card.
#[test]
fn the_variants_are_listed_by_a_virtualised_list_view() {
    let section = parts_text(SECTION);
    let repeater = section
        .find("for item[i] in VariantsModel.rows:")
        .expect("the section lists the rows");
    let before = &section[..repeater];
    let list_view = before
        .rfind("ListView {")
        .expect("a ListView holds the rows");
    assert!(
        !before[list_view..].contains("VerticalLayout"),
        "the repeater sits directly in its ListView"
    );
    assert!(
        !section.contains("in VariantsModel.rows: VariantRowView"),
        "a card is never a direct child of the page's layout again"
    );
}

/// Rename, Note and Delete are reachable with the keyboard: the card
/// takes focus, has keys for them and for the menu, and the menu is the kit's, with its keys.
#[test]
fn every_row_action_has_a_keyboard_route() {
    let section = parts(SECTION);
    let answers: Vec<Vec<String>> = section
        .iter()
        .map(|part| key_actions(part, "row_keys", &ROW_KEYS))
        .collect();
    assert!(answers.iter().any(Vec::is_empty), "{answers:?}");
    let items_of_menus: Vec<usize> = section
        .iter()
        .flat_map(|part| {
            let tree = SlintTree::new(part);
            let blocks = tree.blocks();
            (0..blocks.len())
                .filter(|&id| blocks[id].kind == "KitMenu")
                .map(|menu| {
                    tree.descendants(menu)
                        .into_iter()
                        .filter(|&id| blocks[id].kind == "KitMenuItem")
                        .count()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(items_of_menus, [3], "one menu, the kit's, with three entries");
}

/// An arm that lost its call, or a handler that is gone, is named.
#[test]
fn a_key_without_its_action_is_named() {
    let sample = |arms: &str| {
        let text = format!(
            "component C inherits Rectangle {{ keys := FocusScope {{ key-pressed(event) => {{ {arms} reject }} }} }}"
        );
        SourceText::new("a.slint", &text).expect("a Slint sample")
    };
    let pairs = &ROW_KEYS[..2];
    let whole = "if event.text == Key.Return && root.can_open { root.open_requested(); return accept; } \
                 if event.text == Key.F2 && root.can_edit { VariantsModel.begin_rename(root.entry.key); return accept; }";
    assert_eq!(key_actions(&sample(whole), "keys", pairs), [] as [String; 0]);

    let lost = "if event.text == Key.Return && root.can_open { root.open_requested(); return accept; } \
                // if event.text == Key.F2 && root.can_edit { VariantsModel.begin_rename(root.entry.key); }\n \
                if event.text == Key.F2 && root.can_edit { return accept; }";
    assert_eq!(
        key_actions(&sample(lost), "keys", pairs),
        ["keys: if event.text == Key.F2 && root.can_edit does not call \
          VariantsModel.begin_rename(root.entry.key);"]
    );

    let moved = "if event.text == Key.Return && root.can_open { root.open_requested(); \
                 VariantsModel.begin_rename(root.entry.key); }";
    assert_eq!(key_actions(&sample(moved), "keys", pairs).len(), 1);

    let gone = key_actions(&sample(whole), "other", pairs);
    assert_eq!(gone, ["other: no key handler"]);
}

/// A branch in a comment, a key that only another element answers, another call and a scope
/// without a key handler count for nothing.
#[test]
fn a_commented_branch_or_another_call_is_no_answer() {
    let read = |text: &str| SourceText::new("a.slint", text).expect("a Slint sample");
    let missing = [
        "keys: if event.text == Key.F2 && root.can_edit does not call \
         VariantsModel.begin_rename(root.entry.key);",
    ];
    let pairs = &ROW_KEYS[..2];

    let commented = read(
        "component C inherits Rectangle {\n\
         keys := FocusScope { key-pressed(event) => {\n\
         if event.text == Key.Return && root.can_open { root.open_requested(); }\n\
         // if event.text == Key.F2 && root.can_edit { VariantsModel.begin_rename(root.entry.key); }\n\
         reject } }\n\
         other := FocusScope { key-pressed(event) => {\n\
         if event.text == Key.F2 && root.can_edit { VariantsModel.begin_rename(root.entry.key); }\n\
         reject } }\n\
         }",
    );
    assert_eq!(key_actions(&commented, "keys", pairs), missing);

    let other_call = read(
        "component C inherits Rectangle { keys := FocusScope { key-pressed(event) => { \
         if event.text == Key.Return && root.can_open { root.open_requested(); } \
         if event.text == Key.F2 && root.can_edit { VariantsModel.begin_note(root.entry.key); } \
         reject } } }",
    );
    assert_eq!(key_actions(&other_call, "keys", pairs), missing);

    let silent = read("component C inherits Rectangle { keys := FocusScope { } }");
    assert_eq!(
        key_actions(&silent, "keys", pairs),
        ["keys: no key handler"]
    );
}

/// A long line of the text comparison wraps, so its last token can be
/// read without scrolling sideways.
#[test]
fn a_long_diff_line_wraps() {
    let section = parts_text(SECTION);
    assert!(section.contains("diff_text := Text"));
    assert!(section.contains("wrap: char-wrap;"));
    // The wrapped text's width comes from the row, not from the layout the row's height feeds,
    // which would be a binding loop: the row height reads the text, the text width reads the row.
    assert!(section.contains("width: max(40px, diff_row.width - 119px);"));
    assert!(section.contains("height: max(18px, diff_text.preferred-height + 2px);"));
}
