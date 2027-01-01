//! The browser offers the Angle Sweep lesson as written: class `A`, with no lesson overlay, so
//! the web view's text is the desktop's after the control wording of `data_desktop_ui` and the
//! platform rules, and the lesson's palette clause stays.

use super::super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems};
use crate::guide::{GuideCatalog, Platform};

#[test]
fn the_angle_sweep_lesson_runs_as_the_desktop_says_it() {
    let lesson =
        web_lesson("optimizing-sweep").expect("the Angle Sweep lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::A);
    assert!(is_offered_on_web(
        "optimizing-sweep",
        WebLibrary::Unavailable
    ));
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .guide_for("optimizing-sweep", Platform::Desktop)
        .expect("the Angle Sweep lesson exists");
    let shown = catalogue
        .web_guide("optimizing-sweep", WebLibrary::Unavailable)
        .expect("the Angle Sweep lesson is offered without the library");
    assert_eq!(shown.steps.len(), desktop.steps.len());
    for (shown_step, desktop_step) in shown.steps.iter().zip(&desktop.steps) {
        assert_eq!(shown_step.title, desktop_step.title);
        assert_eq!(shown_step.intro, desktop_step.intro);
        assert_eq!(shown_step.actions, desktop_step.actions);
        assert_eq!(shown_step.check, desktop_step.check);
        assert_eq!(shown_step.why, desktop_step.why);
        assert_eq!(shown_step.waiting, desktop_step.waiting);
    }
    let problems = web_text_problems(&shown, lesson.needs_library);
    assert!(problems.is_empty(), "{problems:#?}");
    let sweep = shown
        .steps
        .iter()
        .find(|step| step.title == "Run a sweep and use an angle")
        .expect("the lesson sweeps an angle");
    let first = sweep
        .actions
        .first()
        .expect("the sweep step names the menu entry and the palette search");
    assert!(
        first.contains("Ctrl+K and type sweep"),
        "the first action names the palette search: {first:?}"
    );
}
