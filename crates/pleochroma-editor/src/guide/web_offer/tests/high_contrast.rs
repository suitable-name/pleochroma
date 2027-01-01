//! The High Contrast lesson on the web: offered on every browser, worded for the browser's
//! Preferences dialog and the saved choice.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::{
    Goal, Guide, GuideCatalog, GuideStep, Platform,
    viewing_events::{HIGH_CONTRAST_CHANGED, PREFERENCES_CLOSED},
};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has the step {title:?}"))
}

/// The browser has the High Contrast switch in its Preferences dialog (Edit > Preferences...,
/// Ctrl+,; Appearance > High Contrast), so the lesson is offered on every browser. It names the
/// page instead of the desktop's Compare and Rough Planner windows, says the choice is kept in
/// this browser, and keeps the switch step's goal that waits for the switch and the close of
/// Preferences.
#[test]
fn the_high_contrast_lesson_is_offered_on_every_browser() {
    let lesson =
        web_lesson("prefs-high-contrast").expect("the high contrast lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("prefs-high-contrast", library),
            "the high contrast lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("prefs-high-contrast", library)
            .expect("the high contrast lesson is offered on every browser");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            ["What High Contrast changes", "Switch it on", "Done"]
        );
        let problems = web_text_problems(&guide, lesson.needs_library);
        assert!(problems.is_empty(), "{problems:#?}");
        let text = words(&guide);
        for gone in ["Rough Planner", "Compare", "start the program"] {
            assert!(
                !text.contains(gone),
                "the high contrast lesson still says {gone:?}: {text}"
            );
        }
        for wanted in [
            "It takes effect at once, everywhere on the page.",
            "The choice is saved at once in this browser and comes back the next time you open the page.",
            "Choose Edit, then Preferences... (Ctrl+,).",
            "In Appearance, switch High Contrast on.",
            "Switch it off again if you only wanted to look, then click Done.",
            "The colors of the window change as you flip the switch.",
            "You can change it again in the same place at any time.",
        ] {
            assert!(
                text.contains(wanted),
                "the high contrast lesson lacks {wanted:?}: {text}"
            );
        }
        let switch = step_titled(&guide, "Switch it on");
        assert!(
            matches!(
                &switch.goal,
                Goal::All(goals)
                    if goals.len() == 2
                        && matches!(&goals[0], Goal::Event(name) if name == HIGH_CONTRAST_CHANGED)
                        && matches!(&goals[1], Goal::Event(name) if name == PREFERENCES_CLOSED)
            ),
            "{:?}",
            switch.goal
        );
        assert!(
            switch.perform.is_none(),
            "switching High Contrast in Preferences has no Do It For Me"
        );
    }
    let desktop = catalogue
        .guide_for("prefs-high-contrast", Platform::Desktop)
        .expect("the desktop lesson exists");
    let desktop_text = words(&desktop);
    assert!(
        desktop_text.contains("Compare and Rough Planner windows"),
        "the desktop lesson keeps its own wording: {desktop_text}"
    );
}
