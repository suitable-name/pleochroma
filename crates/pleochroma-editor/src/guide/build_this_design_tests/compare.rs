//! The compare table of a "Build this design" lesson and the compare step's goal.

use super::{
    COMPARE_OPENED, COMPARE_STEP_TITLE, GoalContext, follow_lesson, guide_of, imported_rbc,
    masts_from_original, own_masts, plan_of, rbc, reference_design, solved_with, step_titled,
};
use crate::{
    guide::{BuildPlan, Goal, ReferenceDesign, goal_met},
    retarget::validity::analyze,
    snapshot::{DesignSnapshot, DiffRowView, DiffStatus, SnapshotOrigin, compare_rows},
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut_core::{Design, Edit};

/// The snapshot a lesson holds when its compare step opens: the lesson's original, judged by
/// the lesson's own rule.
fn lesson_snapshot(reference: &ReferenceDesign<'_>) -> DesignSnapshot {
    DesignSnapshot {
        design: reference.design.clone(),
        solved: Some(solved_with(reference.masts)),
        label: "Original: Standard Round Brilliant".to_owned(),
        origin: SnapshotOrigin::LessonOriginal,
    }
}

/// Follows the lesson for `target` to its compare step and returns the session and the held
/// snapshot.
fn followed(target: &Design) -> (crate::EditorSession, DesignSnapshot) {
    let plan = plan_of(target);
    let session = follow_lesson(target, &plan);
    let reference = reference_design(&plan.guide).expect("the lesson holds its original");
    (session, lesson_snapshot(&reference))
}

fn solve(session: &crate::EditorSession) -> Vec<SolvedTier> {
    session.design.solve().expect("the rebuild solves")
}

#[test]
fn a_faithful_rebuild_reads_same_on_every_row_of_the_compare_table() {
    let (session, snapshot) = followed(&rbc());
    let solved = solve(&session);
    let rows = compare_rows(&snapshot, &session.design, Some(&solved));
    assert_eq!(rows.len(), 8);
    for row in &rows {
        assert_eq!(row.status, DiffStatus::Same, "{row:?}");
        assert!(row.detail.is_empty(), "{row:?}");
    }
    assert_eq!(rows[0].name, "Girdle");
    assert!(rows.iter().all(|row| row.badge.is_empty()));
    assert!(!rows.iter().any(|row| row.status == DiffStatus::Moved));
}

#[test]
fn a_meet_taught_rebuild_reads_same_on_every_row() {
    let (session, snapshot) = followed(&imported_rbc());
    let solved = solve(&session);
    let rows = compare_rows(&snapshot, &session.design, Some(&solved));
    assert_eq!(rows.len(), 8);
    for row in &rows {
        assert_eq!(row.status, DiffStatus::Same, "{row:?}");
        assert!(row.detail.is_empty(), "{row:?}");
    }
}

#[test]
fn a_tier_cut_at_another_angle_is_the_only_row_that_reads_changed() {
    let (mut session, snapshot) = followed(&rbc());
    let at = session
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the lesson adds Pavilion Main");
    session.design.tiers[at].angle_deg -= 0.5;
    let solved = solve(&session);
    let rows = compare_rows(&snapshot, &session.design, Some(&solved));
    let changed: Vec<&DiffRowView> = rows
        .iter()
        .filter(|row| row.status == DiffStatus::Changed)
        .collect();
    assert_eq!(changed.len(), 1, "{rows:?}");
    assert_eq!(changed[0].name, "Pavilion Main");
    assert!(changed[0].detail.contains("angle"), "{}", changed[0].detail);
    assert!(
        rows.iter()
            .filter(|row| row.name != "Pavilion Main")
            .all(|row| row.status == DiffStatus::Same && row.detail.is_empty()),
        "{rows:?}"
    );

    // A removed tier leaves one Removed row and moves no other row.
    let star = session
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Star")
        .expect("the lesson adds Star");
    assert!(session.apply(Edit::RemoveTier { index: star }).is_ok());
    let solved = solve(&session);
    let rows = compare_rows(&snapshot, &session.design, Some(&solved));
    assert_eq!(rows.len(), 8);
    let removed: Vec<&DiffRowView> = rows
        .iter()
        .filter(|row| row.status == DiffStatus::Removed)
        .collect();
    assert_eq!(removed.len(), 1, "{rows:?}");
    assert_eq!(removed[0].name, "Star");
    let original_star = snapshot
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Star")
        .expect("the original holds Star");
    assert_eq!(removed[0].position_before, Some(original_star));
    assert_eq!(removed[0].position_after, None);
    assert!(removed[0].detail.is_empty(), "a removed tier has no detail");
    assert!(!rows.iter().any(|row| row.status == DiffStatus::Moved));
}

fn pavilion_main(design: &Design) -> usize {
    design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the design has a pavilion main")
}

fn assert_pavilion_comparison(
    plan: &BuildPlan,
    design: &Design,
    solved: &[SolvedTier],
    expected_detail: &str,
) {
    let reference = reference_design(&plan.guide).expect("the lesson holds its original");
    let snapshot = lesson_snapshot(&reference);
    let at = pavilion_main(design);
    let rows = compare_rows(&snapshot, design, Some(solved));
    assert_eq!(rows.len(), 8);
    assert_eq!(solved.len(), 8);
    let main = &rows[at];
    assert_eq!(main.name, "Pavilion Main");
    assert_eq!(main.position_before, Some(pavilion_main(reference.design)));
    assert_eq!(main.position_after, Some(at));
    assert_eq!(main.detail, expected_detail, "{main:?}");
    assert_eq!(main.mast_delta, "0.0000", "{main:?}");
    let expected_match = expected_detail.is_empty();
    let expected_status = if expected_match {
        DiffStatus::Same
    } else {
        DiffStatus::Changed
    };
    assert_eq!(main.status, expected_status, "{main:?}");
    for (index, row) in rows.iter().enumerate() {
        if index != at {
            assert_eq!(row.status, DiffStatus::Same, "{row:?}");
            assert!(row.detail.is_empty(), "{row:?}");
        }
    }

    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let masts: Vec<f64> = solved.iter().map(|tier| tier.mast).collect();
    let opened = [COMPARE_OPENED.to_owned()];
    let ctx = GoalContext::new(design)
        .solved_closed(true)
        .solved_masts(&masts)
        .events(&opened);
    assert_eq!(
        goal_met(&compare.goal, &ctx),
        expected_match,
        "Compare with Pavilion Main offset {:?}",
        design.cheater_offset_deg(at)
    );
}

#[test]
fn clearing_only_the_cheater_offset_changes_one_row_and_blocks_the_goal() {
    let mut target = rbc();
    let target_at = pavilion_main(&target);
    target.cheater_offsets_deg.insert(target_at, 1.5);
    let plan = plan_of(&target);
    let reference = reference_design(&plan.guide).expect("the lesson holds its original");
    let original_at = pavilion_main(reference.design);
    let mut session = follow_lesson(&target, &plan);
    let at = pavilion_main(&session.design);
    assert_ne!(original_at, at);
    assert_eq!(reference.design.cheater_offset_deg(original_at), Some(1.5));
    assert_eq!(session.design.cheater_offset_deg(at), Some(1.5));
    let expected_indices = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    for main in [
        &reference.design.tiers[original_at],
        &session.design.tiers[at],
    ] {
        assert_eq!(main.angle_deg.to_bits(), (-41.0_f64).to_bits());
        assert_eq!(main.indices.as_slice(), &expected_indices);
    }

    // Pin each learned tier at the original's depth so its meets cannot mask an offset change.
    let pinned_masts = masts_from_original(&plan.guide, &session.design);
    assert_eq!(session.design.tiers.len(), 8);
    assert_eq!(pinned_masts.len(), 8);
    for (tier, &mast) in session.design.tiers.iter_mut().zip(&pinned_masts) {
        tier.constraint = MeetConstraint::ScaleReference(mast);
    }
    let restored_design = session.design.clone();
    let mut cleared_design = restored_design.clone();
    cleared_design.cheater_offsets_deg.remove(&at);

    session
        .apply(Edit::SetCheaterOffset {
            index: at,
            offset_deg: None,
        })
        .expect("clear the cheater offset");
    assert_eq!(session.design.cheater_offset_deg(at), None);
    assert_eq!(session.design, cleared_design);
    let cleared = analyze(&session.design, false).expect("the stone closes without the offset");
    let cleared_masts: Vec<f64> = cleared.solved.iter().map(|tier| tier.mast).collect();
    assert_eq!(cleared_masts, pinned_masts);
    assert_pavilion_comparison(&plan, &session.design, &cleared.solved, "cheater offset");

    session
        .apply(Edit::SetCheaterOffset {
            index: at,
            offset_deg: Some(1.5),
        })
        .expect("restore the cheater offset");
    assert_eq!(session.design, restored_design);
    let restored = analyze(&session.design, false).expect("the stone closes with the offset");
    let restored_masts: Vec<f64> = restored.solved.iter().map(|tier| tier.mast).collect();
    assert_eq!(restored_masts, pinned_masts);
    assert_pavilion_comparison(&plan, &session.design, &restored.solved, "");
}

#[test]
fn a_zero_cheater_offset_compares_the_same_as_no_offset() {
    let target = rbc();
    let at = pavilion_main(&target);
    assert_eq!(target.cheater_offset_deg(at), None);
    let plan = plan_of(&target);
    let reference = reference_design(&plan.guide).expect("the lesson holds its original");
    assert_eq!(reference.design.cheater_offset_deg(at), None);
    let mut current = reference.design.clone();
    current.cheater_offsets_deg.insert(at, 0.0);
    assert_eq!(current.cheater_offset_deg(at), Some(0.0));
    assert_pavilion_comparison(&plan, &current, &solved_with(reference.masts), "");
}

#[test]
fn cheater_offset_comparison_respects_tolerance_and_rejects_nonfinite_values() {
    let mut target = rbc();
    let at = pavilion_main(&target);
    target.cheater_offsets_deg.insert(at, 1.5);
    let plan = plan_of(&target);
    let reference = reference_design(&plan.guide).expect("the lesson holds its original");
    let mut current = reference.design.clone();
    // Hold the original's pinned depths even when the offset cannot be solved.
    let solved = solved_with(reference.masts);
    for (offset, detail) in [
        (1.5 + 0.5e-9, ""),
        (1.5 + 2.0e-9, "cheater offset"),
        (f64::NAN, "cheater offset"),
        (f64::INFINITY, "cheater offset"),
        (f64::NEG_INFINITY, "cheater offset"),
    ] {
        current.cheater_offsets_deg.insert(at, offset);
        assert_pavilion_comparison(&plan, &current, &solved, detail);
    }

    current.cheater_offsets_deg.remove(&at);
    current.tiers[at].angle_deg -= 0.5;
    assert_pavilion_comparison(&plan, &current, &solved, "angle, cheater offset");
}

#[test]
fn the_compare_step_waits_until_the_comparison_is_opened() {
    let target = rbc();
    let plan = plan_of(&target);
    let session = follow_lesson(&target, &plan);
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let masts = own_masts(&session.design);
    let ctx = GoalContext::new(&session.design)
        .solved_closed(true)
        .solved_masts(&masts);
    assert!(
        !goal_met(&compare.goal, &ctx),
        "a matching design alone does not complete the step"
    );
    let opened = [COMPARE_OPENED.to_owned()];
    assert!(
        goal_met(&compare.goal, &ctx.events(&opened)),
        "opening the comparison completes the step"
    );
}

#[test]
fn the_compare_step_names_the_buttons_as_the_screen_shows_them() {
    let guide = guide_of(&rbc());
    let compare = step_titled(&guide, COMPARE_STEP_TITLE);
    assert!(
        compare.actions[0].starts_with("Click Compare... on the command bar."),
        "{}",
        compare.actions[0]
    );
    assert!(
        compare.actions[2].starts_with("Click Compare Visually..."),
        "{}",
        compare.actions[2]
    );
    assert_eq!(
        compare.check,
        "the Compare to Baseline table with every row reading Same."
    );
    assert!(
        matches!(
            &compare.goal,
            Goal::All(goals) if goals.iter().any(|goal| matches!(goal, Goal::Event(name) if name == COMPARE_OPENED))
        ),
        "{:?}",
        compare.goal
    );
}
