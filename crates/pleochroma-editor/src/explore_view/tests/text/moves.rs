//! The rarer move descriptions of the path sentence.

use super::params;
use crate::explore_view::text::move_description;
use pleochroma_cut_core::explore::MoveFamily;

#[test]
fn the_rarer_move_sentences_are_exact() {
    let mut girdle = params(MoveFamily::Girdle);
    girdle.count_change = Some(1);
    assert_eq!(move_description(&girdle), "Adds a girdle tier");
    girdle.count_change = Some(-1);
    girdle.tier_codes = vec!["G2".to_owned()];
    assert_eq!(move_description(&girdle), "Removes girdle tier G2");

    let mut pavilion = params(MoveFamily::Pavilion);
    pavilion.amount = Some(0.94);
    assert_eq!(
        move_description(&pavilion),
        "Makes the pavilion 6 % shallower"
    );

    let mut turn = params(MoveFamily::Turn);
    turn.tier_codes = vec!["P2".to_owned()];
    turn.teeth = Some(1);
    assert_eq!(move_description(&turn), "Turns tier P2 by +1 tooth");
    turn.teeth = None;
    assert_eq!(move_description(&turn), "Turns the indices of tier P2");

    let merge = params(MoveFamily::Merge);
    assert_eq!(move_description(&merge), "Merges two tiers");

    let mut crown = params(MoveFamily::Crown);
    crown.amount = None;
    assert_eq!(move_description(&crown), "Changes the crown angles");
}
