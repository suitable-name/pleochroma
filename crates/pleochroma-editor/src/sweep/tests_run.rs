//! The sweep's run: a stopped sweep with several workers, the notes a row carries, and why
//! the scoring functions report a design that gives no stone.

use super::{
    test_support::{PAVILION_MAIN, diamond, figures, options, range, rbc},
    *,
};
use pleochroma::optics::materials::GemMaterial;
use std::sync::atomic::Ordering;

#[test]
fn cancelling_with_several_workers_keeps_order_and_marks_cancelled() {
    let design = rbc();
    let plan = plan_sweep(&design, PAVILION_MAIN, range(37.0, 45.0, 1.0)).expect("a valid plan");
    assert_eq!(plan.angles.len(), 9);
    let material = diamond();
    let cancel = AtomicBool::new(false);
    let progress = |done: usize, _total: usize| {
        if done >= 3 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let outcome = sweep_tier_angle(
        &design,
        &plan,
        &material,
        &options(3, false),
        &cancel,
        &progress,
    );
    assert!(outcome.cancelled);
    assert_eq!(outcome.requested, 9);
    assert!(
        outcome.rows.len() >= 3 && outcome.rows.len() < 9,
        "stopped before the end: {} rows",
        outcome.rows.len()
    );
    let magnitudes: Vec<f64> = outcome.rows.iter().map(|row| row.angle_deg.abs()).collect();
    assert!(
        magnitudes.windows(2).all(|pair| pair[0] < pair[1]),
        "the finished rows stay in plan order: {magnitudes:?}"
    );
    let current = outcome
        .current_row()
        .expect("the current row is scored first");
    assert_eq!(current.angle_deg, -41.0);
}

#[test]
fn the_row_notes_say_why_a_row_failed() {
    assert_eq!(
        NoStoneReason::TiersNotPlaced(1).to_string(),
        "The solver could not place 1 tier."
    );
    assert_eq!(
        NoStoneReason::TiersNotPlaced(3).to_string(),
        "The solver could not place 3 tiers."
    );
    assert_eq!(
        NoStoneReason::DoesNotClose.to_string(),
        "The facets do not close into a stone at this angle."
    );
    assert_eq!(
        NoStoneReason::CannotMeasure.to_string(),
        "The stone cannot be measured at this angle."
    );
    assert_eq!(
        NoStoneReason::StaleSolve.to_string(),
        "The solve is out of date: solve the design again."
    );
    assert_eq!(
        NoStoneReason::ToolBreaksThrough.to_string(),
        "A concave tool cuts through the stone at this angle."
    );
    // A row of a real sweep carries the reason as its note.
    let design = crate::solve_policy::tests::over_the_plane_cap();
    let plan = plan_sweep(&design, 0, range(29.0, 31.0, 1.0)).expect("a valid plan");
    let outcome = sweep_tier_angle(
        &design,
        &plan,
        &diamond(),
        &options(1, false),
        &AtomicBool::new(false),
        &|_, _| {},
    );
    assert_eq!(outcome.rows.len(), 3);
    for row in &outcome.rows {
        assert!(!row.is_valid());
        assert_eq!(
            row.notes_text(),
            "The design exceeds the plane limit. Reduce symmetry or split the design."
        );
    }
}

#[test]
fn a_row_that_loses_the_girdle_is_noted() {
    let mut lost = figures(50.0, 5.0);
    lost.has_girdle = false;
    let current = figures(50.0, 5.0);
    assert!(current.has_girdle);
    let mut rows = [
        SweepRow {
            angle_deg: -40.0,
            is_current: false,
            metrics: Some(lost),
            notes: Vec::new(),
        },
        SweepRow {
            angle_deg: -41.0,
            is_current: true,
            metrics: Some(current),
            notes: Vec::new(),
        },
        SweepRow {
            angle_deg: -42.0,
            is_current: false,
            metrics: None,
            notes: Vec::new(),
        },
    ];
    rows::note_lost_girdles(&mut rows);
    assert_eq!(
        rows[0].notes_text(),
        "The girdle band is gone at this angle."
    );
    assert!(rows[1].notes.is_empty(), "the current row stays unmarked");
    assert!(rows[2].notes.is_empty(), "an invalid row takes no note");
}

#[test]
fn a_stale_mast_list_is_a_reason_not_a_panic() {
    let design = rbc();
    let solved = design.solve().expect("the template solves");
    let material = diamond();
    let cancel = AtomicBool::new(false);
    let short = &solved[..3];
    assert_eq!(
        score_design(&design, Some(short), &material, &options(1, false), &cancel),
        Ok(ScoreOutcome::NoStone(NoStoneReason::StaleSolve))
    );
    assert_eq!(
        score_design_with_profiles(&design, Some(short), &material, &options(1, false), &cancel),
        Ok(ScoreOutcome::NoStone(NoStoneReason::StaleSolve))
    );
    let gem = GemMaterial::diamond();
    assert_eq!(
        score_prepared_design_with_profiles(&design, short, &gem, &options(1, false), &cancel),
        Ok(ScoreOutcome::NoStone(NoStoneReason::StaleSolve))
    );
    assert_eq!(
        NoStoneReason::StaleSolve.to_string(),
        "The solve is out of date: solve the design again."
    );
}

#[test]
fn a_design_that_gives_no_stone_says_why() {
    let mut design = rbc();
    let solved = design.solve().expect("the template solves");
    // Move the rough above the table: the rough and the cut stone share no point, so the
    // planes enclose no solid.
    design.preform_y_offset = solved[0].mast + design.preform.depth;
    let material = diamond();
    let cancel = AtomicBool::new(false);
    let outcome = score_design(
        &design,
        Some(&solved),
        &material,
        &options(1, false),
        &cancel,
    );
    let Ok(ScoreOutcome::NoStone(reason)) = &outcome else {
        panic!("no stone expected: {outcome:?}");
    };
    assert_eq!(*reason, NoStoneReason::DoesNotClose);
    assert_eq!(
        reason.to_string(),
        "The facets do not close into a stone at this angle."
    );
    assert_eq!(
        outcome,
        score_design_with_profiles(
            &design,
            Some(&solved),
            &material,
            &options(1, false),
            &cancel
        )
    );
}
