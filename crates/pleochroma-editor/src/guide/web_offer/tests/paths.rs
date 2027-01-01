//! The Explore Paths lesson on the web: the browser's tier table takes the place of the
//! desktop's Tiers tab, and the lesson runs on the Paths view of the browser's Optimize tab.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::{GuideCatalog, Platform};

/// The Explore Paths lesson is offered on every browser: class D and no library, and its one
/// desktop-only place word reads as the browser's tier table.
#[test]
fn the_paths_lesson_is_offered_with_the_tier_table() {
    let id = "optimizing-explore-paths";
    let lesson = web_lesson(id).expect("the Explore Paths lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(!lesson.needs_library);
    assert!(is_offered_on_web(id, WebLibrary::Unavailable));
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide(id, WebLibrary::Unavailable)
        .expect("the Explore Paths lesson is offered without the library");
    let problems = web_text_problems(&guide, lesson.needs_library);
    assert!(problems.is_empty(), "{problems:#?}");
    let text = words(&guide);
    assert!(
        !text.contains("Tiers tab"),
        "the web Explore Paths lesson still says Tiers tab: {text}"
    );
    assert_eq!(guide.steps.len(), 6);
    let last = guide.steps.last().expect("the lesson has steps");
    assert_eq!(last.title, "Apply it, or leave it");
    assert_eq!(
        last.check,
        "what the path changed in the tier table, for example a new tier."
    );
    let desktop = catalogue
        .guide_for(id, Platform::Desktop)
        .expect("the Explore Paths lesson exists on the desktop");
    let desktop_last = desktop.steps.last().expect("the desktop lesson has steps");
    assert_eq!(
        desktop_last.check, "what the path changed in the Tiers tab, for example a new tier.",
        "the desktop lesson keeps its own wording"
    );
}
