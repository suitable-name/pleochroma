//! Tests of the High Contrast lesson's goal on the web.
//!
//! The "Switch it on" step waits for the browser's `high_contrast_changed` event and the close
//! of Preferences: either alone leaves it unmet, and both finish it. It has no Do It For Me.

use super::super::{UiFacts, goal_is_met};
use pleochroma_editor::guide::{
    Goal, GuideCatalog, WebLibrary,
    viewing_events::{HIGH_CONTRAST_CHANGED, PREFERENCES_CLOSED},
};

/// The High Contrast lesson's "Switch it on" step waits for `high_contrast_changed` and
/// `preferences_closed`: the switch alone leaves the dialog open, the close alone is not the
/// switch, and both meet it without any Do It For Me.
#[test]
fn the_high_contrast_step_waits_for_the_switch_and_the_close() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("prefs-high-contrast", WebLibrary::Available)
        .expect("the high contrast lesson is offered on the web");
    let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
    assert_eq!(
        titles,
        ["What High Contrast changes", "Switch it on", "Done"]
    );
    let step = &guide.steps[1];
    let Goal::All(goals) = &step.goal else {
        panic!(
            "the switch step waits for the switch and the close: {:?}",
            step.goal
        );
    };
    assert_eq!(goals.len(), 2, "{:?}", step.goal);
    assert!(
        matches!(&goals[0], Goal::Event(name) if name == HIGH_CONTRAST_CHANGED),
        "{:?}",
        step.goal
    );
    assert!(
        matches!(&goals[1], Goal::Event(name) if name == PREFERENCES_CLOSED),
        "{:?}",
        step.goal
    );
    assert!(
        step.perform.is_none(),
        "switching High Contrast in Preferences has no recipe of its own"
    );
    let shown = UiFacts::default();
    assert!(
        !goal_is_met(step, None, &shown, &[]),
        "the high contrast step is unmet before anything happens"
    );
    assert!(
        !goal_is_met(step, None, &shown, &[HIGH_CONTRAST_CHANGED.to_owned()]),
        "high_contrast_changed alone leaves Preferences open"
    );
    assert!(
        !goal_is_met(step, None, &shown, &[PREFERENCES_CLOSED.to_owned()]),
        "closing Preferences without the switch meets nothing"
    );
    assert!(
        goal_is_met(
            step,
            None,
            &shown,
            &[
                HIGH_CONTRAST_CHANGED.to_owned(),
                PREFERENCES_CLOSED.to_owned()
            ]
        ),
        "high_contrast_changed and the close of Preferences finish the step"
    );
}
