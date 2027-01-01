//! Pick Meet Point: [`EditorSession::pick_meet_corner`] and [`EditorSession::clear_meet_pick`].

use super::*;
use crate::test_support::{GIRDLE, LOWER_GIRDLE, brilliant_session, girdle_main_corner};
use pleochroma_cut_core::MeetPickBlock;

#[test]
fn picking_a_corner_is_one_undo_step() {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    let original = session.design.tiers[LOWER_GIRDLE].constraint.clone();
    let generation = session.current_generation();

    let change = session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .expect("the corner can be picked")
        .expect("the first pick makes an edit");
    assert_eq!(change.generation, generation + 1);
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE),
        Some(&corner.pick)
    );
    assert_eq!(
        session.design.tiers[LOWER_GIRDLE].constraint,
        MeetConstraint::MeetNamed(vec!["Girdle".to_string(), "Pavilion Main".to_string()])
    );

    // One undo takes back the names and the pick together, and nothing else is left.
    assert!(session.undo().unwrap().is_some());
    assert!(session.design.tier_meet_pick(LOWER_GIRDLE).is_none());
    assert_eq!(session.design.tiers[LOWER_GIRDLE].constraint, original);
    assert!(session.undo().unwrap().is_none(), "the pick was one step");

    assert!(session.redo().unwrap().is_some());
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE),
        Some(&corner.pick)
    );
}

#[test]
fn picking_the_corner_the_tier_already_meets_changes_nothing() {
    let mut session = brilliant_session();
    let mut corner = girdle_main_corner(&session);
    assert!(
        session
            .pick_meet_corner(LOWER_GIRDLE, &corner)
            .unwrap()
            .is_some()
    );
    session.mark_saved();
    let generation = session.current_generation();
    let position = session.history_position();
    let original = corner.pick;
    assert_eq!(session.pick_meet_corner(LOWER_GIRDLE, &corner), Ok(None));
    corner.pick.facets.swap(0, 2);
    corner.pick.facets[1].index += 96.0;
    assert_eq!(session.pick_meet_corner(LOWER_GIRDLE, &corner), Ok(None));
    assert_eq!(session.design.tier_meet_pick(LOWER_GIRDLE), Some(&original));
    assert_eq!(session.current_generation(), generation);
    assert_eq!(session.history_position(), position);
    assert!(!session.is_dirty());
    assert!(session.undo().unwrap().is_some());
    assert!(session.design.tier_meet_pick(LOWER_GIRDLE).is_none());
    assert!(session.undo().unwrap().is_none());
}

#[test]
fn picking_a_dormant_corner_again_restores_the_names_or_removes_the_target() {
    for targeted in [false, true] {
        let mut session = brilliant_session();
        session.design.girdle_diameter_mm = Some(6.5);
        let corner = girdle_main_corner(&session);
        assert!(
            session
                .pick_meet_corner(LOWER_GIRDLE, &corner)
                .unwrap()
                .is_some()
        );
        let original = session.design.clone();
        let change = if targeted {
            Edit::SetTierTarget {
                index: LOWER_GIRDLE,
                target: Some(TierTarget::DepthMm(1.0)),
            }
        } else {
            Edit::SetConstraint {
                index: LOWER_GIRDLE,
                constraint: MeetConstraint::MeetNamed(vec!["Girdle".to_owned()]),
            }
        };
        session.apply(change).unwrap();
        let dormant = session.design.clone();
        assert_eq!(dormant.tier_meet_pick(LOWER_GIRDLE), Some(&corner.pick));
        assert_eq!(dormant.current_ring_pick(LOWER_GIRDLE), None);
        let generation = session.current_generation();
        assert!(
            session
                .pick_meet_corner(LOWER_GIRDLE, &corner)
                .unwrap()
                .is_some()
        );
        assert_eq!(session.current_generation(), generation + 1);
        assert_eq!(session.design, original);
        assert_eq!(
            session.design.current_ring_pick(LOWER_GIRDLE),
            Some(&corner.pick)
        );
        assert!(session.undo().unwrap().is_some());
        assert_eq!(session.design, dormant);
    }
}

