//! Tests of the design lighting lesson's goals on the web: choosing a rig, saving the
//! lighting for the design and forgetting it again wait for the browser's events.

use super::super::{UiFacts, goal_is_met};
use pleochroma_editor::guide::{
    Goal, GuideCatalog, WebLibrary,
    viewing_events::{DESIGN_LIGHTING_FORGOTTEN, DESIGN_LIGHTING_SAVED, LIGHTING_PRESET_CHOSEN},
};

/// The web lesson's "Save it for this design" step waits for `design_lighting_saved` and its
/// "Forget it again" step for `design_lighting_forgotten`; `goal_is_met` is false before the
/// raise and true after it.
#[test]
fn the_design_lighting_steps_wait_for_the_browser_events() {
    let guide = GuideCatalog::new()
        .web_guide("viewing-design-lighting", WebLibrary::Available)
        .expect("the design lighting lesson is offered on the web");
    let facts = UiFacts::default();
    assert_eq!(guide.steps[0].title, "Choose the lighting");
    assert_eq!(guide.steps[1].title, "Save it for this design");
    assert_eq!(guide.steps[2].title, "Forget it again");
    assert!(
        matches!(&guide.steps[0].goal, Goal::Event(name) if name == LIGHTING_PRESET_CHOSEN),
        "{:?}",
        guide.steps[0].goal
    );
    assert!(
        matches!(&guide.steps[1].goal, Goal::Event(name) if name == DESIGN_LIGHTING_SAVED),
        "{:?}",
        guide.steps[1].goal
    );
    assert!(
        matches!(&guide.steps[2].goal, Goal::Event(name) if name == DESIGN_LIGHTING_FORGOTTEN),
        "{:?}",
        guide.steps[2].goal
    );
    for (step, raised) in [
        (&guide.steps[1], DESIGN_LIGHTING_SAVED),
        (&guide.steps[2], DESIGN_LIGHTING_FORGOTTEN),
    ] {
        assert!(step.perform.is_none(), "{} has no Do It For Me", step.title);
        assert!(
            !goal_is_met(step, None, &facts, &[]),
            "{} is unmet before anything happens",
            step.title
        );
        assert!(
            !goal_is_met(step, None, &facts, &["other_event".to_owned()]),
            "another event does not meet {}",
            step.title
        );
        assert!(
            goal_is_met(step, None, &facts, &[raised.to_owned()]),
            "{raised} meets {}",
            step.title
        );
    }
}
