//! The User Guide dialog raises `help_opened` when it opens, by the menu or by the lesson's
//! Next, and at no other time.

use pleochroma_web::{
    GuideModel, UserGuideModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::designs::{center_points, open};

fn opened() -> Vec<String> {
    vec!["help_opened".to_owned()]
}

fn step(page: &Page) -> i32 {
    page.ui().global::<GuideModel>().get_step_index()
}

fn guide_shown(page: &Page) -> bool {
    page.ui().global::<UserGuideModel>().get_open()
}

/// The User Guide lesson at the step that waits for the dialog.
fn at_open_step(page: &Page) {
    open(page, &center_points(41.0));
    page.ui()
        .global::<GuideModel>()
        .invoke_start_guide("app-help-viewer".into());
    page.settle();
    page.click("Next");
    assert_eq!(step(page), 1);
    assert_eq!(page.lesson_events(), [] as [String; 0]);
    assert!(!guide_shown(page));
}

fn open_from_menu(page: &Page) {
    page.click("Help");
    page.click("User Guide");
}

/// Fails when the menu opens the dialog without the event, when an already open
/// dialog or a closing one raises it, or when a later opening does not.
#[test]
fn the_menu_opening_raises_help_opened() {
    Browser::new().page(|page| {
        at_open_step(page);
        open_from_menu(page);
        assert!(guide_shown(page));
        assert_eq!(page.lesson_events(), opened());
        assert!(page.ui().global::<GuideModel>().get_step_done());
        page.wait_ms(3000);
        assert_eq!(step(page), 2, "one advancement");
        assert_eq!(page.lesson_events(), [] as [String; 0]);

        page.ui().global::<UserGuideModel>().set_open(true);
        page.settle();
        assert_eq!(page.lesson_events(), [] as [String; 0], "already open");
        page.press("Escape");
        assert!(!guide_shown(page));
        assert_eq!(page.lesson_events(), [] as [String; 0], "closing");

        open_from_menu(page);
        assert_eq!(page.lesson_events(), opened());
    });
}

/// Fails when the lesson's Next no longer opens the dialog, or opens it without the
/// event.
#[test]
fn the_lessons_next_raises_help_opened() {
    Browser::new().page(|page| {
        at_open_step(page);
        page.click("Next");
        assert!(guide_shown(page));
        assert_eq!(page.lesson_events(), opened());
        assert!(page.ui().global::<GuideModel>().get_step_done());
        page.wait_ms(3000);
        assert_eq!(step(page), 2);
    });
}

/// Fails when a menu closed without a choice, or a recipe that cannot run, counts
/// as an opening.
#[test]
fn nothing_but_an_opening_counts() {
    Browser::new().page(|page| {
        at_open_step(page);
        page.click("Help");
        page.press("Escape");
        page.ui().global::<GuideModel>().invoke_perform(99);
        page.wait_ms(1000);
        assert!(!guide_shown(page));
        assert!(page.ui().global::<GuideModel>().get_perform_failed());
        assert_eq!(page.lesson_events(), [] as [String; 0]);
        assert_eq!(step(page), 1);
    });
}
