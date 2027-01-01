//! What chapters 17 and 18 say about the views of the History tab in the two interfaces.

use pleochroma_cut_test_support::markdown::Page;

use super::gated_texts;

#[test]
fn the_history_chapter_marks_the_views_the_simple_interface_lacks() {
    let views = gated_texts(
        "ui/components/editor_inspector/history_tab.slint",
        &["text"],
        &["root.advanced"],
    );
    let order: Vec<usize> = ["Steps", "Trials", "Variants"]
        .iter()
        .map(|name| {
            views
                .iter()
                .position(|view| view == name)
                .unwrap_or_else(|| panic!("no view {name}: {views:?}"))
        })
        .collect();
    assert!(order.is_sorted(), "{views:?}");

    let first = Page::topic("18-history-and-variants#what-you-will-do");
    let places: Vec<usize> = ["**Steps**", "**Trials**", "**Variants**"]
        .iter()
        .map(|name| {
            first
                .find(name)
                .unwrap_or_else(|| panic!("no {name}: {first}"))
        })
        .collect();
    assert!(places.is_sorted(), "{first}");
    assert!(
        first
            .find("Advanced interface")
            .is_some_and(|at| at < places[1]),
        "{first}"
    );

    for topic in ["variants", "trials"] {
        let section = Page::topic(&format!("18-history-and-variants#{topic}"));
        let start: String = section.chars().take(300).collect();
        assert!(start.contains("Advanced interface"), "{topic}: {start}");
    }

    let list = Page::topic("18-history-and-variants#reading-the-list");
    assert!(
        !list.contains("in the Variants view keeps the design as it is now"),
        "{list}"
    );
}

#[test]
fn the_simple_interface_list_describes_the_history_tab_as_it_is() {
    let section = Page::topic("17-preferences-and-accessibility#simple-and-advanced");
    let hidden = "In the History tab, the Trials and Variants views, the save button of a row and \
                  the flag that keeps a trial are hidden.";
    assert!(section.contains(hidden), "{section}");
    assert!(!section.contains("In History and Variants"), "{section}");
    for lead_in in [
        "**Command bar.**",
        "**Design settings panel.**",
        "**Status strip.**",
        "**Library.**",
        "**Menus.**",
        "**Dialogs.**",
    ] {
        assert!(section.contains(lead_in), "{lead_in}: {section}");
    }
}
