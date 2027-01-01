//! The design lighting lesson on the web: it waits for the library, saves the lighting in
//! Render Settings opened from the Settings pill, and names no toast.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::{GuideCatalog, StepField};

/// The lesson is class D and waits for the library, since a design's lighting is kept in the
/// library database.
#[test]
fn the_design_lighting_lesson_needs_the_library() {
    let lesson = web_lesson("viewing-design-lighting")
        .expect("the design lighting lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(
        lesson.needs_library,
        "the lighting is kept in the library database"
    );
    assert!(
        !is_offered_on_web("viewing-design-lighting", WebLibrary::Unavailable),
        "the lesson is not offered before the library opens"
    );
    assert!(
        is_offered_on_web("viewing-design-lighting", WebLibrary::Available),
        "the lesson is offered once the library has opened"
    );
}

/// The browser's lesson opens Render Settings from the Settings pill and marks the controls it
/// tells the learner to click; it names no toast, no Ctrl+Alt shortcut and no star.
#[test]
fn the_design_lighting_lesson_names_render_settings_and_no_toast() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("viewing-design-lighting", WebLibrary::Available)
        .expect("the design lighting lesson is offered with the library");
    assert_eq!(
        web_text_problems(&guide, true),
        [] as [String; 0],
        "the web wording names no desktop-only place"
    );
    let save = guide
        .steps
        .iter()
        .find(|step| step.title == "Save it for this design")
        .expect("the lesson saves the lighting for the design");
    assert_eq!(save.highlight_target, "lighting_tab");
    assert_eq!(
        save.actions[0],
        "Click Settings above the Render tab's picture to open Render Settings."
    );
    assert_eq!(
        save.field_control_names(StepField::Action(0)),
        ["Settings", "Render Settings"]
    );
    assert!(
        save.actions
            .iter()
            .any(|action| action == "Click Use This Lighting for This Design."),
        "{:?}",
        save.actions
    );
    assert!(
        save.field_control_names(StepField::Action(2))
            .contains(&"Use This Lighting for This Design"),
        "the action marks [[Use This Lighting for This Design]]: {:?}",
        save.field_control_names(StepField::Action(2))
    );
    let text = words(&guide);
    for gone in ["toast", "Ctrl+Alt+2", "star"] {
        assert!(
            !text.contains(gone),
            "the design lighting lesson still says {gone:?}: {text}"
        );
    }
}
