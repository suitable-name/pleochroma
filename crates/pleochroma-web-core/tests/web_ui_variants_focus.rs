//! Pins that keyboard focus in the browser's Variants list scrolls to the focused card, as in
//! the desktop's (`apps/pleochroma-cut/tests/variants_slint_rules.rs`).
//!
//! The page is wasm32-only, so its Slint files are checked as text here. The tests skip when
//! the web app is not next to this crate.

mod common;

use common::{sources, web_app};

/// `text` with its `//` comments dropped and every run of whitespace folded to one space.
fn code(text: &str) -> String {
    text.lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Tab and Shift+Tab (never a click) make a card report its focus; the list keeps a card on
/// each side of it and the inspector's page scrolls to it.
#[test]
fn a_card_reached_with_tab_scrolls_the_list_and_the_page() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let wanted: [(&str, &[&str]); 3] = [
        (
            "ui/editor/variants_section.slint",
            &[
                "focus-gained(reason) => { if reason == FocusReason.tab-navigation { root.keyboard_focused(); } }",
                "variant_list := ListView {",
                "keyboard_focused => {",
                "variant_list.content-y = min(0px, variant_list.content-y + 96px - top);",
                "variant_list.content-y = max(lowest,",
                "root.reveal_requested(self.absolute-position.y, self.height);",
            ],
        ),
        (
            "ui/editor/inspector_history.slint",
            &["reveal_requested(top, height) => { root.reveal_requested(top, height); }"],
        ),
        (
            "ui/editor/inspector.slint",
            &[
                "page_scroll := ScrollView {",
                "reveal_requested(top, height) => { let on_page = top - page_scroll.absolute-position.y;",
                "page_scroll.content-y = page_scroll.content-y - on_page;",
                "page_scroll.content-y = page_scroll.content-y - (on_page + height - page_scroll.visible-height);",
            ],
        ),
    ];
    for (file, needles) in wanted {
        let text = slint.iter().find(|(path, _)| path == file).map_or_else(
            || panic!("the web app has no {file}"),
            |(_, text)| code(text),
        );
        for needle in needles {
            assert!(text.contains(needle), "{file} lacks {needle:?}");
        }
    }
}
