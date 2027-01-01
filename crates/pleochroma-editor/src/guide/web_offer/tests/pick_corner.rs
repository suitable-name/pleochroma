//! The browser offers the Meets: Pick the Corner lesson: the overlay words the Meets list
//! and the Tier tab the browser has, and the lesson keeps its four steps.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson},
    words,
};
use crate::guide::{GuideCatalog, StepField};

#[test]
fn the_pick_corner_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("tiers-meets-pick-corner")
        .expect("the pick corner lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(is_offered_on_web(
        "tiers-meets-pick-corner",
        WebLibrary::Unavailable
    ));
    let guide = GuideCatalog::new()
        .web_guide("tiers-meets-pick-corner", WebLibrary::Unavailable)
        .expect("the pick corner lesson is offered without the library");
    assert_eq!(guide.steps.len(), 4);
    let leave = &guide.steps[0];
    assert_eq!(leave.title, "Leave the table to the solver");
    assert_eq!(
        leave.actions,
        [
            "Click the Table row.",
            "Set Meets to Unspecified Vertex, then click Save Tier.",
        ]
    );
    assert_eq!(
        leave.field_control_names(StepField::Action(1)),
        ["Save Tier"]
    );
    assert_eq!(
        leave.check,
        "the Table row's MEETS column reads meet, and the Tier tab shows a Meet Point row."
    );
    assert_eq!(leave.field_control_names(StepField::Check), ["Tier"]);
    let text = words(&guide);
    for gone in [
        "Tiers tab",
        "(Vertex segment)",
        "applies at once",
        "detail line",
    ] {
        assert!(
            !text.contains(gone),
            "the pick corner lesson still says {gone:?}: {text}"
        );
    }
}
