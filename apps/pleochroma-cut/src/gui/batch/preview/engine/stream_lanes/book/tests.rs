//! The stream's count of views cannot be counted out twice.

use super::*;

/// A submit failure racing the router's cleanup after a lost device: whichever side takes the
/// view out first retires it, the other finds nothing, and the count ends at zero in both orders.
/// It never goes below zero.
#[test]
fn a_submit_failure_racing_the_router_cleanup_counts_the_view_out_once() {
    let book = StreamBook::<u32>::default();
    book.register(1, 10);
    book.register(2, 20);
    assert_eq!(book.in_stream(), 2);

    // The router's cleanup first, then the producer's failed submit of view 1.
    let left = book.drain_in_id_order();
    assert_eq!(left, vec![(1, 10), (2, 20)]);
    assert_eq!(book.retire(1), None, "already retired by the cleanup");
    assert_eq!(book.in_stream(), 0);

    // The producer first, then the cleanup.
    book.register(3, 30);
    book.register(4, 40);
    assert_eq!(book.retire(3), Some(30));
    assert_eq!(book.drain_in_id_order(), vec![(4, 40)]);
    assert_eq!(book.retire(4), None);
    assert_eq!(book.in_stream(), 0);
}

/// An outcome for a view that is gone is not counted: the second `retire` is a no-op.
#[test]
fn an_outcome_for_a_retired_view_changes_nothing() {
    let book = StreamBook::<u32>::default();
    book.register(7, 70);
    assert_eq!(book.retire(7), Some(70));
    assert_eq!(book.retire(7), None);
    assert_eq!(book.in_stream(), 0);
}
