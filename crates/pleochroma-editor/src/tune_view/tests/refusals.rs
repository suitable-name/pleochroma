//! The kept reasons of sweeps that could not be drawn, and why Jump to Best cannot be pressed.

use super::round_brilliant;
use crate::tune_view::{Basis, CACHE_SIZE, Refusals, jump_reason};

#[test]
fn a_refused_basis_keeps_its_reason_until_it_is_cleared() {
    let design = round_brilliant();
    let basis = |epoch: u64| Basis::of(&design, epoch, 5);
    let (first, second, third) = (basis(1), basis(2), basis(3));
    let mut refusals = Refusals::default();
    refusals.note(first.clone(), "a".to_owned());
    refusals.note(second.clone(), "b".to_owned());
    assert_eq!(refusals.reason(&first), Some("a"));
    assert_eq!(refusals.reason(&second), Some("b"));
    assert_eq!(refusals.reason(&first), Some("a"));
    assert_eq!(refusals.reason(&third), None);

    refusals.note(first.clone(), "a2".to_owned());
    assert_eq!(refusals.reason(&first), Some("a2"));
    assert_eq!(refusals.held(), 2, "replaced, not added");

    for epoch in 10..26 {
        refusals.note(basis(epoch), format!("epoch {epoch}"));
        assert!(refusals.held() <= CACHE_SIZE);
    }
    assert_eq!(refusals.reason(&first), None, "the oldest are dropped");
    assert_eq!(refusals.reason(&basis(25)), Some("epoch 25"));

    refusals.clear();
    assert_eq!(refusals.reason(&basis(25)), None);
}

#[test]
fn the_reason_of_jump_to_best_follows_one_order() {
    assert_eq!(jump_reason("No sweep.", true, true, true), "No sweep.");
    assert_eq!(
        jump_reason("", false, true, true),
        "The chart is out of date or still being drawn. Wait for it, then try again."
    );
    assert_eq!(
        jump_reason("", true, false, false),
        "No angle in this range gives a stone."
    );
    assert_eq!(
        jump_reason("", true, true, false),
        "The tier is at the best angle of this chart."
    );
    assert_eq!(jump_reason("", true, true, true), "");
}
