//! Adopting one, selected or all stated depth rules.

use super::*;
use crate::{
    adoption::{AdoptionBaseline, adopt_all_targets, adoptable},
    test_support::{brilliant_session, girdle_main_corner, with_target},
};
use pleochroma::geometry::meet_solver::SolveStrategy;
use pleochroma_cut_core::{EditRefusal, TierTarget};

/// C1, C2 and C3 (crown) and P1 (the pavilion's only tier), all pinned to a depth; C1, C2 and
/// P1 with a meet their file stated.
fn session_with_imported_tiers() -> EditorSession {
    let mut session = fresh_session();
    for (name, angle_deg, mast, stated) in [
        ("C1", 41.0, 0.5, true),
        ("C2", 30.0, 0.4, true),
        ("C3", 20.0, 0.3, false),
        ("P1", -41.0, 0.9, true),
    ] {
        let mut added = tier(name, angle_deg, MeetConstraint::ScaleReference(mast));
        if stated {
            added.imported_meet = Some(MeetConstraint::MeetExisting);
        }
        session.design.tiers.push(added);
    }
    session.design.ensure_tier_ids();
    session
}

/// Which tiers of the session are pinned to a depth, in tier order.
fn pinned(session: &EditorSession) -> Vec<bool> {
    session
        .design
        .tiers
        .iter()
        .map(|tier| matches!(tier.constraint, MeetConstraint::ScaleReference(_)))
        .collect()
}

#[test]
fn adopt_switches_only_tiers_with_an_imported_meet() {
    let mut session = session_with_imported_tiers();
    // C3 has no meet its file stated.
    session.multi_selected.insert(2);
    assert_eq!(session.adopt_selected_imported_meets().unwrap(), 0);
    // C1 and C2 switch and C3 keeps the crown's depth. P1 is the pavilion's only tier, so it
    // stays pinned and is not counted.
    assert_eq!(session.adopt_all_imported_meets().unwrap(), 2);
    assert_eq!(pinned(&session), [false, false, true, true]);
    assert_eq!(
        session.design.tiers[0].constraint,
        MeetConstraint::MeetExisting
    );
}

#[test]
fn adopt_all_leaves_the_first_pinned_tier_of_a_block_it_would_empty() {
    let mut session = session_with_imported_tiers();
    // Without C3 every pinned crown tier has a meet to adopt.
    session.remove_tier(2).unwrap();
    assert_eq!(session.adopt_all_imported_meets().unwrap(), 1);
    assert_eq!(pinned(&session), [true, false, true]);
    // Only the depths the blocks keep are left: a second Adopt All says so and changes nothing.
    let refused = session
        .adopt_all_imported_meets()
        .expect_err("only the kept depths are left");
    assert_eq!(refused.reason, EditRefusal::LastFixedDepth);
    assert_eq!(
        refused.to_string(),
        "Nothing is adopted: C1 and P1 are the only fixed depths of their blocks, and every \
         block needs one."
    );
    assert_eq!(pinned(&session), [true, false, true]);
}

#[test]
fn a_rows_adopt_is_refused_on_the_last_pinned_tier_of_its_block() {
    let mut session = session_with_imported_tiers();
    let refused = session
        .adopt_imported_meet(3)
        .expect_err("the pavilion would lose its only depth");
    assert_eq!(refused.reason, EditRefusal::LastFixedDepth);
    assert_eq!(
        refused.to_string(),
        "P1 stays pinned: it is the only fixed depth of the pavilion, and every block needs \
         one. To adopt it, pin another pavilion tier to a depth first."
    );
    assert_eq!(pinned(&session), [true, true, true, true]);
    // C1 adopts: C2 and C3 stay pinned.
    assert!(session.adopt_imported_meet(0).unwrap());
    assert_eq!(pinned(&session), [false, true, true, true]);
    // Nothing to adopt: a tier that follows its meet, one without a meet, one that is not there.
    assert!(!session.adopt_imported_meet(0).unwrap());
    assert!(!session.adopt_imported_meet(2).unwrap());
    assert!(!session.adopt_imported_meet(9).unwrap());
}

#[test]
fn adopting_a_target_tier_clears_the_target_and_the_meet_takes_effect() {
    let mut session = brilliant_session();
    with_target(&mut session, 6, TierTarget::DepthMm(1.0));
    let meet = named(&["Girdle", "Pavilion Main"]);
    session.design.tiers[6].imported_meet = Some(meet.clone());
    let before = session.design.solve().unwrap();
    assert!(adoptable(&session.design)[6]);
    assert!(session.adopt_imported_meet(6).unwrap());
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(session.design.tiers[6].constraint, meet);
    assert!(!adoptable(&session.design)[6]);
    let after = session.design.solve().unwrap();
    for row in [&before[6], &after[6]] {
        assert!(!matches!(row.strategy, SolveStrategy::Failed));
        assert!(row.mast.is_finite());
    }
    assert!((after[6].mast - before[6].mast).abs() > 1e-9);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(
        session.design.tier_target(6),
        Some(TierTarget::DepthMm(1.0))
    );
    assert_eq!(
        session.design.tiers[6].constraint,
        MeetConstraint::ScaleReference(0.0)
    );
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(session.design.tiers[6].constraint, meet);
}

