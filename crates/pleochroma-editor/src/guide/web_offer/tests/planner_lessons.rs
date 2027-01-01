//! The saved-plans and open-in-editor lessons of the Rough Planner on the web: both wait for the
//! library, the saved-plans lesson describes the browser's download, and the open-in-editor
//! lesson names the library's Open Design button.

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

/// Asserts the row of `id` waits for the library, then returns the web view with it open.
fn offered_with_library(id: &str) -> Guide {
    let lesson = web_lesson(id).expect("the lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(
        lesson.needs_library,
        "the lesson needs the browser's library database"
    );
    assert!(
        !is_offered_on_web(id, WebLibrary::Unavailable),
        "the lesson waits for the library"
    );
    assert!(
        is_offered_on_web(id, WebLibrary::Available),
        "the lesson is offered once the library has opened"
    );
    let catalogue = GuideCatalog::new();
    assert!(
        catalogue.web_guide(id, WebLibrary::Unavailable).is_none(),
        "the lesson is not handed out before the library opens"
    );
    catalogue
        .web_guide(id, WebLibrary::Available)
        .unwrap_or_else(|| panic!("{id} is offered with the library"))
}

#[test]
fn the_saved_plans_lesson_downloads_instead_of_a_save_dialog() {
    let guide = offered_with_library("library-planner-saved-plans");
    let text = words(&guide);
    for gone in ["Save dialog", "database", "this program"] {
        assert!(
            !text.contains(gone),
            "the web saved-plans lesson still says {gone:?}: {text}"
        );
    }
    let open = step(&guide, "Open It Again");
    assert_eq!(
        open.intro,
        "The Saved Plans tab lists the plans saved in this browser."
    );
    let share = step(&guide, "Share a Plan as a File");
    assert_eq!(share.intro, "A saved plan can leave the browser as a file.");
    assert_eq!(
        share.actions,
        [
            "Click the Saved Plans tab, click the ... button on the plan's card and choose Export.",
            "The browser downloads the plan as a file whose name ends in .psrd.",
        ]
    );
    assert!(
        share
            .why
            .contains("in this browser, in another browser or in the desktop program"),
        "{}",
        share.why
    );
}

#[test]
fn the_open_in_editor_lesson_names_open_design() {
    let guide = offered_with_library("library-planner-open-in-editor");
    let text = words(&guide);
    for gone in ["Load Selected", "main window", "remote library"] {
        assert!(
            !text.contains(gone),
            "the web open-in-editor lesson still says {gone:?}: {text}"
        );
    }
    let open = step(&guide, "Open a Stone in the Editor");
    assert_eq!(
        open.check,
        "The editor shows the design, and a message names the stone and the layout it came from."
    );
    assert_eq!(
        open.why,
        "The design opens as Open Design in the library opens it. The stone is the first one of that design in the layout. Open in Editor is dimmed while a plan runs."
    );
    assert_eq!(open.field_control_names(StepField::Why), ["Open Design"]);
    let preform = step(&guide, "Find the Planned Piece");
    assert_eq!(preform.highlight_target, "preform_tab");
    let arrived = step(&guide, "What Arrived");
    assert!(
        arrived
            .actions
            .iter()
            .any(|action| action.contains("Girdle Width")),
        "{:?}",
        arrived.actions
    );
}
