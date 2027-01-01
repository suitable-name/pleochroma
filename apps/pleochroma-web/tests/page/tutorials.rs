//! Lessons and the tutorial list: what a lesson leaves usable, what Simple says about a parked
//! setting in use, and when the list of lessons is built and drawn again. The parked controls
//! themselves are read in `parked`.

use pleochroma_web::{
    AppModel, DesignSettingsModel, GuideModel, LibraryModel, TutorialsModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold, fail_next, hold},
    },
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, open};

fn start(page: &Page, lesson: &str) {
    page.ui()
        .global::<GuideModel>()
        .invoke_start_guide(lesson.into());
    page.settle();
    page.wait_ms(500);
    page.workers().finish_solves();
    assert!(page.ui().global::<GuideModel>().get_open(), "{lesson}");
}

/// Fails when the Render tab is disabled or ignored while a lesson restricts other
/// controls, or when the step completes before the tab is shown.
#[test]
fn the_render_tab_works_while_the_lesson_locks_other_controls() {
    for (from, tab) in [("Solid", 1), ("Diagram", 2)] {
        Browser::new().page(|page| {
            page.click(from);
            start(page, "viewing-live-render");
            let guide = page.ui().global::<GuideModel>();
            let view = || page.ui().global::<AppModel>().get_view_tab();
            assert_eq!(view(), tab);
            assert!(!guide.invoke_allows_file_ops());
            let pickers = page.picker_requests().len();
            page.press("Ctrl+O");
            assert_eq!(page.picker_requests().len(), pickers, "Open is locked");
            page.wait_ms(1000);
            assert_eq!(guide.get_step_index(), 0);
            assert!(!guide.get_step_done(), "{from} is not the Render view");

            page.click("Render");
            assert_eq!(view(), 0);
            page.wait_ms(3000);
            assert_eq!(guide.get_step_index(), 1, "from {from}");
        });
    }
}

/// The passing control: fails when the tabs do not work without a lesson.
#[test]
fn the_view_tabs_work_without_a_lesson() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.click("Diagram");
        assert_eq!(page.ui().global::<AppModel>().get_view_tab(), 2);
        page.click("Render");
        assert_eq!(page.ui().global::<AppModel>().get_view_tab(), 0);
    });
}

/// Fails when a parked setting already in use is neither shown nor said in Simple.
#[test]
fn a_parked_setting_in_use_is_said_in_simple() {
    const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let dialog = page.ui().global::<DesignSettingsModel>();
        dialog.set_open(true);
        page.settle();
        assert_eq!(page.count(NOTE), 0);
        dialog.set_footnotes("cut by hand".into());
        page.settle();
        assert_eq!(page.count(NOTE), 1);
        assert_eq!(page.count("Footnotes (join with \";\")"), 0);
    });
}

fn open_tutorials(page: &Page) {
    page.click("Help");
    page.click("Tutorials...");
    assert!(page.ui().global::<TutorialsModel>().get_browser_open());
}

fn listed(page: &Page) -> Vec<String> {
    page.ui()
        .global::<TutorialsModel>()
        .get_rows()
        .iter()
        .map(|row| row.id.to_string())
        .collect()
}

fn progress(page: &Page) -> String {
    page.ui()
        .global::<TutorialsModel>()
        .get_progress_text()
        .to_string()
}

const LIBRARY_LESSONS: [&str; 4] = [
    "library-import",
    "library-search",
    "library-filters",
    "library-load-design",
];

fn lists_library_lessons(page: &Page) -> usize {
    let ids = listed(page);
    LIBRARY_LESSONS
        .iter()
        .filter(|lesson| ids.iter().any(|id| id == *lesson))
        .count()
}

/// A browser that has finished one lesson and whose next page load leaves the database, and
/// with it the library probe, waiting.
fn browser_with_a_held_probe() -> Browser {
    let mut browser = Browser::new();
    browser.page(|page| {
        page.ui()
            .global::<GuideModel>()
            .invoke_finished("app-command-palette".into());
        page.settle();
    });
    browser.before_next_load(|| hold(Hold::Everything));
    browser
}

/// Fails when an open list keeps the lessons it had before the library
/// appeared, loses its search or its "finished" count, or when the change does not build the
/// offers exactly once.
#[test]
fn an_open_list_is_drawn_again_when_the_library_appears() {
    let mut reference = String::new();
    let mut browser = browser_with_a_held_probe();
    browser.page(|page| {
        open_tutorials(page);
        page.type_text("library");
        assert_eq!(lists_library_lessons(page), 0);
        assert_eq!(page.offer_projections(), 1);
        let before = progress(page);
        assert!(before.starts_with("1 of "), "{before}");

        page.storage().release_all();
        assert_eq!(lists_library_lessons(page), 4);
        assert_eq!(page.offer_projections(), 2);
        assert_eq!(page.ui().global::<TutorialsModel>().get_query(), "library");
        let after = progress(page);
        assert!(after.starts_with("1 of "), "{after}");
        assert_ne!(after, before, "the total counts the library lessons");
        reference = after;
    });
    // A page whose library was there from the start says the same.
    browser.page(|page| {
        open_tutorials(page);
        assert_eq!(progress(page), reference);
    });
}

/// Fails when a library that cannot be opened changes the list.
#[test]
fn a_failed_probe_leaves_the_open_list_alone() {
    let mut browser = browser_with_a_held_probe();
    browser.page(|page| {
        open_tutorials(page);
        let (rows, line) = (listed(page), progress(page));
        loop {
            fail_next(Fault::Open, "the database is blocked");
            if !page.storage().release_one() {
                break;
            }
        }
        assert!(!page.ui().global::<LibraryModel>().get_available());
        assert_eq!(listed(page), rows);
        assert_eq!(progress(page), line);
        assert_eq!(page.offer_projections(), 1);
    });
}

/// Fails when the library's arrival opens or fills a closed tutorial list.
#[test]
fn a_closed_list_stays_closed_and_lists_the_lessons_when_opened() {
    let mut browser = browser_with_a_held_probe();
    browser.page(|page| {
        page.storage().release_all();
        assert!(!page.ui().global::<TutorialsModel>().get_browser_open());
        assert_eq!(listed(page), [] as [String; 0]);
        open_tutorials(page);
        assert_eq!(lists_library_lessons(page), 4);
    });
}

/// Fails when typing or clearing a search builds the offered lessons again.
#[test]
fn searching_the_list_builds_no_lessons() {
    Browser::new().page(|page| {
        // Once at the start, once when the library appeared.
        assert_eq!(page.offer_projections(), 2);
        open_tutorials(page);
        let all = listed(page);
        for query in ["palette", "glossary"] {
            page.type_text(query);
            assert!(listed(page).len() < all.len(), "{query} narrows the list");
            for _ in query.chars() {
                page.press("Backspace");
            }
            assert_eq!(listed(page), all, "{query} cleared");
        }
        assert_eq!(page.offer_projections(), 2);
    });
}
