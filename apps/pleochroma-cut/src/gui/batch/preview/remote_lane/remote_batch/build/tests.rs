//! The request cap of a batched preview request.

use super::{Fit, fit_of, split_over_cap};
use pleochroma_net::messages::lone_item_refusal;
use std::cell::Cell;

/// The three answers for one item, at the limit too: an item that cannot be encoded is not an
/// item of length 0.
#[test]
fn one_item_is_judged_by_the_budget() {
    assert_eq!(fit_of(Ok(0), 100), Fit::Fits(0));
    assert_eq!(fit_of(Ok(100), 100), Fit::Fits(100));
    assert_eq!(
        fit_of(Ok(101), 100),
        Fit::TooLarge(
            "one picture encodes to 101 bytes, over the 100 bytes a request has for its pictures"
                .to_owned()
        )
    );
    let unreadable = fit_of(Err(postcard::Error::SerializeBufferFull), 100);
    assert!(
        matches!(&unreadable, Fit::Unreadable(why) if why.starts_with("the picture could not be encoded: ")),
        "{unreadable:?}"
    );
    assert_eq!(lone_item_refusal(100, 100), None);
}

/// The cap is judged by the length measured when each item was
/// built, read once per item (no item is serialized again to be sized), and the items that do not
/// fit are the ones handed back, in order.
#[test]
fn the_request_cap_reads_each_items_measured_length_once() {
    let reads = Cell::new(0_usize);
    let mut entries = vec![("a", 40_usize), ("b", 40), ("c", 40), ("d", 5)];
    let over = split_over_cap(
        &mut entries,
        |(_, len)| {
            reads.set(reads.get() + 1);
            *len
        },
        100,
    );
    assert_eq!(
        entries,
        [("a", 40), ("b", 40)],
        "the longest prefix that fits"
    );
    assert_eq!(over, [("c", 40), ("d", 5)], "the rest goes back, in order");
    assert_eq!(
        reads.get(),
        4,
        "one measured length per item, nothing re-measured"
    );
}

/// A request that fits entirely hands nothing back.
#[test]
fn a_request_under_the_cap_hands_nothing_back() {
    let mut entries = vec![("a", 10_usize), ("b", 20)];
    assert_eq!(
        split_over_cap(&mut entries, |(_, len)| *len, 100),
        Vec::<(&str, usize)>::new()
    );
    assert_eq!(entries.len(), 2);
}
