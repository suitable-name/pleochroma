//! Counted nouns in move descriptions and the plain sentence of a move without a usable count.

use super::params;
use crate::explore_view::text::{move_description, move_phrase};
use pleochroma_cut_core::explore::MoveFamily;

#[test]
fn single_counts_are_singular() {
    let mut split = params(MoveFamily::Split);
    split.tier_codes = vec!["P2".to_owned()];
    split.angle_deg = Some(41.0);
    split.count_change = Some(0);
    split.extra = vec![("facets_added", 1.0)];
    assert_eq!(
        move_description(&split),
        "Splits tier P2 into narrower facets, 1 more facet at 41.0\u{b0}"
    );
    let mut girdle = params(MoveFamily::Girdle);
    girdle.count_change = Some(1);
    girdle.extra = vec![("facets", 1.0)];
    assert_eq!(move_description(&girdle), "Adds 1 girdle facet");
    girdle.count_change = Some(-1);
    girdle.extra = vec![("facets", -1.0)];
    assert_eq!(move_description(&girdle), "Removes 1 girdle facet");
    // More than one keeps the plural.
    girdle.count_change = Some(1);
    girdle.extra = vec![("facets", 12.0)];
    assert_eq!(move_description(&girdle), "Adds 12 girdle facets");
}

#[test]
fn a_move_without_a_count_gets_the_plain_sentence() {
    let star = params(MoveFamily::Star);
    assert_eq!(move_description(&star), "Adds star facets");
    let mut table = params(MoveFamily::Table);
    table.amount = Some(-0.3);
    assert_eq!(move_description(&table), "Changes the table size");
    assert_eq!(move_phrase(&table), "table size");
    let mut crown = params(MoveFamily::Crown);
    crown.amount = Some(1.0);
    assert_eq!(move_phrase(&crown), "crown angles");
    assert_eq!(move_description(&crown), "Changes the crown angles");
    // A factor whose percent change rounds to zero is no change of the angles either.
    crown.amount = Some(1.004);
    assert_eq!(move_description(&crown), "Changes the crown angles");
    let mut pavilion = params(MoveFamily::Pavilion);
    pavilion.amount = Some(1.0);
    assert_eq!(move_phrase(&pavilion), "pavilion angles");
    // A girdle facet count that rounds to zero falls to the plain girdle sentence.
    let mut girdle = params(MoveFamily::Girdle);
    girdle.count_change = Some(1);
    girdle.extra = vec![("facets", 0.2)];
    assert_eq!(move_description(&girdle), "Changes the girdle facets");
    // A split whose added count rounds to zero is just a split.
    let mut split = params(MoveFamily::Split);
    split.tier_codes = vec!["P2".to_owned()];
    split.extra = vec![("facets_added", 0.2)];
    assert_eq!(move_description(&split), "Splits tier P2 into two tiers");
}
