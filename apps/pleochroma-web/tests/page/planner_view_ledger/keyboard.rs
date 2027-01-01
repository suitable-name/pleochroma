//! The planner's cards, menus and bottom bar keep the keyboard alive and their controls in
//! reach.

use std::{cell::RefCell, rc::Rc};

use pleochroma_web::harness::{Browser, Page};
use slint::{Model, ModelRc, VecModel};

use super::beside_the_rough;
use crate::{
    planner_hand_off::{planned, planned_with_axis},
    planner_ledger::open_step,
    planner_setup::{planner, press_control, press_plan, save_as},
};

/// Presses Tab until the focused element's label starts with `label`.
fn tab_to(page: &Page, label: &str) {
    for _ in 0..60 {
        page.press("Tab");
        if page
            .focused_label()
            .is_some_and(|held| held.starts_with(label))
        {
            return;
        }
    }
    panic!("no Tab stop is labelled {label:?}");
}

/// Ctrl+O from the Layouts tab shows the Saved Plans tab, so something has the keyboard.
fn assert_shortcuts_work(page: &Page, row: &str) {
    planner(page).set_results_tab(0);
    page.settle();
    page.press("Ctrl+O");
    page.settle();
    assert_eq!(planner(page).get_results_tab(), 1, "{row}");
}

#[test]
fn the_star_and_the_lock_can_be_pressed_twice_with_the_keyboard() {
    Browser::new().page(|page| {
        planned_with_axis(page);
        tab_to(page, "Star Layout 1");
        for kept in [1, 0] {
            page.press("Space");
            page.settle();
            assert_eq!(planner(page).get_keep_count(), kept);
        }

        press_control(page, "Stones and the Crystal Axis");
        page.settle();
        tab_to(page, "Lock");
        for (locked, label) in [(true, "Unlock"), (false, "Lock")] {
            page.press("Space");
            page.settle();
            let stone = planner(page).get_stone_rows().row_data(0);
            assert_eq!(stone.map(|row| row.locked), Some(locked));
            assert_eq!(page.focused_label().as_deref(), Some(label));
        }
        page.press("Ctrl+O");
        page.settle();
        assert_eq!(planner(page).get_results_tab(), 1);
    });
}

/// The three menus of the planner, as `(tab, button, entry to choose)`.
const MENUS: [(i32, &str, &str); 3] = [
    (0, "Find the Axis", "Align to Face"),
    (1, "Menu of Kept", "Export"),
    (
        0,
        "Menu of Planner test 1",
        "Exclude from Planner: Planner test 1",
    ),
];

/// How a menu is closed.
#[derive(Clone, Copy, Debug)]
enum Close {
    Beside,
    Escape,
    Choice,
}

#[test]
fn the_keyboard_is_back_however_a_planner_menu_closes() {
    Browser::new().page(|page| {
        planned_with_axis(page);
        let _ = save_as(page, "Kept");
        open_step(page, "Crystal Axis");
        // The choices come last: one of them leaves the design out of the planner.
        for way in [Close::Beside, Close::Escape, Close::Choice] {
            for (tab, button, entry) in MENUS {
                let row = format!("{button}: {way:?}");
                planner(page).set_results_tab(tab);
                page.settle();
                // "Align to Face" shows the rough, and the design rows belong to a selected
                // layout.
                if planner(page).get_selected_result() < 0 {
                    planner(page).invoke_select_result(0);
                    page.settle();
                }
                press_control(page, button);
                page.settle();
                assert!(page.has(entry), "{row}: the menu is open");
                match way {
                    Close::Beside => page.click_at(beside_the_rough(page)),
                    Close::Escape => page.press("Escape"),
                    Close::Choice => page.click(entry),
                }
                page.settle();
                assert!(!page.has(entry), "{row}: the menu is closed");
                if matches!(way, Close::Choice) && entry == "Align to Face" {
                    assert_ne!(planner(page).get_axis_pick(), 0, "{row}");
                    page.press("Escape");
                    page.settle();
                    assert_eq!(planner(page).get_axis_pick(), 0, "{row}");
                } else {
                    assert_shortcuts_work(page, &row);
                }
            }
        }
    });
}

#[test]
fn the_arrow_keys_walk_through_a_planner_menu() {
    Browser::new().page(|page| {
        planned(page);
        let _ = save_as(page, "Kept");
        press_plan(page);
        assert!(planner(page).get_running(), "Open is off while it runs");
        page.click_control("Saved Plans");
        press_control(page, "Menu of Kept");
        assert_eq!(page.focused_label().as_deref(), Some("Rename"));
        for (key, held) in [
            ("Down", "Export"),
            ("Down", "Delete"),
            ("End", "Delete"),
            ("Home", "Rename"),
            ("Up", "Delete"),
            ("Home", "Rename"),
        ] {
            page.press(key);
            assert_eq!(page.focused_label().as_deref(), Some(held), "{key}");
        }
        page.press("Return");
        page.settle();
        assert!(page.has("New Name of Kept"));
        page.press("Escape");
        page.settle();

        press_control(page, "Menu of Kept");
        page.press("Escape");
        page.settle();
        assert!(!page.has("Export"));
        assert!(planner(page).get_running());
    });
}

#[test]
fn the_layer_switches_of_the_browser_stay_in_the_bar() {
    Browser::new().page(|page| {
        planned(page);
        let results = planner(page).get_results();
        let mut first = results.row_data(0).expect("a layout");
        let design = first.groups.row_data(0).expect("a design");
        let groups: Vec<_> = (1..=12)
            .map(|number| {
                let mut group = design.clone();
                group.name = format!("Portuguese Round Brilliant {number}").into();
                group.short_name = "".into();
                group
            })
            .collect();
        first.groups = ModelRc::new(VecModel::from(groups));
        results.set_row_data(0, first);
        let picked = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&picked);
        planner(page).on_legend_picked(move |group| sink.borrow_mut().push(group));

        for (width, height) in [(1700, 900), (1300, 800)] {
            page.resize(width, height);
            let (x, y, wide, high) = page.rect_of_id("FitView::bottom_bar");
            let stones = page
                .rects_of("Stones")
                .into_iter()
                .find(|rect| rect.1 >= y && rect.1 < y + high)
                .expect("the Stones switch");
            assert!(
                stones.0 + stones.2 <= x + wide,
                "{width}: {stones:?} beyond the bar"
            );
            let before = planner(page).get_show_stones();
            page.click_at((stones.0 + stones.2 / 2.0, stones.1 + stones.3 / 2.0));
            assert_ne!(planner(page).get_show_stones(), before, "{width}");
        }

        let more = page
            .labels()
            .into_iter()
            .find(|label| label.starts_with('+') && label.ends_with("More Designs"))
            .expect("the button for the other designs");
        page.click_control(&more);
        page.settle();
        // The design cards carry the same names as the menu's entries, so the menu is walked
        // by key: it rests on its first entry, and End goes to the last one.
        for (key, number) in [(None, 1), (Some("Down"), 2), (Some("End"), 12)] {
            if let Some(key) = key {
                page.press(key);
            }
            let entry = format!("1 \u{00D7} Portuguese Round Brilliant {number}");
            assert_eq!(page.focused_label(), Some(entry));
        }
        page.press("Return");
        page.settle();
        assert_eq!(*picked.borrow(), [11]);
    });
}
