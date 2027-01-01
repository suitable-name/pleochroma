//! Tests for the verdict's fixes: every fix gives the edit it promises as ONE undo step.
//! The fixtures it shares live in `tests.rs`.

use super::{deep_and_table, design_with, tier};
use crate::{
    manipulate::dependents::remove_tiers_edit,
    retarget::validity::analyze,
    session::{EditorSession, SessionEditError},
    test_support::{LOWER_GIRDLE, brilliant_session, girdle_main_corner, named},
    verdict::{
        FixAction,
        fix::{partial_removal_edit, vanished_positions_in},
        gather, plan_fix,
    },
};
use pleochroma::geometry::meet_solver::{MeetConstraint, MeetNameResolver, TokenResolution};
use pleochroma_cut_core::{Design, Edit, History, PreformSpec, manufacturability::check_cut_order};
use std::{collections::BTreeSet, ops::Range};

pub(super) fn session_of(design: Design) -> EditorSession {
    EditorSession::with_history(design, History::new())
}

/// Applies `edit` through the session, the way the desktop applies a fix.
pub(super) fn apply(session: &mut EditorSession, edit: Edit) {
    session
        .try_apply(edit)
        .map_err(|error| error.to_string())
        .expect("the planned edit applies");
}

pub(super) fn position_of(design: &Design, name: &str) -> usize {
    design
        .tiers
        .iter()
        .position(|tier| tier.name == name)
        .unwrap_or_else(|| panic!("no tier named {name}"))
}

// ---------------------------------------------------------------------------------------
// Fixes
// ---------------------------------------------------------------------------------------

#[test]
fn removing_a_fully_cut_away_tier_is_one_undo_step_and_leaves_the_stone_alone() {
    let design = deep_and_table();
    let before = analyze(&design, false).expect("closes");
    let plan = plan_fix(&design, &FixAction::RemoveVanished { tier: 0 }, 1.62).expect("plans");
    assert_eq!(plan.edit, Edit::RemoveTier { index: 0 });
    assert!(plan.message.starts_with("Removed Deep"), "{}", plan.message);
    // The message names what the check establishes, not a cause it never establishes.
    assert!(
        plan.message.contains("did not reach the stone's surface"),
        "{}",
        plan.message
    );
    assert!(!plan.message.contains("later tier"), "{}", plan.message);

    let mut session = session_of(design);
    apply(&mut session, plan.edit);
    assert_eq!(session.design.tiers.len(), 1);
    assert_eq!(session.design.tiers[0].name, "T");
    assert_eq!(session.history.len_undo(), 1, "one undo step");
    // The stone is the same.
    let after = analyze(&session.design, false).expect("still closes");
    match (before.table_percent, after.table_percent) {
        (Some(was), Some(now)) => assert!((was - now).abs() < 1e-6, "table {was} % became {now} %"),
        (None, None) => {}
        other => panic!("the table figure changed: {other:?}"),
    }
    session.undo().expect("undoes");
    assert_eq!(session.design.tiers.len(), 2);
    assert_eq!(session.design.tiers[0].name, "Deep");
}

#[test]
fn removing_a_tier_other_tiers_meet_clears_their_reference_in_the_same_step() {
    let mut design = deep_and_table();
    design.tiers.push(tier(
        "Z",
        20.0,
        MeetConstraint::MeetNamed(vec!["Deep".to_string()]),
        &[0.0, 24.0, 48.0, 72.0],
    ));
    design.ensure_tier_ids();
    let original = design.clone();
    let edit = remove_tiers_edit(&design, &[0]).expect("the active reference can be cleared");
    let Edit::Batch(steps) = &edit else {
        panic!("a tier with dependants is removed in a batch: {edit:?}");
    };
    assert_eq!(steps.last(), Some(&Edit::RemoveTier { index: 0 }));
    let mut session = session_of(design);
    apply(&mut session, edit);
    assert_eq!(session.history.len_undo(), 1, "one undo step");
    assert_eq!(session.design.tiers.len(), 2);
    let z = session
        .design
        .tiers
        .iter()
        .find(|tier| tier.name == "Z")
        .expect("Z stays");
    assert_eq!(z.constraint, MeetConstraint::MeetExisting);
    session.undo().expect("undoes").expect("one undo step");
    assert_eq!(session.design.tiers, original.tiers);
    assert_eq!(session.design.tier_ids, original.tier_ids);
}

