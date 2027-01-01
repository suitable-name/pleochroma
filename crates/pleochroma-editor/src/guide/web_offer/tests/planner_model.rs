//! The model and results lessons of the Rough Planner on the web: both wait for the library,
//! the planner is a screen instead of a window, and the results lesson keeps the desktop's
//! steps and wording.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson},
    words,
};
use crate::guide::{Guide, GuideCatalog, GuideStep};

/// The step titled `title` of `guide`.
fn step<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has no step titled {title:?}"))
}

/// Every text a learner reads in `step`, one per line.
fn step_text(step: &GuideStep) -> String {
    let mut lines = vec![step.title.clone()];
    for field in step.fields() {
        lines.push(step.text(field).to_owned());
    }
    lines.join("\n")
}

#[test]
fn the_model_rough_lesson_says_screen_and_top_of_the_screen() {
    let lesson =
        web_lesson("library-planner-model-rough").expect("the model lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(
        lesson.needs_library,
        "the lesson needs the browser's library database"
    );
    assert!(
        !is_offered_on_web("library-planner-model-rough", WebLibrary::Unavailable),
        "the lesson waits for the library"
    );
    assert!(
        is_offered_on_web("library-planner-model-rough", WebLibrary::Available),
        "the lesson is offered once the library has opened"
    );
    let catalogue = GuideCatalog::new();
    assert!(
        catalogue
            .web_guide("library-planner-model-rough", WebLibrary::Unavailable)
            .is_none(),
        "the lesson is not handed out before the library opens"
    );
    let guide = catalogue
        .web_guide("library-planner-model-rough", WebLibrary::Available)
        .expect("the model lesson is offered with the library");
    let text = words(&guide);
    for gone in ["window", "title bar"] {
        assert!(
            !text.contains(gone),
            "the web model lesson still says {gone:?}: {text}"
        );
    }
    let open = step(&guide, "Open the Planner");
    assert_eq!(
        open.intro,
        "The Rough Planner is a screen of its own, and this lesson works in it."
    );
    assert_eq!(
        open.check,
        "The Rough Planner screen opens with the rough on the left, a 3D view in the middle and the layouts on the right."
    );
    let cut_back = step(&guide, "Take the Cut Back");
    let cut_back_text = step_text(cut_back);
    assert!(
        cut_back_text.contains("at the top of the screen"),
        "{cut_back_text}"
    );
}

#[test]
fn the_planner_results_lesson_is_offered_with_the_library() {
    let lesson =
        web_lesson("library-planner-results").expect("the results lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(
        lesson.needs_library,
        "the lesson needs the browser's library database"
    );
    assert!(
        !is_offered_on_web("library-planner-results", WebLibrary::Unavailable),
        "the lesson waits for the library"
    );
    assert!(
        is_offered_on_web("library-planner-results", WebLibrary::Available),
        "the lesson is offered once the library has opened"
    );
    let catalogue = GuideCatalog::new();
    assert!(
        catalogue
            .web_guide("library-planner-results", WebLibrary::Unavailable)
            .is_none(),
        "the lesson is not handed out before the library opens"
    );
    let desktop = catalogue
        .get("library-planner-results")
        .expect("the results lesson is in the catalogue");
    let guide = catalogue
        .web_guide("library-planner-results", WebLibrary::Available)
        .expect("the results lesson is offered with the library");
    let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Plan a Layout",
            "Pick a Layout",
            "Pick a Design",
            "Open the Cut Plan",
            "Read the Numbers",
            "Find the Designs in the Library",
        ]
    );
    assert_eq!(titles.len(), 6, "the shared first step plus five");
    assert_eq!(
        format!("{guide:?}"),
        format!("{desktop:?}"),
        "the web results lesson differs from the desktop"
    );
}
