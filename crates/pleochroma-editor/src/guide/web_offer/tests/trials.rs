//! The Keep Trials lesson on the web: the browser has the figures card with Keep as Trial, the
//! Trials view and the Baseline, and the trials work without the library.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::GuideCatalog;

/// The Keep Trials lesson is offered on every browser: class D and no library. Its words say
/// message where the desktop says toast, Save as Variant keeps a trial's design as a variant
/// instead of in the library, and the web text names no desktop-only place.
#[test]
fn the_trials_lesson_runs_on_the_web_with_messages() {
    let id = "solving-trials";
    let lesson = web_lesson(id).expect("the Keep Trials lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(!lesson.needs_library);
    assert!(is_offered_on_web(id, WebLibrary::Unavailable));
    let catalogue = GuideCatalog::new();
    assert!(catalogue.is_offered_on_web(id, WebLibrary::Unavailable));
    let web = catalogue
        .web_guide(id, WebLibrary::Unavailable)
        .expect("the Keep Trials lesson is offered without the library");
    let problems = web_text_problems(&web, lesson.needs_library);
    assert!(problems.is_empty(), "{problems:#?}");
    let text = words(&web);
    for gone in ["toast", "tier list", "library"] {
        assert!(
            !text.contains(gone),
            "the web Keep Trials lesson still says {gone:?}: {text}"
        );
    }
    assert_eq!(web.steps.len(), 7);
    let keep = &web.steps[0];
    assert_eq!(keep.title, "Keep a trial");
    assert_eq!(keep.check, "a message says Kept as Trial 1.");
    assert_eq!(keep.highlight_target, "keep_trial_button");
    let targets: Vec<&str> = web
        .steps
        .iter()
        .map(|step| step.highlight_target.as_str())
        .collect();
    assert_eq!(
        targets,
        [
            "keep_trial_button",
            "tier_table",
            "keep_trial_button",
            "history_tab",
            "history_tab",
            "history_tab",
            ""
        ]
    );
    assert_eq!(
        web.steps[2].check, "a message says Kept as Trial 2.",
        "the second trial step names its message"
    );
    assert!(
        web.steps[4]
            .check
            .starts_with("a message says Restored Trial 1, and Crown Main reads 34.50 again"),
        "{:?}",
        web.steps[4].check
    );
    let baseline = &web.steps[5];
    assert_eq!(
        baseline.check,
        "a message says Baseline set: Trial 2, and the VS BASELINE card now reads against it."
    );
    assert!(
        baseline.why.contains(
            "Save as Variant... keeps a trial's design as a variant, and Delete removes a trial."
        ),
        "{:?}",
        baseline.why
    );
    let desktop = catalogue
        .get(id)
        .expect("the Keep Trials lesson is in the catalogue");
    let desktop_text = words(desktop);
    for kept in [
        "a toast says Kept as Trial 1.",
        "in the library",
    ] {
        assert!(
            desktop_text.contains(kept),
            "the desktop lesson keeps {kept:?} in its own wording"
        );
    }
}