#[test]
fn removing_a_vanished_tier_clears_the_tables_dormant_meet_in_one_step() {
    let mut design = deep_and_table();
    design.tiers[1].imported_meet = Some(named(&["Deep"]));
    design.tiers[1].original_notes = Some("Imported table".to_string());
    let original = design.clone();
    let before = analyze(&original, false).expect("the original stone closes");
    assert_eq!(before.facets.tiers[0].alive, 0);
    assert_eq!(before.facets.tiers[1].alive, 1);

    let mut session = session_of(design);
    let plan = plan_fix(
        &session.design,
        &FixAction::RemoveVanished { tier: 0 },
        1.62,
    )
    .expect("the pinned table only needs its imported meet rewritten");
    assert!(matches!(
        &plan.edit,
        Edit::Batch(steps)
            if matches!(steps.as_slice(), [
                Edit::ModifyTier { index: 1, .. },
                Edit::RemoveTier { index: 0 },
            ])
    ));

    let mut table = original.tiers[1].clone();
    table.imported_meet = Some(MeetConstraint::MeetExisting);
    apply(&mut session, plan.edit);
    assert_eq!(session.design.tiers, std::slice::from_ref(&table));
    assert_eq!(session.design.tier_ids, [original.tier_ids[1]]);
    assert_eq!(session.history.len_undo(), 1);
    let after = analyze(&session.design, false).expect("the same closed stone remains");
    assert_eq!(after.facets.tiers[0].alive, 1);
    assert_eq!(after.table_percent, before.table_percent);
    let vanished = &before.ranges[0];
    let expected_planes = [
        &before.planes[..vanished.start],
        &before.planes[vanished.end..],
    ]
    .concat();
    assert_eq!(after.planes, expected_planes);

    session.undo().expect("undoes").expect("one undo step");
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert!(!session.history.can_undo());
    session.redo().expect("redoes").expect("one redo step");
    assert_eq!(session.design.tiers, [table]);
    assert_eq!(session.design.tier_ids, [original.tier_ids[1]]);
    assert!(!session.history.can_redo());
}

#[test]
fn removing_a_vanished_tier_keeps_other_imported_names() {
    let mut design = deep_and_table();
    design.tiers[1].imported_meet = Some(named(&["Deep-Rim", "Rim", "Future"]));
    design.tiers.push(tier(
        "Rim",
        90.0,
        MeetConstraint::ScaleReference(0.3),
        &[0.0, 24.0, 48.0, 72.0],
    ));
    design.ensure_tier_ids();
    assert_eq!(
        resolve(&design, "Deep-Rim"),
        TokenResolution::Tiers(vec![0, 2])
    );
    let original = design.clone();
    let mut session = session_of(design);
    let plan = plan_fix(
        &session.design,
        &FixAction::RemoveVanished { tier: 0 },
        1.62,
    )
    .expect("the remaining imported names retain their meanings");

    let mut expected = original.tiers[1..].to_vec();
    expected[0].imported_meet = Some(named(&["Rim", "Future"]));
    apply(&mut session, plan.edit);
    assert_eq!(session.design.tiers, expected);
    assert_eq!(session.design.tier_ids, original.tier_ids[1..]);
    assert_eq!(
        resolve(&session.design, "Rim"),
        TokenResolution::Tiers(vec![1])
    );
    assert_eq!(
        resolve(&session.design, "Future"),
        TokenResolution::Unresolved
    );
    assert_eq!(session.history.len_undo(), 1);
    session.undo().expect("undoes").expect("one undo step");
    assert_eq!(session.design.tiers, original.tiers);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    session.redo().expect("redoes").expect("one redo step");
    assert_eq!(session.design.tiers, expected);
    assert_eq!(session.design.tier_ids, original.tier_ids[1..]);
}

