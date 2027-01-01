//! Tests of the Rough Planner lessons on the web: the results steps wait for the events the
//! browser raises in the planner, the open-in-editor lesson waits for the Preform tab, and the
//! orientation lesson's axis step reads the browser's Crystal Axis fact.

use super::super::{UiFacts, goal_is_met};
use pleochroma_editor::guide::{
    Goal, GuideCatalog, InspectorTab, UiFact, WebLibrary, viewing_events::ROUGH_RESULT_SELECTED,
};

/// The web results lesson's "Pick a Layout" step waits for `rough_result_selected`;
/// `goal_is_met` is false before the event is recorded and true after it.
#[test]
fn the_planner_result_steps_wait_for_the_browser_events() {
    let guide = GuideCatalog::new()
        .web_guide("library-planner-results", WebLibrary::Available)
        .expect("the results lesson is offered with the library");
    let facts = UiFacts::default();
    let pick = &guide.steps[1];
    assert_eq!(pick.title, "Pick a Layout");
    assert!(
        matches!(&pick.goal, Goal::Event(name) if name == ROUGH_RESULT_SELECTED),
        "{:?}",
        pick.goal
    );
    assert!(
        !goal_is_met(pick, None, &facts, &[]),
        "the step is unmet before a result is picked"
    );
    assert!(
        !goal_is_met(pick, None, &facts, &["other_event".to_owned()]),
        "another event does not meet the step"
    );
    assert!(
        goal_is_met(pick, None, &facts, &[ROUGH_RESULT_SELECTED.to_owned()]),
        "rough_result_selected meets the step"
    );
}

/// The open-in-editor lesson's "Find the Planned Piece" step waits for the Preform tab (tab 1):
/// raw facts with `inspector_tab: 1` meet the goal and `0` does not.
#[test]
fn the_planned_piece_step_waits_for_the_preform_tab() {
    let guide = GuideCatalog::new()
        .web_guide("library-planner-open-in-editor", WebLibrary::Available)
        .expect("the open-in-editor lesson is offered with the library");
    let step = &guide.steps[2];
    assert_eq!(step.title, "Find the Planned Piece");
    assert!(
        matches!(&step.goal, Goal::InspectorTab(InspectorTab::Preform)),
        "{:?}",
        step.goal
    );
    assert_eq!(InspectorTab::Preform.index(), 1);
    let preform = UiFacts {
        inspector_tab: 1,
        ..UiFacts::default()
    };
    let tier = UiFacts {
        inspector_tab: 0,
        ..UiFacts::default()
    };
    assert!(
        goal_is_met(step, None, &preform, &[]),
        "the Preform tab meets the step"
    );
    assert!(
        !goal_is_met(step, None, &tier, &[]),
        "the Tier tab does not meet the step"
    );
}

/// The orientation lesson's "Give the rough an axis" step waits for the browser's
/// `rough_axis_known` fact: raw facts with `Some(true)` meet the goal on entry with no event,
/// and `Some(false)` and an unreported fact do not.
#[test]
fn the_rough_axis_step_completes_on_entry_when_the_axis_is_known() {
    let guide = GuideCatalog::new()
        .web_guide("planning-override-orientation", WebLibrary::Available)
        .expect("the orientation lesson is offered with the library");
    let step = &guide.steps[1];
    assert_eq!(step.title, "Give the rough an axis");
    assert!(
        matches!(&step.goal, Goal::Ui(UiFact::RoughAxisKnown(true))),
        "{:?}",
        step.goal
    );
    let design = super::design_with_girdle();
    let known = UiFacts {
        rough_axis_known: Some(true),
        ..UiFacts::default()
    };
    assert!(
        goal_is_met(step, Some(&design), &known, &[]),
        "a rough that already has a crystal axis meets the step on entry"
    );
    let unknown = UiFacts {
        rough_axis_known: Some(false),
        ..UiFacts::default()
    };
    assert!(
        !goal_is_met(step, Some(&design), &unknown, &[]),
        "a rough without a crystal axis does not meet the step"
    );
    let unreported = UiFacts::default();
    assert!(
        !goal_is_met(step, Some(&design), &unreported, &[]),
        "an unreported fact meets neither true nor false"
    );
}
