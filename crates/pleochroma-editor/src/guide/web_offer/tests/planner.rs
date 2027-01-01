//! The Rough Planner lesson on the web: it waits for the library, says screen instead of
//! window, and the desktop-only phrase list matches a Ctrl+ shortcut only whole.

use super::{
    super::{
        DESKTOP_ONLY_PHRASES, WebClass, WebLibrary, is_offered_on_web, web_lesson,
        web_text_problems,
    },
    words,
};
use crate::guide::{Guide, GuideCatalog, GuideCategory, GuideStep, StepField};

#[test]
fn the_rough_planner_lesson_needs_the_library() {
    let lesson = web_lesson("library-rough-planner")
        .expect("the Rough Planner lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(
        lesson.needs_library,
        "the lesson needs the browser's library database"
    );
    assert!(
        !is_offered_on_web("library-rough-planner", WebLibrary::Unavailable),
        "the lesson waits for the library"
    );
    assert!(
        is_offered_on_web("library-rough-planner", WebLibrary::Available),
        "the lesson is offered once the library has opened"
    );
    let catalogue = GuideCatalog::new();
    assert!(
        catalogue
            .web_guide("library-rough-planner", WebLibrary::Unavailable)
            .is_none(),
        "the lesson is not handed out before the library opens"
    );
    assert!(
        catalogue
            .web_guide("library-rough-planner", WebLibrary::Available)
            .is_some(),
        "the lesson is handed out with the library"
    );
}

#[test]
fn the_rough_planner_lesson_says_screen_not_window() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("library-rough-planner", WebLibrary::Available)
        .expect("the Rough Planner lesson is offered with the library");
    let text = words(&guide);
    for gone in ["window", "quit", "launches"] {
        assert!(
            !text.contains(gone),
            "the web Rough Planner lesson still says {gone:?}: {text}"
        );
    }
    let open = &guide.steps[0];
    assert_eq!(open.title, "Open the Rough Planner");
    assert_eq!(
        open.actions,
        ["Choose Library, then Plan Rough... in the menu bar."]
    );
    assert_eq!(
        open.field_control_names(StepField::Action(0)),
        ["Library", "Plan Rough..."]
    );
    assert_eq!(
        open.field_control_names(StepField::Why),
        ["Close"],
        "the browser's planner header draws Close"
    );
}

/// A one-step guide whose only action is `action`.
fn action_guide(action: &str) -> Guide {
    Guide::new("sample", "Sample", "A sample.", GuideCategory::Tiers)
        .step(GuideStep::new("First", "Go.").actions([action]))
}

#[test]
fn a_ctrl_phrase_matches_only_the_whole_shortcut() {
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"Rough Planner"),
        "the browser has the Rough Planner, so it is not desktop-only"
    );
    let whole = action_guide("Click Plan, or press Ctrl+Enter.");
    assert_eq!(web_text_problems(&whole, false), [] as [String; 0]);
    let other = action_guide("Press Ctrl+E to export.");
    assert_eq!(
        web_text_problems(&other, false),
        [r#"sample: an action names "Ctrl+E": "Press Ctrl+E to export.""#]
    );
}