#[test]
fn picking_a_corner_clears_the_tiers_target_and_undo_brings_it_back() {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    session.design.girdle_diameter_mm = Some(6.5);
    let original = session.design.clone();
    let target = TierTarget::DepthMm(1.0);
    session
        .apply(Edit::Batch(vec![
            Edit::SetConstraint {
                index: LOWER_GIRDLE,
                constraint: MeetConstraint::ScaleReference(0.0),
            },
            Edit::SetTierTarget {
                index: LOWER_GIRDLE,
                target: Some(target),
            },
        ]))
        .unwrap();
    assert_eq!(session.design.tier_target(LOWER_GIRDLE), Some(target));
    let targeted = session.design.clone();
    session.mark_saved();

    let change = session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .unwrap()
        .unwrap();
    assert_eq!(change.generation, 2);
    assert_eq!(session.history_position(), 2);
    assert!(session.design.tier_target(LOWER_GIRDLE).is_none());
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE),
        Some(&corner.pick)
    );
    let picked = session.design.clone();

    session.undo().unwrap().unwrap();
    assert_eq!(session.design, targeted);
    assert_eq!(session.design.tier_target(LOWER_GIRDLE), Some(target));
    assert!(session.design.tier_meet_pick(LOWER_GIRDLE).is_none());
    assert!(!session.is_dirty());
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    assert!(!session.history().can_undo());
    session.redo().unwrap().unwrap();
    assert_eq!(session.design, targeted);
    assert!(!session.is_dirty());
    session.redo().unwrap().unwrap();
    assert_eq!(session.design, picked);
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE),
        Some(&corner.pick)
    );
    assert!(session.design.tier_target(LOWER_GIRDLE).is_none());
    assert_eq!(session.current_generation(), 6);
    assert!(session.is_dirty());
}

#[test]
fn a_tier_that_cannot_take_a_pick_or_a_corner_that_cannot_be_named_changes_nothing() {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    let generation = session.current_generation();

    // The first tier cut has nothing before it.
    assert_eq!(
        session.pick_meet_corner(GIRDLE, &corner),
        Err(MeetPickError::Blocked(MeetPickBlock::NothingCutBefore))
    );
    assert_eq!(
        session.pick_meet_corner(99, &corner),
        Err(MeetPickError::NoSuchTier)
    );
    let mut unnamed = corner.clone();
    unnamed.unnamed_tier = Some(GIRDLE);
    assert_eq!(
        session.pick_meet_corner(LOWER_GIRDLE, &unnamed),
        Err(MeetPickError::UnnamedTier(GIRDLE))
    );
    let mut stale = corner;
    stale.tiers.push(99);
    assert_eq!(
        session.pick_meet_corner(LOWER_GIRDLE, &stale),
        Err(MeetPickError::StaleCorner)
    );

    assert_eq!(session.current_generation(), generation);
    assert!(session.design.tier_meet_pick(LOWER_GIRDLE).is_none());
    assert!(session.undo().unwrap().is_none(), "nothing was recorded");
}

#[test]
fn clearing_a_pick_keeps_the_names_and_undo_restores_it() {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .expect("the corner can be picked")
        .expect("the first pick makes an edit");
    let named = session.design.tiers[LOWER_GIRDLE].constraint.clone();

    let change = session.clear_meet_pick(LOWER_GIRDLE).unwrap();
    assert!(change.is_some());
    assert!(session.design.tier_meet_pick(LOWER_GIRDLE).is_none());
    assert_eq!(session.design.tiers[LOWER_GIRDLE].constraint, named);

    // Nothing left to clear: no edit, no undo step.
    let generation = session.current_generation();
    assert_eq!(session.clear_meet_pick(LOWER_GIRDLE).unwrap(), None);
    assert_eq!(session.current_generation(), generation);

    session.undo().unwrap();
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE),
        Some(&corner.pick)
    );
}

#[test]
fn a_duplicate_of_a_picked_tier_has_no_pick() {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .expect("the corner can be picked")
        .expect("the first pick makes an edit");

    let outcome = session
        .duplicate_tier(LOWER_GIRDLE)
        .unwrap()
        .expect("the tier exists");
    assert_eq!(outcome.new_index, LOWER_GIRDLE + 1);
    assert!(session.design.tier_meet_pick(outcome.new_index).is_none());
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE),
        Some(&corner.pick),
        "the source keeps its pick"
    );
}
