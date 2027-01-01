//! Tests of the Log page's remote lines: how they are taken in and how a hidden page catches up.

use super::{
    tests::{empty_view, model_messages, numbered},
    *,
};
use crate::control::backend::CoordinatorBackend;

// The remote lines are taken in without resetting the list when they continue the
// ones the page has, so a reader who scrolled up keeps the place.
#[test]
fn remote_lines_that_continue_the_list_are_appended() {
    let mut view = empty_view();
    let first: Vec<LogLine> = (1..=3).map(|n| numbered(n, LogLevel::Info)).collect();
    assert_eq!(view.take_remote(first.clone()), Merge::Replaced);
    assert_eq!(view.shown.len(), 3);
    assert_eq!(view.take_remote(first.clone()), Merge::Unchanged);
    let mut more = first;
    more.extend((4..=5).map(|n| numbered(n, LogLevel::Info)));
    assert_eq!(view.take_remote(more), Merge::Appended(2));
    assert_eq!(view.all.len(), 5);
    assert_eq!(
        model_messages(&view),
        ["line 1", "line 2", "line 3", "line 4", "line 5"]
    );
    // A different run (the coordinator restarted) is not a continuation.
    let restarted = vec![LogLine {
        run: 2,
        ..numbered(1, LogLevel::Info)
    }];
    assert_eq!(view.take_remote(restarted), Merge::Replaced);
    assert_eq!(model_messages(&view), ["line 1"]);
}

// Asking only for the lines after the last one held appends them, and a restart
// (another run) or the first read replaces the list.
#[test]
fn lines_after_the_cursor_are_appended_and_a_restart_replaces() {
    let mut view = empty_view();
    assert_eq!(view.remote_cursor(), None);
    let first: Vec<LogLine> = (1..=3).map(|n| numbered(n, LogLevel::Info)).collect();
    assert_eq!(view.take_remote_after(first), Merge::Replaced);
    assert_eq!(view.remote_cursor(), Some(LogCursor { run: 1, seq: 3 }));
    assert_eq!(view.take_remote_after(Vec::new()), Merge::Unchanged);
    let more: Vec<LogLine> = (4..=5).map(|n| numbered(n, LogLevel::Info)).collect();
    assert_eq!(view.take_remote_after(more), Merge::Appended(2));
    assert_eq!(view.all.len(), 5);
    let restarted = vec![LogLine {
        run: 2,
        ..numbered(1, LogLevel::Info)
    }];
    assert_eq!(view.take_remote_after(restarted), Merge::Replaced);
    assert_eq!(model_messages(&view), ["line 1"]);
}

// Deliveries that passed while the page was hidden are noticed, and then the page
// reads again through its cursor at once (not at the next of its own countdown). Fails if
// `feed_tick` ignores the gap or `catch_up` does not read.
#[test]
fn a_hidden_log_page_catches_up_through_its_cursor_when_it_is_shown() {
    use crate::{control::backend::CoordinatorState, test_support::gui::FakeBackend};
    use std::sync::Arc;
    assert!(!missed_deliveries(None, 5), "the first delivery is no gap");
    assert!(!missed_deliveries(Some(5), 6), "the next one is no gap");
    assert!(
        missed_deliveries(Some(5), 9),
        "deliveries went by while hidden"
    );

    let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
    fake.set_logs((1..=3).map(|n| numbered(n, LogLevel::Info)).collect());
    let active = ActiveBackend::new(Arc::clone(&fake) as Arc<dyn CoordinatorBackend>);
    let mut view = empty_view();
    view.feed_tick(1, true, &active);
    assert_eq!(view.all.len(), 3);

    // Lines arrive while the page is hidden; its own countdown has not run out.
    fake.set_logs((1..=5).map(|n| numbered(n, LogLevel::Info)).collect());
    view.remote_left = 3;
    view.feed_tick(2, true, &active);
    assert_eq!(view.all.len(), 3, "no gap and the countdown runs: no read");
    view.feed_tick(7, true, &active);
    assert_eq!(view.all.len(), 5, "the gap makes it read after its cursor");
}