#[test]
fn removing_a_vanished_tier_keeps_a_real_pick_between_surviving_tiers() {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .expect("the lower girdle can pick this corner")
        .expect("the first pick makes an edit");
    apply(
        &mut session,
        Edit::AddTier {
            index: 0,
            tier: tier(
                "Deep",
                30.0,
                MeetConstraint::ScaleReference(10.0),
                &[0.0, 24.0, 48.0, 72.0],
            ),
        },
    );
    let table = position_of(&session.design, "Table");
    session.design.tiers[table].imported_meet = Some(named(&["Deep"]));
    let original = session.design.clone();

    let mut session = session_of(session.design);
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE + 1),
        Some(&corner.pick)
    );
    let plan = plan_fix(
        &session.design,
        &FixAction::RemoveVanished { tier: 0 },
        1.62,
    )
    .expect("the vanished tier is unrelated to the picked corner");
    apply(&mut session, plan.edit);
    assert_eq!(
        session.design.tiers[table - 1].imported_meet,
        Some(MeetConstraint::MeetExisting)
    );
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE),
        Some(&corner.pick)
    );
    assert_eq!(session.design.tier_ids, original.tier_ids[1..]);
    assert_eq!(session.history.len_undo(), 1);
    session.undo().expect("undoes").expect("one undo step");
    assert_eq!(session.design, original);
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE + 1),
        Some(&corner.pick)
    );
    session.redo().expect("redoes").expect("one redo step");
    assert_eq!(
        session.design.tier_meet_pick(LOWER_GIRDLE),
        Some(&corner.pick)
    );
}

fn resolve(design: &Design, token: &str) -> TokenResolution {
    MeetNameResolver::new(&design.meet_tier_inputs()).resolve_token(token)
}

#[test]
fn removing_a_vanished_tier_refuses_a_compound_that_would_rebind() {
    let mut design = deep_and_table();
    design.tiers[1].imported_meet = Some(named(&["Deep-Rim-Side"]));
    for (name, index) in [("Rim", 0.0), ("Side", 24.0), ("Rim-Side", 48.0)] {
        design.tiers.push(tier(
            name,
            90.0,
            MeetConstraint::ScaleReference(0.9),
            &[index],
        ));
    }
    design.ensure_tier_ids();
    assert_eq!(
        resolve(&design, "Deep-Rim-Side"),
        TokenResolution::Tiers(vec![0, 2, 3])
    );
    assert_eq!(
        resolve(&design, "Rim-Side"),
        TokenResolution::Tiers(vec![4])
    );
    let original = design.clone();
    let session = session_of(design);
    let refusal = plan_fix(
        &session.design,
        &FixAction::RemoveVanished { tier: 0 },
        1.62,
    )
    .expect_err("the surviving compound would name the unrelated Rim-Side tier");
    assert!(refusal.contains("'Rim-Side'"), "{refusal}");
    assert!(refusal.contains("could change meaning"), "{refusal}");
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert!(!session.history.can_undo());
}

#[test]
fn removing_a_vanished_tier_checks_the_sessions_relation_refusal() {
    let mut design = deep_and_table();
    design.tiers.extend([
        tier("Driver", 40.0, MeetConstraint::ScaleReference(2.0), &[0.0]),
        tier(
            "Follower",
            35.0,
            MeetConstraint::ScaleReference(2.0),
            &[24.0],
        ),
    ]);
    design.ensure_tier_ids();
    let mut session = session_of(design);
    session
        .set_tier_relation(3, "Driver - 5")
        .expect("a valid relation");
    // Simulate an inconsistent stored schedule whose follower would be flat on delivery.
    session.design.tiers[2].angle_deg = 5.0;
    let original = session.design.clone();
    let before = analyze(&original, false).expect("the stored planes still enclose a stone");
    assert_eq!(before.facets.tiers[0].alive, 0);
    let mut raw = original.clone();
    raw.apply_edit(Edit::RemoveTier { index: 0 })
        .expect("the raw removal succeeds");
    let after = analyze(&raw, false).expect("the raw removal leaves a closed stone");
    assert_eq!(after.facets.tiers[0].alive, before.facets.tiers[1].alive);

    let checked = session
        .try_apply(Edit::RemoveTier { index: 0 })
        .expect_err("the editor would refuse this relation");
    assert!(matches!(checked, SessionEditError::Relation(_)));
    let refusal = plan_fix(
        &session.design,
        &FixAction::RemoveVanished { tier: 0 },
        1.62,
    )
    .expect_err("planning must see the editor's refusal");
    assert_eq!(refusal, checked.to_string());
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert_eq!(
        session.history.len_undo(),
        1,
        "only setting the relation was recorded"
    );
}

