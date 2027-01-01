//! The fallback route of refused pictures and the release of every
//! unanswered picture when a run ends.

use super::{super::FlightItem, *};
use crate::{bridge::preview_render::PreviewView, gui::batch::preview::engine::RecordRevision};

fn picture(entry_id: i64, item_id: u32, answered: bool) -> FlightItem {
    FlightItem {
        item: PreviewItem {
            second_try: false,
            entry_id,
            view: PreviewView::Front,
        },
        item_id,
        revision: RecordRevision::Unknown,
        answered,
    }
}

/// A picture the batch cannot carry is not counted failed under `RemoteOnly`: it goes to the
/// single-picture remote path; under `Both` it still goes to the local pile.
#[test]
fn a_refused_picture_falls_back_to_a_single_remote_request_under_remote_only() {
    assert_eq!(route_refused(false), Route::SingleRemote);
    assert_eq!(route_refused(true), Route::LocalPile);
}

/// Every unanswered picture of every flight is returned once, answered ones never, so a run that
/// ends (also by an unwind, through the guard's `Drop`) leaves none unsettled and none settled twice.
#[test]
fn a_run_that_ends_hands_back_each_unanswered_picture_exactly_once() {
    let mut flights = VecDeque::from([
        Flight {
            batch_id: 1,
            items: vec![picture(10, 0, true), picture(10, 1, false)],
        },
        Flight {
            batch_id: 2,
            items: vec![picture(11, 0, false), picture(12, 1, false)],
        },
    ]);
    let pending: Vec<i64> = drain_unanswered(&mut flights)
        .into_iter()
        .map(|item| item.entry_id)
        .collect();
    assert_eq!(pending, vec![10, 11, 12]);
    assert!(flights.is_empty());
    assert!(drain_unanswered(&mut flights).is_empty());
}
