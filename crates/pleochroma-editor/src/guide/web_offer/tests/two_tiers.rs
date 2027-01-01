//! The browser offers the Two Tiers lesson once reworded: the Angle Sweep dialog's Two Tiers
//! mode is on the page, its palette search finds the sweep, and a message names the pair used.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::{GuideCatalog, Platform};

#[test]
fn the_two_tier_lesson_is_offered_with_the_palette_and_a_message() {
    let lesson = web_lesson("optimizing-sweep-two-tiers")
        .expect("the Two Tiers lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(is_offered_on_web(
        "optimizing-sweep-two-tiers",
        WebLibrary::Unavailable
    ));
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("optimizing-sweep-two-tiers", WebLibrary::Unavailable)
        .expect("the Two Tiers lesson is offered without the library");
    let problems = web_text_problems(&guide, lesson.needs_library);
    assert!(problems.is_empty(), "{problems:#?}");
    let text = words(&guide);
    assert!(
        !text.contains("toast"),
        "the web view still says toast: {text}"
    );
    let sweep = guide
        .steps
        .iter()
        .find(|step| step.title == "Run a two-tier sweep and use a pair")
        .expect("the lesson runs a two-tier sweep and uses a pair");
    assert!(
        sweep.check.starts_with("a message names both tiers"),
        "the check names the browser's message: {:?}",
        sweep.check
    );
    assert_eq!(
        sweep.check,
        "a message names both tiers and their new angles, and the tier table shows them."
    );
    let first = sweep
        .actions
        .first()
        .expect("the sweep step names the menu entry and the palette search");
    assert!(
        first.contains("Ctrl+K and type sweep"),
        "the first action names the palette search: {first:?}"
    );
    let desktop = catalogue
        .guide_for("optimizing-sweep-two-tiers", Platform::Desktop)
        .expect("the Two Tiers lesson exists");
    let desktop_check = &desktop
        .steps
        .iter()
        .find(|step| step.title == "Run a two-tier sweep and use a pair")
        .expect("the desktop lesson runs a two-tier sweep and uses a pair")
        .check;
    assert!(
        desktop_check.starts_with("a toast names both tiers"),
        "the desktop lesson keeps its own wording: {desktop_check:?}"
    );
}
