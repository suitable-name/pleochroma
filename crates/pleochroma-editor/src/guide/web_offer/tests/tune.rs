//! The Tune by Hand lesson on the web: the browser has the Tune view of its Optimize tab, and
//! messages where the desktop has toasts.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::{GuideCatalog, Platform};

/// The desktop line as the browser's wording reads it: a toast is a message.
fn web_words(line: &str) -> String {
    line.replace("toast", "message")
}

/// The Tune by Hand lesson is offered on every browser: class D and no library. Its steps say
/// what the desktop's say, with a message for a toast, and the web text names no desktop-only
/// place.
#[test]
fn the_tune_lesson_runs_as_the_desktop_says_it() {
    let id = "optimizing-tune-by-hand";
    let lesson = web_lesson(id).expect("the Tune by Hand lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(!lesson.needs_library);
    assert!(is_offered_on_web(id, WebLibrary::Unavailable));
    let catalogue = GuideCatalog::new();
    assert!(catalogue.is_offered_on_web(id, WebLibrary::Unavailable));
    let web = catalogue
        .guide_for(id, Platform::Web)
        .expect("the Tune by Hand lesson has a web view");
    let desktop = catalogue
        .guide_for(id, Platform::Desktop)
        .expect("the Tune by Hand lesson has a desktop view");
    let problems = web_text_problems(&web, lesson.needs_library);
    assert!(problems.is_empty(), "{problems:#?}");
    assert_eq!(web.steps.len(), desktop.steps.len());
    for (web_step, desktop_step) in web.steps.iter().zip(&desktop.steps) {
        assert_eq!(web_step.title, desktop_step.title);
        let title = web_step.title.as_str();
        assert_eq!(web_step.intro, web_words(&desktop_step.intro), "{title}");
        let actions: Vec<String> = desktop_step
            .actions
            .iter()
            .map(|action| web_words(action))
            .collect();
        assert_eq!(web_step.actions, actions, "{title}");
        assert_eq!(web_step.check, web_words(&desktop_step.check), "{title}");
        assert_eq!(web_step.why, web_words(&desktop_step.why), "{title}");
    }
    let text = words(&web);
    for old in ["tier list", "toast"] {
        assert!(
            !text.contains(old),
            "the web Tune lesson still says {old:?}: {text}"
        );
    }
    for new in ["tier table", "message"] {
        assert!(
            text.contains(new),
            "the web Tune lesson lacks {new:?}: {text}"
        );
    }
    let desktop_text = words(&desktop);
    for old in ["tier table", "toast"] {
        assert!(
            desktop_text.contains(old),
            "the desktop lesson keeps {old:?} in its own wording: {desktop_text}"
        );
    }
}
