//! Tests of the Simple | Advanced interface-mode lesson's goals on the web.
//!
//! The two switch steps wait for the browser's `interface_mode_changed` event; the first and
//! last steps are reading steps.

use super::super::{UiFacts, goal_is_met};
use pleochroma_editor::guide::{
    Goal, GuideCatalog, WebLibrary, viewing_events::INTERFACE_MODE_CHANGED,
};

/// The web lesson's "Switch the interface" and "Switch back" steps are met by
/// `interface_mode_changed` and stay unmet without it or with another event; neither has a Do
/// It For Me, because the learner switches with the Simple | Advanced pill.
#[test]
fn the_interface_lesson_follows_the_browser_switch() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("prefs-interface-mode", WebLibrary::Available)
        .expect("the interface lesson is offered on the web");
    let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Two interfaces",
            "Switch the interface",
            "Switch back",
            "What Simple hides"
        ]
    );
    let facts = UiFacts::default();
    for index in [1, 2] {
        let step = &guide.steps[index];
        assert!(
            matches!(&step.goal, Goal::Event(name) if name == INTERFACE_MODE_CHANGED),
            "{}: {:?}",
            step.title,
            step.goal
        );
        assert!(
            step.perform.is_none(),
            "{} has no Do It For Me: the learner uses the pill",
            step.title
        );
        assert!(
            !goal_is_met(step, None, &facts, &[]),
            "{} is unmet before the interface switches",
            step.title
        );
        assert!(
            !goal_is_met(step, None, &facts, &["other_event".to_owned()]),
            "another event does not meet {}",
            step.title
        );
        assert!(
            goal_is_met(step, None, &facts, &[INTERFACE_MODE_CHANGED.to_owned()]),
            "interface_mode_changed meets {}",
            step.title
        );
    }
    assert!(
        guide.steps[0].is_manual() && guide.steps[3].is_manual(),
        "Two interfaces and What Simple hides are reading steps"
    );
}
