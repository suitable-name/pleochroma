//! The browser offers the Edit as Text lesson: the overlay names the browser's File > Save .asc
//! and drops the desktop's panel position, and the palette clause stays as written.

use super::{
    super::{
        DESKTOP_ONLY_PHRASES, WebClass, WebLibrary, is_offered_on_web, web_lesson,
        web_text_problems,
    },
    words,
};
use crate::guide::{GuideCatalog, StepField};

/// A browser lesson that kept the desktop's name of the `.asc` export is found.
#[test]
fn the_desktop_name_of_the_asc_export_is_no_word_of_the_browser() {
    assert!(DESKTOP_ONLY_PHRASES.contains(&"Export Edited .asc"));
    assert!(!DESKTOP_ONLY_PHRASES.contains(&"Export .asc"));
}

#[test]
fn the_edit_as_text_lesson_is_offered_with_the_palette() {
    let lesson =
        web_lesson("solving-raw-text").expect("the Edit as Text lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(is_offered_on_web(
        "solving-raw-text",
        WebLibrary::Unavailable
    ));
    let guide = GuideCatalog::new()
        .web_guide("solving-raw-text", WebLibrary::Unavailable)
        .expect("the Edit as Text lesson is offered without the library");
    assert_eq!(guide.steps.len(), 4);
    let text = words(&guide);
    for gone in ["Export Edited", "top right"] {
        assert!(
            !text.contains(gone),
            "the Edit as Text lesson still says {gone:?}: {text}"
        );
    }
    let edit = &guide.steps[1];
    assert_eq!(edit.title, "Edit the instructions as text");
    assert_eq!(
        edit.intro,
        "While the dialog is open this panel stays visible, so you can keep reading it."
    );
    let first = edit.actions.first().expect("the step names the menu entry");
    assert!(
        first.contains("Edit as Text..."),
        "the step names the menu entry: {first:?}"
    );
    assert_eq!(
        first,
        "Choose Edit > Edit as Text... You can also press Ctrl+K and type text."
    );
    assert_eq!(
        edit.field_control_names(StepField::Action(1)),
        ["File", "Save .asc"]
    );
    assert!(
        edit.actions
            .iter()
            .any(|action| action.contains("the same text File > Save .asc writes")),
        "{:?}",
        edit.actions
    );
    let problems = web_text_problems(&guide, lesson.needs_library);
    assert!(problems.is_empty(), "{problems:#?}");
}