#[test]
fn removing_does_nothing_for_a_tier_that_is_not_cut_away() {
    let design = deep_and_table();
    let refusal = plan_fix(&design, &FixAction::RemoveVanished { tier: 1 }, 1.62)
        .expect_err("the table is fine");
    assert!(refusal.contains("reaches the stone's surface"), "{refusal}");
    let stale = plan_fix(&design, &FixAction::RemoveVanished { tier: 9 }, 1.62)
        .expect_err("the tier is already gone");
    assert!(stale.contains("design changed"), "{stale}");
}

#[test]
fn removing_one_vanished_facet_keeps_the_tier_and_its_imported_references() {
    let mut design = design_with(vec![
        tier(
            "Rim",
            90.0,
            MeetConstraint::ScaleReference(0.4),
            &[0.0, 24.0, 48.0, 72.0],
        ),
        // The parallel, deeper cut hides the first wall of Rim.
        tier("Cutter", 90.0, MeetConstraint::ScaleReference(0.3), &[0.0]),
    ]);
    design.tiers[0].detached = vec![0.0, 24.0];
    design.tiers[1].imported_meet = Some(named(&["Rim"]));
    let before = analyze(&design, false).expect("the original stone closes");
    assert_eq!(before.facets.tiers[0].alive, 3);
    assert_eq!(before.facets.tiers[0].total, 4);
    let solved = design.solve().expect("the design solves");
    assert!(
        gather(&design, Some(&solved), 1.62, None)
            .partial_vanish_fixable
            .contains(&0),
        "the cut-away entry can be told apart, so the verdict offers the partial removal"
    );
    let original = design.clone();

    let mut session = session_of(design);
    let plan = plan_fix(
        &session.design,
        &FixAction::RemoveVanished { tier: 0 },
        1.62,
    )
    .expect("the deeper parallel cut leaves the other facets on the stone");
    assert_eq!(
        plan.edit,
        Edit::SetIndices {
            index: 0,
            indices: vec![24.0, 48.0, 72.0],
            detached: vec![24.0],
        }
    );

    apply(&mut session, plan.edit);
    assert_eq!(session.design.tiers[1], original.tiers[1]);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert_eq!(
        resolve(&session.design, "Rim"),
        TokenResolution::Tiers(vec![0])
    );
    let after = analyze(&session.design, false).expect("the same closed stone remains");
    assert_eq!(after.facets.tiers[0].alive, 3);
    assert_eq!(after.facets.tiers[0].total, 3);
    assert_eq!(session.history.len_undo(), 1);
    session.undo().expect("undoes").expect("one undo step");
    assert_eq!(session.design.tiers, original.tiers);
    assert_eq!(session.design.tier_ids, original.tier_ids);
}

#[test]
fn partly_cut_away_entries_are_found_from_the_plane_ranges() {
    let design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 24.0, 48.0, 72.0],
    )]);
    // Spelled out: `[5..9]` reads as an array of nine numbers to clippy.
    let ranges = [Range { start: 5, end: 9 }];
    // Plane 6 (the second entry) is not on the stone.
    let live = BTreeSet::from([5, 7, 8]);
    assert_eq!(
        vanished_positions_in(&design, &ranges, &live, 0),
        Some(vec![1])
    );
    // Everything live, or everything gone: not a partial removal.
    assert_eq!(
        vanished_positions_in(&design, &ranges, &BTreeSet::from([5, 6, 7, 8]), 0),
        None
    );
    assert_eq!(
        vanished_positions_in(&design, &ranges, &BTreeSet::new(), 0),
        None
    );
    // A range that does not match the list (a duplicated plane) cannot be mapped.
    let short = [Range { start: 5, end: 8 }];
    assert_eq!(vanished_positions_in(&design, &short, &live, 0), None);
}

