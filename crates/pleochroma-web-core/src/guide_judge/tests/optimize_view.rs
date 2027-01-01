//! Tests of the Optimize tab's view: the browser reports the view it shows by number, and the
//! Optimize lesson's Open the Optimize tab step waits for Search on the web.

use super::{
    super::{UiFacts, goal_is_met, optimize_view_of, web_reports},
    design_with_girdle, step_with,
};
use pleochroma_editor::guide::{
    Goal, GuideCatalog, InspectorTab, OptimizeView, UiFact, WebLibrary,
};

/// The browser reports the Optimize tab's view by number: raw facts meet an Optimize-view
/// goal only in the view they name, and the fact is one the web reports.
#[test]
fn the_web_reports_the_optimize_view() {
    assert!(web_reports(&UiFact::OptimizeView(OptimizeView::Paths)));
    assert_eq!(optimize_view_of(1), OptimizeView::Tune);
    assert_eq!(optimize_view_of(9), OptimizeView::Search);
    let design = design_with_girdle();
    let goal = Goal::All(vec![
        Goal::InspectorTab(InspectorTab::Optimize),
        Goal::Ui(UiFact::OptimizeView(OptimizeView::Tune)),
    ]);
    let step = step_with(goal);
    let tune = UiFacts {
        inspector_tab: 2,
        optimize_view: 1,
        ..UiFacts::default()
    };
    assert!(goal_is_met(&step, Some(&design), &tune, &[]));
    let search = UiFacts {
        inspector_tab: 2,
        optimize_view: 0,
        ..UiFacts::default()
    };
    assert!(!goal_is_met(&step, Some(&design), &search, &[]));
}

/// The Optimize lesson's first step opens the Optimize tab on its Search view: the tab on Tune
/// leaves the step unmet, and the tab on Search meets it.
#[test]
fn the_optimize_lesson_waits_for_search_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("optimizing-optimize", WebLibrary::Unavailable)
        .expect("the optimize lesson is offered on the web");
    let design = design_with_girdle();
    let step = &guide.steps[1];
    assert_eq!(step.title, "Open the Optimize tab");
    let tune = UiFacts {
        inspector_tab: 2,
        optimize_view: 1,
        ..UiFacts::default()
    };
    assert!(
        !goal_is_met(step, Some(&design), &tune, &[]),
        "Tune is not the Search view"
    );
    let search = UiFacts {
        inspector_tab: 2,
        optimize_view: 0,
        ..UiFacts::default()
    };
    assert!(
        goal_is_met(step, Some(&design), &search, &[]),
        "the Optimize tab on Search meets the step"
    );
}
