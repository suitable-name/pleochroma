//! UI facts that report a view or a button's availability.

use super::{Goal, GoalContext, GuideFacts, OptimizeView, UiFact, brilliant, goal_met};

/// An Optimize view goal is met by the matching view report and by no other.
#[test]
fn an_optimize_view_goal_reads_the_view() {
    let design = brilliant();
    let goal = Goal::Ui(UiFact::OptimizeView(OptimizeView::Search));
    let ctx = GoalContext::new(&design);
    let tune = GuideFacts {
        optimize_view: Some(OptimizeView::Tune),
        ..GuideFacts::UNKNOWN
    };
    let search = GuideFacts {
        optimize_view: Some(OptimizeView::Search),
        ..GuideFacts::UNKNOWN
    };
    assert!(goal.watches_ui());
    assert!(!goal_met(&goal, &ctx));
    assert!(!goal_met(&goal, &ctx.facts(&tune)));
    assert!(goal_met(&goal, &ctx.facts(&search)));
}

#[test]
fn deep_solve_availability_is_a_fact_of_the_ui() {
    let design = brilliant();
    let goal = Goal::Ui(UiFact::DeepSolveAvailable(true));
    let ctx = GoalContext::new(&design);
    let unavailable = GuideFacts {
        deep_solve_available: Some(false),
        ..GuideFacts::UNKNOWN
    };
    let available = GuideFacts {
        deep_solve_available: Some(true),
        ..GuideFacts::UNKNOWN
    };
    assert!(goal.watches_ui());
    assert!(!goal_met(&goal, &ctx));
    assert!(!goal_met(&goal, &ctx.facts(&unavailable)));
    assert!(goal_met(&goal, &ctx.facts(&available)));
    assert!(!goal_met(
        &Goal::Ui(UiFact::DeepSolveAvailable(false)),
        &ctx.facts(&available)
    ));
}