#[test]
fn a_partial_removal_edit_keeps_the_other_positions_and_their_marks() {
    let mut design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 24.0, 48.0, 72.0],
    )]);
    design.tiers[0].detached = vec![24.0, 72.0];
    let edit = partial_removal_edit(&design, 0, &[1]);
    assert_eq!(
        edit,
        Edit::SetIndices {
            index: 0,
            indices: vec![0.0, 48.0, 72.0],
            detached: vec![72.0],
        }
    );
    let mut session = session_of(design);
    apply(&mut session, edit);
    assert_eq!(session.design.tiers[0].indices, vec![0.0, 48.0, 72.0]);
    assert_eq!(session.history.len_undo(), 1);
}

/// "A" meets "B", which is cut after it.
fn out_of_order_pair() -> Design {
    design_with(vec![
        tier(
            "A",
            30.0,
            MeetConstraint::MeetNamed(vec!["B".to_string()]),
            &[0.0, 24.0, 48.0, 72.0],
        ),
        tier(
            "B",
            45.0,
            MeetConstraint::ScaleReference(0.6),
            &[0.0, 24.0, 48.0, 72.0],
        ),
    ])
}

#[test]
fn moving_a_tier_behind_its_target_is_one_undo_step_and_clears_the_warning() {
    let design = out_of_order_pair();
    assert_eq!(check_cut_order(&design).len(), 1);
    let plan = plan_fix(&design, &FixAction::MoveAfter { tier: 0, after: 1 }, 1.62).expect("plans");
    assert_eq!(plan.edit, Edit::MoveTier { from: 0, to: 1 });
    assert_eq!(plan.select, Some(1));
    // The tiers are named `A` and `B`; the message uses the codes the tier table shows.
    let codes = pleochroma_cut_core::compute_tier_labels(&design.tiers);
    let expected = format!("Moved {} to just after {}", codes[0].code, codes[1].code);
    assert!(plan.message.contains(&expected), "{}", plan.message);

    let mut session = session_of(design);
    apply(&mut session, plan.edit);
    assert_eq!(session.design.tiers[0].name, "B");
    assert_eq!(session.design.tiers[1].name, "A");
    let out_of_order = check_cut_order(&session.design);
    assert!(out_of_order.is_empty(), "{out_of_order:?}");
    assert_eq!(session.history.len_undo(), 1, "one undo step");
    session.undo().expect("undoes");
    assert_eq!(session.design.tiers[0].name, "A");
}

#[test]
fn moving_an_over_limit_design_still_blocks_the_fix() {
    use crate::retarget::validity::InvalidReason;
    use pleochroma::geometry::meet_solver::SolveError;

    let mut design = out_of_order_pair();
    design.tiers[0].name = "Star".into();
    design.tiers[0].constraint = MeetConstraint::MeetNamed(vec!["Main".into()]);
    design.tiers[1].name = "Main".into();
    let action = FixAction::MoveAfter { tier: 0, after: 1 };
    let allowed = plan_fix(&design, &action, 1.62).expect("a normal move is safe");
    assert_eq!(allowed.edit, Edit::MoveTier { from: 0, to: 1 });

    // Both orders exceed the cap, so the guard must apply even when there
    // are no measurements of the original stone to compare against.
    design.tiers[1].indices = (0..401).map(f64::from).collect();
    assert_eq!(
        analyze(&design, false).unwrap_err(),
        InvalidReason::Solve(SolveError::TooManyPlanes {
            planes: 411,
            max: 400
        })
    );
    assert_eq!(
        plan_fix(&design, &action, 1.62).unwrap_err(),
        "Moving Star to just after Main cannot be checked. The design exceeds the solver's plane limit. \
         Reduce symmetry or split the design. Reorder the tiers by hand."
    );
}

#[test]
fn moving_refuses_a_stale_position() {
    let design = out_of_order_pair();
    // Moving the other way round is not a move behind the target.
    assert!(plan_fix(&design, &FixAction::MoveAfter { tier: 1, after: 0 }, 1.62).is_err());
    assert!(plan_fix(&design, &FixAction::MoveAfter { tier: 0, after: 7 }, 1.62).is_err());
}

