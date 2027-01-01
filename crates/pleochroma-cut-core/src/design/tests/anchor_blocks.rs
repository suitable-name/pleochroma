//! How `Design::from_asc_schedule_with_meets` anchors a block.

use crate::{design::Design, preform::PreformSpec};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// A girdle, two crown tiers and two pavilion tiers, none stating an anchor instruction.
const UNANCHORED_ASC: &str = "GemCad 5.0\n\
     g 4 0.0\n\
     y 1 n\n\
     I 1.62\n\
     a 90.000000 1.00000000 0 1 2 3\n\
     a 30.000000 0.70000000 0 1 2 3\n\
     a 20.000000 0.80000000 0 1 2 3\n\
     a -42.000000 0.65000000 0 1 2 3\n\
     a -45.000000 0.60000000 0 1 2 3\n";

/// `anchor_blocks` writes into each block's first tier the mast of the schedule
/// tier that input was read from, also when the blocks are interleaved (pavilion, crown, crown,
/// pavilion): the pavilion anchor is tier 0's mast and the crown anchor tier 1's, and an
/// already anchored block is left alone.
#[test]
fn anchor_blocks_uses_the_mast_of_the_first_tier_of_each_block_in_any_order() {
    use crate::design::construct::anchor_blocks;
    use pleochroma::geometry::meet_solver::{Block, MeetTierInput};
    let schedule = pleochroma_formats::asc::parse_asc(UNANCHORED_ASC).expect("fixture parses");
    let originals = &schedule.tiers;
    let input = |angle_deg: f64| MeetTierInput {
        angle_deg,
        indices: vec![0.0],
        constraint: MeetConstraint::MeetExisting,
        names: Vec::new(),
        pick: None,
    };
    let mut inputs: Vec<MeetTierInput> = [-42.0, 30.0, 20.0, -45.0, 90.0]
        .into_iter()
        .map(input)
        .collect();
    // The blocks are interleaved: the girdle is the last tier, the crown's first tier the second.
    let blocks = [
        Block::Pavilion,
        Block::Crown,
        Block::Crown,
        Block::Pavilion,
        Block::Girdle,
    ];
    anchor_blocks(&mut inputs, &blocks, originals);
    let constraints: Vec<MeetConstraint> = inputs.iter().map(|i| i.constraint.clone()).collect();
    assert_eq!(
        constraints,
        vec![
            MeetConstraint::ScaleReference(originals[0].mast),
            MeetConstraint::ScaleReference(originals[1].mast),
            MeetConstraint::MeetExisting,
            MeetConstraint::MeetExisting,
            MeetConstraint::ScaleReference(originals[4].mast),
        ]
    );
    // A second pass changes nothing: every block is anchored.
    anchor_blocks(&mut inputs, &blocks, originals);
    assert_eq!(inputs[2].constraint, MeetConstraint::MeetExisting);
}

/// The anchor step relies on one input per schedule tier, in order; a list of
/// inputs that does not match the schedule's tiers is refused instead of anchoring a block at the
/// mast of a tier its input was not read from (the old position lookup read `tiers[i]` silently).
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "one schedule tier per input")]
fn anchor_blocks_refuses_inputs_that_do_not_match_the_schedule_tiers() {
    use crate::design::construct::anchor_blocks;
    use pleochroma::geometry::meet_solver::{Block, MeetTierInput};
    let schedule = pleochroma_formats::asc::parse_asc(UNANCHORED_ASC).expect("fixture parses");
    let mut inputs = vec![MeetTierInput {
        angle_deg: -42.0,
        indices: vec![0.0],
        constraint: MeetConstraint::MeetExisting,
        names: Vec::new(),
        pick: None,
    }];
    anchor_blocks(&mut inputs, &[Block::Pavilion], &schedule.tiers);
}

/// The anchor of a block is the recorded mast of the schedule tier its first
/// tier was read from, one tier per schedule tier in order; every other tier keeps the
/// classification of its `G` text.
#[test]
fn with_meets_anchors_each_block_at_the_mast_of_its_own_first_tier() {
    let schedule = pleochroma_formats::asc::parse_asc(UNANCHORED_ASC).expect("fixture parses");
    let design = Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
    assert_eq!(design.tiers.len(), schedule.tiers.len());
    let anchors: Vec<Option<f64>> = design
        .tiers
        .iter()
        .map(|t| match t.constraint {
            MeetConstraint::ScaleReference(v) => Some(v),
            _ => None,
        })
        .collect();
    assert_eq!(
        anchors,
        vec![
            Some(schedule.tiers[0].mast),
            Some(schedule.tiers[1].mast),
            None,
            Some(schedule.tiers[3].mast),
            None,
        ]
    );
    for (tier, original) in design.tiers.iter().zip(&schedule.tiers) {
        assert_eq!(tier.angle_deg, original.angle_deg);
        assert_eq!(tier.indices, original.indices);
    }
}
