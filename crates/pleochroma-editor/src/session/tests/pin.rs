//! Depth and mast pins and displaced targets.

use super::*;
use crate::test_support::{brilliant_session, with_target};
use pleochroma::geometry::ToolPrimitive;
use pleochroma_cut_core::Design;
use std::time::Duration;

#[test]
fn pinning_a_target_tier_clears_the_target_in_one_step() {
    let mut session = brilliant_session();
    with_target(&mut session, 6, TierTarget::DepthMm(1.0));
    let before = session.design.solve().unwrap();
    let outcome = session.pin_tier(6, 0.8).unwrap().unwrap();
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(
        outcome.replaced,
        Some(DepthRule::Target(TierTarget::DepthMm(1.0)))
    );
    let solved = session.design.solve().unwrap();
    assert!(!matches!(
        solved[6].strategy,
        pleochroma::geometry::meet_solver::SolveStrategy::Failed
    ));
    assert!((solved[6].mast - 0.8).abs() < 1e-9);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(
        session.design.tier_target(6),
        Some(TierTarget::DepthMm(1.0))
    );
    assert_eq!(
        session.design.tiers[6].constraint,
        MeetConstraint::ScaleReference(0.0)
    );
    assert!((session.design.solve().unwrap()[6].mast - before[6].mast).abs() < 1e-9);
    assert!(!session.history.can_undo());
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(
        session.design.tiers[6].constraint,
        MeetConstraint::ScaleReference(0.8)
    );
}

#[test]
fn explicit_pins_replace_even_a_matching_placeholder_and_never_merge() {
    let mut session = brilliant_session();
    session.design.tiers[6].name = "C2".to_string();
    with_target(&mut session, 6, TierTarget::DepthMm(3.2));
    let outcome = session.pin_tier(6, 0.0).unwrap().unwrap();
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(
        outcome.replaced,
        Some(DepthRule::Target(TierTarget::DepthMm(3.2)))
    );
    assert_eq!(session.pin_tier(6, 0.0).unwrap(), None);
    assert_eq!(session.pin_tier(6, 0.7).unwrap().unwrap().replaced, None);
    assert_eq!(session.pin_tier(6, 0.8).unwrap().unwrap().replaced, None);
    for expected in [0.7, 0.0] {
        assert!(session.undo().unwrap().is_some());
        assert_eq!(
            session.design.tiers[6].constraint,
            MeetConstraint::ScaleReference(expected)
        );
        assert_eq!(session.design.tier_target(6), None);
    }
    session.undo().unwrap();
    assert_eq!(
        session.design.tier_target(6),
        Some(TierTarget::DepthMm(3.2))
    );
    let pin = session.pin_tier(6, 0.8123).unwrap().unwrap();
    assert_eq!(
        crate::manipulate::text::pin_toast(&session.design, 6, 0.8123, pin.replaced.as_ref()),
        "Pinned C2 at 0.8123 (was: cut to depth 3.20 mm)"
    );
}

#[test]
fn invalid_pins_leave_the_rule_and_session_untouched() {
    let mut session = brilliant_session();
    with_target(&mut session, 6, TierTarget::DepthMm(1.0));
    for (index, mast) in [
        (8, 0.8),
        (6, f64::NAN),
        (6, f64::INFINITY),
        (6, f64::NEG_INFINITY),
    ] {
        assert_eq!(session.pin_tier(index, mast).unwrap(), None);
        assert_eq!(session.pin_tier_mast(index, mast, ms(0)).unwrap(), None);
    }
    assert_eq!(session.current_generation(), 0);
    assert!(!session.history.can_undo());
    assert_eq!(
        session.design.tier_target(6),
        Some(TierTarget::DepthMm(1.0))
    );
    assert_eq!(
        session.design.tiers[6].constraint,
        MeetConstraint::ScaleReference(0.0)
    );
}

#[test]
fn pinning_a_flat_mast_of_a_concave_design_recomputes_its_tools() {
    let mut session = EditorSession::fresh();
    session.design = Design::concave_fixture();
    let tier = session
        .design
        .tiers
        .iter()
        .position(|tier| (tier.angle_deg + 42.0).abs() < 1e-9)
        .expect("the fixture has a -42 degree pavilion tier");
    let solved = session.design.solve().expect("the fixture solves");
    let (before, _) = session
        .design
        .concave_tools_from_solved(&solved)
        .expect("the tools resolve");
    assert_ne!(before, [] as [ToolPrimitive; 0]);

    let pinned = session
        .pin_tier_mast(tier, solved[tier].mast * 0.95, Duration::ZERO)
        .expect("the pin applies");
    assert!(pinned.is_some());

    let solved_after = session.design.solve().expect("the pinned design solves");
    let (after, _) = session
        .design
        .concave_tools_from_solved(&solved_after)
        .expect("the tools resolve");
    assert_eq!(after.len(), before.len());
    assert_ne!(after, before, "the tools follow the moved flat stone");
}
