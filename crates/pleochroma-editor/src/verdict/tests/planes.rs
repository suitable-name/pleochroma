//! Tests for a fix that removes a tier: a stone whose live planes move while its facet
//! counts and figures do not is not the same stone.

use super::{
    design_with,
    fixes::{apply, position_of, session_of},
    tier,
};
use crate::{
    manipulate::dependents::remove_tiers_edit,
    retarget::validity::analyze,
    verdict::{FixAction, fix::same_stone, plan_fix},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::Design;

/// A block-preform stone under a solver box that is wider than the block: a "Girdle" ring
/// (walls at 1.2), a flat "Culet" at 1.2, two 40-degree pavilion mains ("Left", "Right") and
/// a shallow "Ghost" facet at -15 degrees. "Ghost" only reaches the uncarved block, where it
/// cuts the corner of "Right" and the culet, and stays below the block's underside, so it is
/// cut away in the stone. "Leaf", cut to meet "Ghost" by name, lands on that corner (mast
/// 0.9655); removing "Ghost" turns "Leaf" into a plain meet, which falls back to the rank-1
/// corner (the second-highest level): the corner on the Girdle ring's wall at x = -1.2, at
/// mast 1.1033. Both stones keep the same live facets and the same table and girdle figures.
fn leaf_meeting_a_cut_away_tier() -> Design {
    design_with(vec![
        tier(
            "Girdle",
            90.0,
            MeetConstraint::ScaleReference(1.2),
            &[0.0, 24.0, 48.0, 72.0],
        ),
        tier("Culet", -0.0, MeetConstraint::ScaleReference(1.2), &[]),
        tier("Left", -40.0, MeetConstraint::ScaleReference(1.4), &[48.0]),
        tier("Right", -40.0, MeetConstraint::ScaleReference(1.4), &[0.0]),
        tier(
            "Ghost",
            -15.0,
            MeetConstraint::ScaleReference(1.352_684),
            &[0.0],
        ),
        tier(
            "Leaf",
            -15.0,
            MeetConstraint::MeetNamed(vec!["Ghost".to_string()]),
            &[48.0],
        ),
    ])
}

#[test]
fn a_tier_whose_live_planes_moved_is_not_the_same_stone() {
    let design = leaf_meeting_a_cut_away_tier();
    let ghost = position_of(&design, "Ghost");
    let leaf = position_of(&design, "Leaf");
    let before = analyze(&design, false).expect("the original stone closes");
    assert_eq!(before.facets.tiers[ghost].alive, 0, "Ghost is cut away");
    assert_eq!(before.facets.tiers[leaf].alive, 1, "Leaf is live before");
    // Removing "Ghost" is the edit the fix plans, applied through the session.
    let edit = remove_tiers_edit(&design, &[ghost]).expect("Ghost can be removed");
    let mut session = session_of(design);
    apply(&mut session, edit);
    let after = analyze(&session.design, false).expect("the remaining stone closes");
    let leaf_after = position_of(&session.design, "Leaf");
    assert_eq!(
        after.facets.tiers[leaf_after].alive, 1,
        "Leaf is live after"
    );
    // The tiers that stay have the same live facet counts...
    let kept_before: Vec<usize> = before
        .facets
        .tiers
        .iter()
        .enumerate()
        .filter(|&(index, _)| index != ghost)
        .map(|(_, facets)| facets.alive)
        .collect();
    let kept_after: Vec<usize> = after
        .facets
        .tiers
        .iter()
        .map(|facets| facets.alive)
        .collect();
    assert_eq!(kept_before, kept_after);
    // ...and the same table and girdle figures.
    let figure = |was: Option<f64>, now: Option<f64>, what: &str| {
        let (was, now) = (was.expect(what), now.expect(what));
        assert!((was - now).abs() <= 1e-6, "{what}: {was} vs {now}");
    };
    figure(
        before.table_percent,
        after.table_percent,
        "the table figure",
    );
    figure(
        before.girdle_percent,
        after.girdle_percent,
        "the girdle figure",
    );
    // "Leaf"'s plane moved all the same.
    assert_ne!(before.solved[leaf].mast, after.solved[leaf_after].mast);
    assert!(!same_stone(&before, &after, Some(ghost)));
}

#[test]
fn removing_a_cut_away_tier_is_refused_when_a_tier_that_met_it_moves() {
    let design = leaf_meeting_a_cut_away_tier();
    let ghost = position_of(&design, "Ghost");
    let leaf = position_of(&design, "Leaf");
    let before = analyze(&design, false).expect("the original stone closes");
    assert_eq!(before.facets.tiers[ghost].alive, 0, "Ghost is cut away");
    assert_eq!(before.facets.tiers[leaf].alive, 1, "Leaf is live before");
    // Precondition: dropping the name "Ghost" really moves "Leaf"'s live plane.
    let edit = remove_tiers_edit(&design, &[ghost]).expect("Ghost can be removed");
    let mut session = session_of(design.clone());
    apply(&mut session, edit);
    let after = analyze(&session.design, false).expect("the remaining stone closes");
    let leaf_after = position_of(&session.design, "Leaf");
    assert_eq!(
        after.facets.tiers[leaf_after].alive, 1,
        "Leaf is live after"
    );
    assert_ne!(
        before.solved[leaf].mast, after.solved[leaf_after].mast,
        "Leaf's plane moved on removal"
    );
    let refusal = plan_fix(&design, &FixAction::RemoveVanished { tier: ghost }, 1.62)
        .expect_err("Leaf moves when Ghost is removed");
    assert!(
        refusal.contains("Removing the cut-away facets of Ghost would move Leaf,"),
        "{refusal}"
    );
}
