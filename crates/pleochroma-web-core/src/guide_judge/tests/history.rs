//! Tests of the History tab's view: the browser reports the view it shows, and a step's stage
//! carries the view it starts on.

use super::{
    super::{
        RENDER_TAB, Stage, UiFacts, goal_is_met, wanted_of, web_reports,
    },
    design_with_girdle, facts, step_with, web_step,
};
use pleochroma_editor::guide::{Goal, HistoryView, InspectorTab, UiFact};

/// The History tab numbers its views as the desktop does: 0 Steps, 1 Variants, 2 Trials.
#[test]
fn the_web_history_tab_reports_the_view_it_shows() {
    for view in [
        HistoryView::Steps,
        HistoryView::Variants,
        HistoryView::Trials,
    ] {
        assert_eq!(HistoryView::from_index(view.index()), Some(view));
    }
    assert!(web_reports(&UiFact::HistoryView(HistoryView::Steps)));
    assert!(web_reports(&UiFact::HistoryView(HistoryView::Variants)));
    assert!(web_reports(&UiFact::HistoryView(HistoryView::Trials)));
    let design = design_with_girdle();
    let trials = step_with(Goal::All(vec![
        Goal::InspectorTab(InspectorTab::History),
        Goal::Ui(UiFact::HistoryView(HistoryView::Trials)),
    ]));
    let steps = step_with(Goal::All(vec![
        Goal::InspectorTab(InspectorTab::History),
        Goal::Ui(UiFact::HistoryView(HistoryView::Steps)),
    ]));
    let mut shown = UiFacts {
        history_view: Some(HistoryView::Trials),
        ..facts(RENDER_TAB, 4)
    };
    assert!(goal_is_met(&trials, Some(&design), &shown, &[]));
    assert!(
        !goal_is_met(&steps, Some(&design), &shown, &[]),
        "Trials is not the Steps view"
    );
    shown.history_view = Some(HistoryView::Steps);
    assert!(goal_is_met(&steps, Some(&design), &shown, &[]));
    assert!(
        !goal_is_met(&trials, Some(&design), &shown, &[]),
        "Steps is not the Trials view"
    );
    shown.history_view = Some(HistoryView::Trials);
    let elsewhere = UiFacts {
        history_view: Some(HistoryView::Trials),
        ..facts(RENDER_TAB, 0)
    };
    assert!(
        !goal_is_met(&trials, Some(&design), &elsewhere, &[]),
        "another tab reports no History view"
    );
    let folded = UiFacts {
        inspector_collapsed: true,
        ..shown
    };
    assert!(
        !goal_is_met(&trials, Some(&design), &folded, &[]),
        "a folded inspector reports no History view"
    );
    assert!(
        !goal_is_met(
            &step_with(Goal::InspectorTab(InspectorTab::History)),
            Some(&design),
            &folded,
            &[]
        ),
        "a folded inspector reports no tab either"
    );
}

/// The solving-history lesson's first step waits for the History tab open on Steps; the page
/// reports that view from `InspectorModel.history-view`.
#[test]
fn the_web_history_tab_reports_the_steps_view() {
    let step = web_step("solving-history", "Open the History tab");
    let design = design_with_girdle();
    let mut shown = UiFacts {
        history_view: Some(HistoryView::Steps),
        ..facts(RENDER_TAB, 4)
    };
    assert!(goal_is_met(&step, Some(&design), &shown, &[]));
    shown.history_view = Some(HistoryView::Trials);
    assert!(!goal_is_met(&step, Some(&design), &shown, &[]));
    shown.history_view = None;
    assert!(!goal_is_met(&step, Some(&design), &shown, &[]));
    let elsewhere = UiFacts {
        history_view: Some(HistoryView::Steps),
        ..facts(RENDER_TAB, 0)
    };
    assert!(
        !goal_is_met(&step, Some(&design), &elsewhere, &[]),
        "the History view counts only while the History tab shows"
    );
}

/// A step whose stage names a History view carries it in the wanted stage, so the page opens
/// the tab on that view.
#[test]
fn a_step_stage_carries_its_history_view() {
    let step = step_with(Goal::Ui(UiFact::HistoryView(HistoryView::Trials)));
    let stage = Stage {
        history_view: Some(HistoryView::Steps),
        ..Stage::default()
    };
    let wanted = wanted_of(&stage, &step);
    assert_eq!(wanted.history_view, Some(HistoryView::Steps));
    let plain = wanted_of(&Stage::default(), &step);
    assert_eq!(plain.history_view, None);
}
