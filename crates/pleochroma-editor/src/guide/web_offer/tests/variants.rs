//! The Variants lesson on the web: it waits for the library, and its last step sends the
//! learner to the browser's File > Save Design (.psdd) instead of the desktop's Save As.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::GuideCatalog;

/// The Variants lesson is class D and waits for the library, since variants are kept in the
/// library database. Its words name no Save As, and its last explanation ends with the
/// browser's File > Save Design (.psdd).
#[test]
fn the_variants_lesson_waits_for_the_library_and_names_save_design() {
    let lesson = web_lesson("solving-variants").expect("the Variants lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(
        lesson.needs_library,
        "variants are kept in the library database"
    );
    assert!(
        !is_offered_on_web("solving-variants", WebLibrary::Unavailable),
        "the lesson is not offered before the library opens"
    );
    assert!(
        is_offered_on_web("solving-variants", WebLibrary::Available),
        "the lesson is offered once the library has opened"
    );
    let catalogue = GuideCatalog::new();
    assert!(
        catalogue
            .web_guide("solving-variants", WebLibrary::Unavailable)
            .is_none(),
        "the lesson is not handed out before the library opens"
    );
    let guide = catalogue
        .web_guide("solving-variants", WebLibrary::Available)
        .expect("the Variants lesson is offered with the library");
    let problems = web_text_problems(&guide, lesson.needs_library);
    assert!(problems.is_empty(), "{problems:#?}");
    let text = words(&guide);
    assert!(
        !text.contains("Save As"),
        "the web Variants lesson still names Save As: {text}"
    );
    let tidy = guide.steps.last().expect("the lesson ends with Tidy up");
    assert_eq!(tidy.title, "Tidy up");
    assert!(
        tidy.why.ends_with("File > Save Design (.psdd)."),
        "the last step's explanation names the browser's save menu: {:?}",
        tidy.why
    );
}
