//! The Snap to Meets fix, the action's public wording and its shared safety rule.

use super::meets::{
    PENTALUME_N_D, cams_portuguese, cams_raised_table, gathered, pentalume, position,
};
use crate::{
    retarget::validity::analyze,
    session::EditorSession,
    verdict::{CutAway, FixAction, SnapOutcome, judge_snap, judge_snap_with, plan_fix},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{DEFAULT_SNAP_MAX_MOVE_FRACTION, Edit, History};

#[test]
fn the_snap_has_its_own_words() {
    let snap = FixAction::SnapToMeets;
    assert_eq!(snap.label(), "Snap to Meets");
    assert!(snap.hint().contains("nearest point"), "{}", snap.hint());
    assert_eq!(snap.confirm_heading(), "Move Depths to Meet Points?");
    assert_eq!(snap.confirm_button(), "Move");
    // Its question names what it cuts away, so it comes with the plan.
    assert!(snap.asks_after_planning());
    let remove = FixAction::RemoveVanished { tier: 0 };
    assert_eq!(remove.confirm_heading(), "Remove What Is Cut Away?");
    assert_eq!(remove.confirm_button(), "Remove");
    assert!(!remove.asks_after_planning());
}

#[test]
fn snapping_to_meets_moves_floating_depths_as_one_undo_step() {
    let design = pentalume();
    let before = gathered(&design, PENTALUME_N_D);
    let floating_before: Vec<usize> = before
        .meets
        .as_ref()
        .expect("the stone closes")
        .floating
        .iter()
        .map(|tier| tier.tier)
        .collect();
    let original = design.clone();

    let plan = plan_fix(&design, &FixAction::SnapToMeets, PENTALUME_N_D)
        .expect("P2 is 0.12 mm from the culet point");
    let steps = match &plan.edit {
        Edit::Batch(steps) => steps.clone(),
        single => vec![single.clone()],
    };
    // The anchors (P1 to the centerpoint, G1 the stone size, C1 the girdle width) never move. A
    // tier that met before may float once an earlier one has moved (C2 meets a corner G2 forms),
    // so the moved tiers need not all be among the first verdict's.
    let anchors = [
        position(&design, "P1"),
        position(&design, "G1"),
        position(&design, "C1"),
    ];
    let mut moved = Vec::new();
    for step in &steps {
        let Edit::SetConstraint {
            index,
            constraint: MeetConstraint::ScaleReference(mast),
        } = step
        else {
            panic!("a snap only sets explicit depths: {step:?}");
        };
        assert!(!anchors.contains(index), "anchor tier {index} moved");
        assert!(mast.is_finite() && *mast > 0.0, "tier {index}: mast {mast}");
        moved.push(*index);
    }
    assert!(moved.contains(&position(&design, "P2")), "{moved:?}");
    assert_eq!(plan.select, moved.first().copied());
    assert!(
        plan.message.starts_with("Moved the depth of P2"),
        "{}",
        plan.message
    );
    // P2 down to the culet point takes P3's place, and C3's goes with the corner G2 and C2 now
    // meet at: both tiers are cut away completely. The question says so before anything is
    // applied, and the sentence after.
    let cut_away = "P3 (all 10 facets) and C3 (all 10 facets)";
    assert_eq!(
        plan.confirm,
        Some(format!(
            "Move the depth of {} tier{} to the nearest meet point? This changes the design; \
             check the optics afterwards. It cuts away {cut_away}.",
            moved.len(),
            if moved.len() == 1 { "" } else { "s" }
        ))
    );
    assert!(
        plan.message
            .ends_with(&format!("The new depths cut away {cut_away}.")),
        "{}",
        plan.message
    );

    let mut session = EditorSession::with_history(design, History::new());
    session
        .try_apply(plan.edit)
        .map_err(|error| error.to_string())
        .expect("the planned edit applies");
    assert_eq!(session.history.len_undo(), 1, "one undo step");
    for (index, (now, was)) in session.design.tiers.iter().zip(&original.tiers).enumerate() {
        if !moved.contains(&index) {
            assert_eq!(now, was, "tier {index} is not part of the snap");
        }
    }
    // The verdict, recomputed from the new solve, has fewer tiers without a meet point, and P2
    // is not one of them.
    let after = gathered(&session.design, PENTALUME_N_D);
    let floating_after: Vec<usize> = after
        .meets
        .as_ref()
        .expect("the snapped stone still closes")
        .floating
        .iter()
        .map(|tier| tier.tier)
        .collect();
    assert!(
        floating_after.len() < floating_before.len(),
        "{floating_before:?} -> {floating_after:?}"
    );
    assert!(!floating_after.contains(&position(&session.design, "P2")));

    session.undo().expect("undoes");
    assert_eq!(session.design.tiers, original.tiers);
}

#[test]
fn snapping_refuses_when_no_tier_is_close_enough_or_none_floats() {
    for design in [cams_raised_table(), cams_portuguese()]
        .into_iter()
        .flatten()
    {
        let refusal = plan_fix(&design, &FixAction::SnapToMeets, 2.16)
            .expect_err("nothing is within the snap's reach");
        assert!(refusal.contains("close enough"), "{refusal}");
    }
}

// ---------------------------------------------------------------------------------------
// The shared safety rule
// ---------------------------------------------------------------------------------------

#[test]
fn the_snap_rule_reports_the_moved_tiers_and_what_they_cut_away() {
    let design = pentalume();
    let plan = plan_fix(&design, &FixAction::SnapToMeets, PENTALUME_N_D).expect("plans");
    let mut snapped = design.clone();
    snapped
        .apply_edit(plan.edit.clone())
        .expect("the planned edit applies");
    let outcome = judge_snap(&design, &snapped).expect("the snapped stone is sound");
    let moved: Vec<usize> = match &plan.edit {
        Edit::Batch(steps) => steps
            .iter()
            .filter_map(|step| match step {
                Edit::SetConstraint { index, .. } => Some(*index),
                _ => None,
            })
            .collect(),
        Edit::SetConstraint { index, .. } => vec![*index],
        other => panic!("a snap only sets explicit depths: {other:?}"),
    };
    assert_eq!(outcome.moved, moved);
    assert_eq!(
        outcome.cut_away,
        vec![
            CutAway {
                tier: position(&design, "P3"),
                lost: 10,
                total: 10,
            },
            CutAway {
                tier: position(&design, "C3"),
                lost: 10,
                total: 10,
            },
        ]
    );
    assert_eq!(
        outcome.cut_away_list(&design).as_deref(),
        Some("P3 (all 10 facets) and C3 (all 10 facets)")
    );

    // A snap that moved nothing is sound and cuts nothing away.
    let unchanged = judge_snap(&design, &design).expect("the design itself is sound");
    assert_eq!(unchanged, SnapOutcome::default());
    assert_eq!(unchanged.cut_away_list(&design), None);
}

/// A snap judged against the analysis the caller already holds is judged exactly as the full
/// check judges it, without solving the original stone again.
#[test]
fn a_snap_judged_with_a_ready_analysis_matches_the_full_judge() {
    let design = pentalume();
    let plan = plan_fix(&design, &FixAction::SnapToMeets, PENTALUME_N_D).expect("plans");
    let mut snapped = design.clone();
    snapped
        .apply_edit(plan.edit)
        .expect("the planned edit applies");
    let original = analyze(&design, false).expect("the original stone analyses");
    assert_eq!(
        judge_snap_with(&design, &original, &snapped),
        judge_snap(&design, &snapped)
    );
    let mut broken = design.clone();
    for tier in &mut broken.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    assert_eq!(
        judge_snap_with(&design, &original, &broken),
        judge_snap(&design, &broken)
    );
    let mut shorter = design.clone();
    shorter.tiers.pop();
    assert_eq!(
        judge_snap_with(&design, &original, &shorter),
        judge_snap(&design, &shorter)
    );
}

/// A plan reads the tier table's names once and hands them to its parts, instead of computing
/// the whole table's codes for every label it writes.
#[test]
fn a_snap_plan_reads_the_tier_names_once() {
    let design = pentalume();
    let (plan, computations) = crate::tier_label::probe::count_computations(|| {
        plan_fix(&design, &FixAction::SnapToMeets, PENTALUME_N_D)
    });
    let plan = plan.expect("P2 is close enough to snap");
    assert_eq!(computations, 1, "one code list for the whole plan");
    assert!(
        plan.message.starts_with("Moved the depth of P2"),
        "{}",
        plan.message
    );
}

#[test]
fn the_snap_rule_refuses_a_stone_that_breaks_or_a_design_with_other_tiers() {
    let design = pentalume();
    // No tier keeps an explicit depth: the snapped design no longer solves.
    let mut broken = design.clone();
    for tier in &mut broken.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let refusal = judge_snap(&design, &broken).expect_err("the stone breaks");
    assert!(
        refusal.sentence.starts_with(
            "Moving the depths to the meet points would break the stone: The design does not solve"
        ),
        "{refusal}"
    );
    assert!(
        refusal.sentence.ends_with("Set the depths by hand."),
        "{refusal}"
    );

    let mut shorter = design.clone();
    shorter.tiers.pop();
    let refusal = judge_snap(&design, &shorter).expect_err("not the same tiers");
    assert!(refusal.to_string().contains("same tiers"), "{refusal}");
}

#[test]
fn a_cut_away_list_names_one_facet_some_facets_and_all_of_them() {
    let design = pentalume();
    let outcome = SnapOutcome {
        moved: vec![position(&design, "P2")],
        cut_away: vec![
            CutAway {
                tier: position(&design, "P3"),
                lost: 3,
                total: 10,
            },
            CutAway {
                tier: position(&design, "C3"),
                lost: 10,
                total: 10,
            },
            CutAway {
                tier: position(&design, "T"),
                lost: 1,
                total: 1,
            },
        ],
    };
    assert_eq!(
        outcome.cut_away_list(&design).as_deref(),
        Some("P3 (3 of 10 facets), C3 (all 10 facets) and T (its facet)")
    );
}

#[test]
fn snapping_to_meets_plans_from_the_design_after_an_edit() {
    let original = pentalume();
    let p2 = position(&original, "P2");
    let solved = original.solve().expect("the original design solves");
    let size = original.cut_meets(&solved).expect("the stone closes").size;

    // Start from explicit depths the cutter has already aligned. The refresh
    // sees P2 on its point before the cutter restores the original depths.
    let mut before_edit = original.clone();
    let aligned = before_edit
        .snap_depths_to_meets(&solved, DEFAULT_SNAP_MAX_MOVE_FRACTION * size)
        .expect("the stone closes");
    assert!(aligned.moved.iter().any(|moved| moved.tier == p2));
    let refresh = gathered(&before_edit, PENTALUME_N_D);
    let stale = refresh.meets.expect("the edited stone has meet facts");
    assert!(!stale.floating.iter().any(|tier| tier.tier == p2));

    let mut session = EditorSession::with_history(before_edit.clone(), History::new());
    let restored = aligned
        .moved
        .iter()
        .map(|moved| Edit::SetConstraint {
            index: moved.tier,
            constraint: original.tiers[moved.tier].constraint.clone(),
        })
        .collect();
    session
        .try_apply(Edit::Batch(restored))
        .expect("restore the original depths");
    assert_eq!(session.design.tiers, original.tiers);
    assert_eq!(session.history.len_undo(), 1);

    let plan = plan_fix(&session.design, &FixAction::SnapToMeets, PENTALUME_N_D)
        .expect("the restored P2 depth can be moved to its meet");
    assert_eq!(plan.select, Some(p2), "the old refresh has no floating P2");
    session
        .try_apply(plan.edit)
        .expect("the current design accepts the plan");
    assert_eq!(session.design.tiers, before_edit.tiers);
    assert_eq!(session.history.len_undo(), 2);

    session
        .undo()
        .expect("one undo restores the manually edited depths");
    assert_eq!(session.design.tiers, original.tiers);
    assert_eq!(session.history.len_undo(), 1);
}
