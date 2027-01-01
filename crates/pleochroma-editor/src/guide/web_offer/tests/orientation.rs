//! The override-orientation Rough Planner lesson on the web: it waits for the library, names
//! neither From Color Zones nor the desktop's main window, and its direction step keeps only
//! the one undo step and the drag on the axis line.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson},
    words,
};
use crate::guide::{Guide, GuideCatalog, GuideStep, StepField};

/// The step titled `title` of `guide`.
fn step<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has no step titled {title:?}"))
}

#[test]
fn the_orientation_planning_lesson_has_no_color_zones_on_the_web() {
    let lesson = web_lesson("planning-override-orientation")
        .expect("the override-orientation lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(
        lesson.needs_library,
        "the lesson needs the browser's library database"
    );
    assert!(
        !is_offered_on_web("planning-override-orientation", WebLibrary::Unavailable),
        "the lesson waits for the library"
    );
    assert!(
        is_offered_on_web("planning-override-orientation", WebLibrary::Available),
        "the lesson is offered once the library has opened"
    );
    let catalogue = GuideCatalog::new();
    assert!(
        catalogue
            .web_guide("planning-override-orientation", WebLibrary::Unavailable)
            .is_none(),
        "the lesson is not handed out before the library opens"
    );
    let guide = catalogue
        .web_guide("planning-override-orientation", WebLibrary::Available)
        .expect("the orientation lesson is offered with the library");
    assert_eq!(guide.steps.len(), 8, "the lesson keeps all eight steps");
    let text = words(&guide);
    for gone in ["Color Zones", "main window"] {
        assert!(
            !text.contains(gone),
            "the web orientation lesson still says {gone:?}: {text}"
        );
    }
    let direction = step(&guide, "Find the direction");
    assert_eq!(
        direction.why,
        "Each way is one undo step, and a drag on the axis line in the 3D view turns the axis too."
    );
    assert_eq!(
        direction.field_control_names(StepField::Why),
        [] as [&str; 0]
    );
    let open = step(&guide, "Open it in the editor");
    assert!(
        open.check.starts_with("The editor shows the design."),
        "{}",
        open.check
    );
    assert!(
        open.check
            .contains("In the Stone tab, Crystal Axis shows Set for This Stone"),
        "{}",
        open.check
    );
}
