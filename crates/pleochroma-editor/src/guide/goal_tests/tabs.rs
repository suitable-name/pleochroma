//! The names and numbers of the inspector tabs and History views, and which goals wait for an
//! inspector tab.

use super::{Goal, HistoryView, InspectorTab};

#[test]
fn every_inspector_tab_has_a_name_and_the_retired_number_has_none() {
    for (tab, name) in [
        (InspectorTab::Tier, "Tier"),
        (InspectorTab::Preform, "Preform"),
        (InspectorTab::Optimize, "Optimize"),
        (InspectorTab::History, "History"),
        (InspectorTab::Stone, "Stone"),
    ] {
        assert_eq!(tab.label(), name);
    }
    for index in [3, -1, 6] {
        assert_eq!(InspectorTab::from_index(index), None, "{index}");
    }
}

#[test]
fn the_history_views_keep_their_numbers() {
    for (view, index) in [
        (HistoryView::Steps, 0),
        (HistoryView::Variants, 1),
        (HistoryView::Trials, 2),
    ] {
        assert_eq!(view.index(), index);
        assert_eq!(HistoryView::from_index(index), Some(view));
    }
    assert_eq!(HistoryView::from_index(3), None);
    assert_eq!(HistoryView::from_index(-1), None);
}

#[test]
fn a_goal_says_whether_it_reads_the_inspector_tab() {
    let tab = Goal::InspectorTab(InspectorTab::Preform);
    for goal in [
        tab.clone(),
        Goal::All(vec![Goal::Any(vec![tab.clone()])]),
        Goal::Any(vec![tab, Goal::ViewMode(0)]),
    ] {
        assert!(goal.reads_inspector_tab(), "{goal:?}");
    }
    for goal in [
        Goal::ViewMode(0),
        Goal::Manual,
        Goal::Event("x".into()),
        Goal::All(vec![]),
        Goal::Any(vec![Goal::Manual]),
    ] {
        assert!(!goal.reads_inspector_tab(), "{goal:?}");
    }
}