/// "Rim" meets "Core", "Star" meets "Rim" and "Core" is an anchor: moving "Rim" behind "Core"
/// leaves "Star" meeting a tier that is cut after it, so the out-of-order count does not drop.
#[test]
fn moving_refuses_a_move_that_puts_another_tier_out_of_order() {
    let design = design_with(vec![
        tier(
            "Rim",
            30.0,
            MeetConstraint::MeetNamed(vec!["Core".to_string()]),
            &[0.0, 24.0, 48.0, 72.0],
        ),
        tier(
            "Star",
            35.0,
            MeetConstraint::MeetNamed(vec!["Rim".to_string()]),
            &[0.0, 24.0, 48.0, 72.0],
        ),
        tier(
            "Core",
            40.0,
            MeetConstraint::ScaleReference(0.5),
            &[0.0, 24.0, 48.0, 72.0],
        ),
    ]);
    assert_eq!(check_cut_order(&design).len(), 1);
    let mut moved = design.clone();
    moved
        .apply_edit(Edit::MoveTier { from: 0, to: 2 })
        .expect("the move applies");
    assert_eq!(
        check_cut_order(&moved).len(),
        1,
        "Star then meets Rim, which is cut later"
    );
    let refusal = plan_fix(&design, &FixAction::MoveAfter { tier: 0, after: 2 }, 1.62)
        .expect_err("the move leaves another tier out of order");
    assert_eq!(
        refusal,
        "Moving Rim to just after Core would put another tier out of order, so it is not done \
         automatically. Reorder the tiers by hand."
    );
}

/// A crown "Leaf" cut by name to the table while stored before it, beside the crown "Rim" and
/// the crown "Cap" whose plane passes through the table corner where the pavilion mains and
/// "Leaf" meet. Moving "Leaf" behind the table puts "Cap" before it in the cutting order.
fn leaf_meeting_the_table_before_cap() -> Design {
    let sin40 = 40.0_f64.to_radians().sin();
    let cos40 = 40.0_f64.to_radians().cos();
    let sin35 = 35.0_f64.to_radians().sin();
    let cos35 = 35.0_f64.to_radians().cos();
    let pavilion = 0.5;
    let table = 0.4;
    // The half side of the square a 40-degree pavilion of mast 0.5 cuts at the table's height.
    let corner = cos40.mul_add(table, pavilion) / sin40;
    // The "Cap" plane through the table corner (corner, table, corner), where "Leaf" cuts the
    // two pavilion mains there.
    let cap = sin35.mul_add(corner, cos35 * table);
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 4.0), 96, 4, 1.62);
    design.tiers = vec![
        tier("Rim", 30.0, MeetConstraint::ScaleReference(0.5), &[48.0]),
        tier(
            "Leaf",
            30.0,
            MeetConstraint::MeetNamed(vec!["Table".to_string()]),
            &[0.0],
        ),
        tier("Cap", 35.0, MeetConstraint::ScaleReference(cap), &[0.0]),
        tier("Table", 0.0, MeetConstraint::ScaleReference(table), &[]),
        tier(
            "Pav",
            -40.0,
            MeetConstraint::ScaleReference(pavilion),
            &[0.0, 24.0, 48.0, 72.0],
        ),
    ];
    design.ensure_tier_ids();
    design
}

#[test]
fn moving_refuses_a_move_that_leaves_a_tier_without_its_meet_point() {
    let design = leaf_meeting_the_table_before_cap();
    let cut_meets_floating = |design: &Design| -> Vec<usize> {
        let solved = design.solve().expect("the design solves");
        design
            .cut_meets(&solved)
            .expect("the stone closes")
            .floating(design)
            .into_iter()
            .map(|(tier, _)| tier)
            .collect()
    };
    let cap = position_of(&design, "Cap");
    assert!(
        !cut_meets_floating(&design).contains(&cap),
        "Cap meets a point before the move"
    );
    let mut moved = design.clone();
    moved
        .apply_edit(Edit::MoveTier { from: 1, to: 3 })
        .expect("the move applies");
    let cap_after = position_of(&moved, "Cap");
    assert!(
        cut_meets_floating(&moved).contains(&cap_after),
        "Cap floats once Leaf is cut after it"
    );

    assert_eq!(check_cut_order(&design).len(), 1);
    let refusal = plan_fix(&design, &FixAction::MoveAfter { tier: 1, after: 3 }, 1.62)
        .expect_err("Cap would lose its meet point");
    assert_eq!(
        refusal,
        "Moving Leaf to just after Table would leave Cap without a meet point, so it is not \
         done automatically. Reorder the tiers by hand."
    );
}