#[test]
fn adopting_a_picked_tier_clears_the_pick_in_the_same_step() {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    assert!(session.pick_meet_corner(6, &corner).unwrap().is_some());
    let prior = session.design.tiers[6].constraint.clone();
    session.design.tiers[6].imported_meet = Some(MeetConstraint::MeetExisting);
    assert!(session.adopt_imported_meet(6).unwrap());
    assert_eq!(session.design.tier_meet_pick(6), None);
    assert_eq!(
        session.design.tiers[6].constraint,
        MeetConstraint::MeetExisting
    );
    session.undo().unwrap();
    assert_eq!(session.design.tier_meet_pick(6), Some(&corner.pick));
    assert_eq!(session.design.tiers[6].constraint, prior);
    session.redo().unwrap();
    assert_eq!(session.design.tier_meet_pick(6), None);
    assert_eq!(
        session.design.tiers[6].constraint,
        MeetConstraint::MeetExisting
    );
}

#[test]
fn mixed_adoption_counts_tiers_and_restores_every_rule_across_scopes() {
    for selected in [true, false] {
        let mut session = brilliant_session();
        let corner = girdle_main_corner(&session);
        assert!(session.pick_meet_corner(6, &corner).unwrap().is_some());
        with_target(&mut session, 3, TierTarget::DepthMm(1.0));
        session.design.tiers[3].imported_meet = Some(MeetConstraint::ScaleReference(0.0));
        session.design.tiers[6].imported_meet = Some(MeetConstraint::MeetExisting);
        session.design.tiers[2].imported_meet = Some(MeetConstraint::ScaleReference(0.55));
        session.multi_selected.extend([3, 6]);
        let before = session.design.clone();
        let generation = session.current_generation();
        let baseline =
            AdoptionBaseline::capture(&before, selected.then_some(&session.multi_selected));
        assert!(adoptable(&before)[3]);
        assert!(adoptable(&before)[6]);
        if selected {
            assert_eq!(session.adopt_selected_imported_meets().unwrap(), 2);
            assert_eq!(session.design.tiers[2], before.tiers[2]);
        } else {
            assert_eq!(session.adopt_all_imported_meets().unwrap(), 3);
            assert_eq!(
                session.design.tiers[2].constraint,
                MeetConstraint::ScaleReference(0.55)
            );
        }
        assert_eq!(session.current_generation(), generation + 1);
        assert_eq!(session.design.tier_meet_pick(6), None);
        assert_eq!(session.design.tier_target(3), None);
        assert_eq!(
            session.design.tiers[3].constraint,
            MeetConstraint::ScaleReference(0.0)
        );
        assert_eq!(
            session.design.tiers[6].constraint,
            MeetConstraint::MeetExisting
        );
        let after = session.design.tiers.clone();
        let report = baseline.report(&session.design, &[]).unwrap();
        assert_eq!(report.unpinned, 2);
        assert_eq!(report.shifts.len(), usize::from(!selected));
        assert!(!adoptable(&session.design)[3]);
        assert!(!adoptable(&session.design)[6]);
        session.undo().unwrap();
        assert_eq!(session.design.tiers, before.tiers);
        assert_eq!(session.design.tier_ids, before.tier_ids);
        assert_eq!(session.design.tier_targets, before.tier_targets);
        assert_eq!(session.design.tier_meet_pick(6), Some(&corner.pick));
        assert_eq!(baseline.report(&session.design, &[]), None);
        session.redo().unwrap();
        assert_eq!(session.design.tiers, after);
        assert_eq!(session.design.tier_meet_pick(6), None);
        assert_eq!(session.design.tier_target(3), None);
        assert_eq!(baseline.report(&session.design, &[]), Some(report));
    }
}

#[test]
fn an_explicit_adopt_can_drop_only_the_pick_while_plain_text_edits_keep_it_dormant() {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    assert!(session.pick_meet_corner(6, &corner).unwrap().is_some());
    let stated = session.design.tiers[6].constraint.clone();
    session
        .apply(Edit::SetConstraint {
            index: 6,
            constraint: MeetConstraint::MeetExisting,
        })
        .unwrap();
    assert_eq!(session.design.tier_meet_pick(6), Some(&corner.pick));
    assert_eq!(session.adopt_all_imported_meets().unwrap(), 0);
    assert_eq!(session.design.tier_meet_pick(6), Some(&corner.pick));
    session.undo().unwrap();
    session.design.tiers[6].imported_meet = Some(stated.clone());
    assert!(adoptable(&session.design)[6]);
    assert!(session.adopt_imported_meet(6).unwrap());
    assert_eq!(session.design.tier_meet_pick(6), None);
    assert_eq!(session.design.tiers[6].constraint, stated);
    assert!(!adoptable(&session.design)[6]);
    session.undo().unwrap();
    assert_eq!(session.design.tier_meet_pick(6), Some(&corner.pick));
}

#[test]
fn a_last_target_over_a_raw_meet_is_protected_in_every_scope() {
    let mut session = session_with_two_tiers();
    with_target(&mut session, 0, TierTarget::DepthMm(1.0));
    session.design.tiers[0].constraint = named(&["P1"]);
    session.multi_selected.insert(0);
    let before = session.design.clone();
    let next = before.peek_next_tier_id();
    assert!(!adoptable(&before)[0]);
    assert_eq!(
        session.adopt_imported_meet(0).unwrap_err().reason,
        EditRefusal::LastFixedDepth
    );
    assert_eq!(
        session.adopt_selected_imported_meets().unwrap_err().reason,
        EditRefusal::LastFixedDepth
    );
    assert_eq!(
        session.adopt_all_imported_meets().unwrap_err().reason,
        EditRefusal::LastFixedDepth
    );
    assert_eq!(session.design.tiers, before.tiers);
    assert_eq!(session.design.tier_targets, before.tier_targets);
    assert_eq!(session.design.tier_ids, before.tier_ids);
    assert_eq!(session.design.peek_next_tier_id(), next);
    assert_eq!(session.multi_selected, BTreeSet::from([0]));
    assert_eq!(session.current_generation(), 0);
    assert!(!session.history.can_undo());
    assert!(!session.history.can_redo());
}

#[test]
fn a_new_scale_replaces_the_last_target_only_when_it_is_in_scope() {
    let mut session = session_with_imported_tiers();
    with_target(&mut session, 0, TierTarget::DepthMm(1.0));
    session.design.tiers[1].constraint = MeetConstraint::MeetExisting;
    session.design.tiers[1].imported_meet = Some(MeetConstraint::ScaleReference(0.8));
    session.design.tiers[2].constraint = MeetConstraint::MeetExisting;
    session.multi_selected.insert(0);
    assert!(!adoptable(&session.design)[0]);
    assert!(session.adopt_selected_imported_meets().is_err());
    session.multi_selected.insert(1);
    assert_eq!(session.adopt_selected_imported_meets().unwrap(), 2);
    assert_eq!(session.design.tier_target(0), None);
    assert_eq!(
        session.design.tiers[0].constraint,
        MeetConstraint::MeetExisting
    );
    assert_eq!(
        session.design.tiers[1].constraint,
        MeetConstraint::ScaleReference(0.8)
    );
    session.undo().unwrap();
    assert_eq!(
        session.design.tier_target(0),
        Some(TierTarget::DepthMm(1.0))
    );
    assert_eq!(
        session.design.tiers[1].constraint,
        MeetConstraint::MeetExisting
    );
}

/// The row of the tier called `name`.
fn tier_named(session: &EditorSession, name: &str) -> usize {
    session
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == name)
        .unwrap_or_else(|| panic!("no tier is called {name:?}"))
}

/// The imported design of the adopt lesson's walk: the Rich Teaching Design with a Star tier
/// added, and Crown Main, Star and Pavilion Main carrying the meet their file stated.
fn imported_walk_session() -> EditorSession {
    let mut session = EditorSession::from_template(crate::guide::lesson_start_spec(5), 5);
    let crown = tier_named(&session, "Crown Main");
    let mut star = session.design.tiers[crown].clone();
    star.name = "Star".to_owned();
    star.angle_deg = 27.0;
    let index = session.design.tiers.len();
    session.apply(Edit::AddTier { index, tier: star }).unwrap();
    for name in ["Crown Main", "Star", "Pavilion Main"] {
        let row = tier_named(&session, name);
        session.design.tiers[row].imported_meet =
            Some(MeetConstraint::MeetNamed(vec!["Girdle".to_owned()]));
    }
    session
}

#[test]
fn adopt_all_switches_exactly_the_rows_adopt_all_targets_names() {
    let mut session = imported_walk_session();
    let before = session.design.clone();
    let targets = adopt_all_targets(&before, None);
    assert_eq!(
        targets,
        [
            tier_named(&session, "Crown Main"),
            tier_named(&session, "Star")
        ],
        "the crown's two tiers with a meet switch; the Table and the pavilion stay pinned"
    );
    let switched = session.adopt_all_imported_meets().expect("the meets adopt");
    assert_eq!(switched, targets.len());
    assert_eq!(switched, 2);
    assert!(
        adopt_all_targets(&session.design, None).is_empty(),
        "no tier is left to adopt"
    );
}
