//! Tests for the two-tier sweep: the grid (the current pair is a cell, the refusals), the
//! run (order across worker counts, a 1 x N grid against the one-tier rows, cancel), the
//! one-step apply, the refinement and the CSV.

use super::{
    test_support::{
        self, CROWN_MAIN, LOWER_GIRDLE, PAVILION_MAIN, figures, near, options, range, rbc,
        session_of,
    },
    *,
};
use crate::solve_policy::{SolveCostEstimate, design_to_gpu_planes_from_solved};
use pleochroma::{
    color::metrics::{
        FinishedStone, canonical_environment, evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_gem_optical_metrics,
    },
    geometry::StoneGeometry,
    optics::materials::GemMaterial,
};
use std::sync::atomic::Ordering;

mod cells;
mod refinements;

/// Crown Main (across) by Pavilion Main (down).
pub(super) fn plan_of(design: &Design, across: SweepRange, down: SweepRange) -> Sweep2dPlan {
    plan_sweep_2d(design, CROWN_MAIN, &across, PAVILION_MAIN, &down).expect("a valid grid")
}

fn run(design: &Design, plan: &Sweep2dPlan, workers: usize) -> Sweep2dOutcome {
    let material = test_support::diamond();
    sweep_two_tier_angles(
        design,
        plan,
        &material,
        &options(workers, false),
        &AtomicBool::new(false),
        &|_, _| {},
    )
}

#[test]
fn the_current_pair_is_always_a_cell() {
    let design = rbc();
    // The grids miss the current pair (34.5 and -41), so each axis gains it.
    let plan = plan_of(&design, range(36.0, 37.0, 0.5), range(43.0, 44.0, 1.0));
    assert_eq!(plan.angles_a, vec![34.5, 36.0, 36.5, 37.0]);
    assert_eq!(plan.angles_b, vec![-41.0, -43.0, -44.0]);
    assert_eq!((plan.current_col, plan.current_row), (0, 0));
    assert_eq!(plan.len(), 12);
    assert_eq!(plan.tier_a_name, "Crown Main");
    assert_eq!(plan.tier_b_name, "Pavilion Main");
    assert!(near(plan.current_a_deg, 34.5) && near(plan.current_b_deg, -41.0));

    let outcome = run(&design, &plan, 1);
    let current = outcome.current_cell().expect("the current cell finished");
    assert_eq!((current.col, current.row), (0, 0));
    assert!(near(current.angle_a, 34.5) && near(current.angle_b, -41.0));
    assert!(current.is_valid(), "{:?}", current.notes);
    assert_eq!(outcome.cells.iter().filter(|c| c.is_current).count(), 1);
}

#[test]
fn a_pair_that_drives_a_follower_to_90_has_no_score_and_cannot_be_applied() {
    use crate::session::tests::saved::session_state;
    let mut session = session_of(rbc());
    session
        .set_tier_relation(LOWER_GIRDLE, "[Pavilion Main] + [Crown Main] - 33")
        .unwrap();
    let before = session_state(&session);
    let plan = plan_of(
        &session.design,
        range(34.5, 35.0, 0.5),
        range(41.0, 88.0, 47.0),
    );
    let outcome = run(&session.design, &plan, 1);
    let refused = outcome.cell_at(1, 1).unwrap();
    assert!(refused.metrics.is_none());
    let pair = [(CROWN_MAIN, 35.0), (PAVILION_MAIN, -88.0)];
    let error = apply_sweep_angles(&mut session, pair[0], pair[1]).unwrap_err();
    assert!(error.to_string().contains("90.00°"));
    assert_eq!(refused.notes, [error.to_string()]);
    let mut trial = session.design.clone();
    assert_eq!(rows::set_angles(&mut trial, &pair), Err(error.to_string()));
    assert_eq!(trial, session.design);
    assert_eq!(session_state(&session), before);
}

#[test]
fn the_cells_come_back_in_row_major_order_whatever_the_workers() {
    let design = rbc();
    let plan = plan_of(&design, range(34.0, 35.0, 0.5), range(40.0, 42.0, 1.0));
    assert_eq!((plan.columns(), plan.rows()), (3, 3));
    let alone = run(&design, &plan, 1);
    let together = run(&design, &plan, 3);
    let many = run(&design, &plan, 64);
    assert_eq!(alone.cells.len(), 9);
    assert_eq!(alone, together);
    assert_eq!(alone, many);
    for (index, cell) in alone.cells.iter().enumerate() {
        assert_eq!((cell.col, cell.row), (index % 3, index / 3));
        assert!(near(cell.angle_a, plan.angles_a[cell.col]));
        assert!(near(cell.angle_b, plan.angles_b[cell.row]));
        assert_eq!(alone.cell_at(cell.col, cell.row), Some(cell));
    }
    assert!(!alone.cancelled);
    assert_eq!(alone.requested, 9);
}

#[test]
fn a_sweep_does_not_touch_the_design_it_was_given() {
    let design = rbc();
    let before = design.clone();
    let plan = plan_of(&design, range(34.0, 35.0, 1.0), range(40.0, 41.0, 1.0));
    let _ = run(&design, &plan, 2);
    assert_eq!(design, before);
}

#[test]
fn a_tier_that_follows_a_relation_is_refused_on_its_axis() {
    let mut session = session_of(rbc());
    session
        .set_tier_relation(LOWER_GIRDLE, "[Pavilion Main] + 1.5")
        .expect("a relation");
    let design = session.design.clone();
    // The Lower Girdle reads the Pavilion Main: one drives the other.
    let error = plan_sweep_2d(
        &design,
        PAVILION_MAIN,
        &range(40.0, 42.0, 1.0),
        LOWER_GIRDLE,
        &range(41.0, 43.0, 1.0),
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            Sweep2dError::Axis {
                across: false,
                error: SweepError::Driven { .. }
            }
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("follows a relation"));
    // The same pair the other way round names the other axis.
    assert!(matches!(
        plan_sweep_2d(
            &design,
            LOWER_GIRDLE,
            &range(41.0, 43.0, 1.0),
            PAVILION_MAIN,
            &range(40.0, 42.0, 1.0),
        ),
        Err(Sweep2dError::Axis { across: true, .. })
    ));
}

#[test]
fn the_same_tier_twice_is_refused() {
    let design = rbc();
    let error = plan_sweep_2d(
        &design,
        CROWN_MAIN,
        &range(33.0, 36.0, 1.0),
        CROWN_MAIN,
        &range(33.0, 36.0, 1.0),
    )
    .unwrap_err();
    assert_eq!(
        error,
        Sweep2dError::SameTier {
            tier: "Crown Main".to_owned()
        }
    );
    assert!(error.to_string().starts_with("Crown Main is named twice"));
}

#[test]
fn more_than_the_cell_cap_is_refused() {
    let design = rbc();
    // 31 angles each way (33.0 to 36.0 holds the current 34.5; 38.0 to 41.0 holds -41).
    let error = plan_sweep_2d(
        &design,
        CROWN_MAIN,
        &range(33.0, 36.0, 0.1),
        PAVILION_MAIN,
        &range(38.0, 41.0, 0.1),
    )
    .unwrap_err();
    assert_eq!(
        error,
        Sweep2dError::TooManyCells {
            cells: 961,
            max: MAX_SWEEP_CELLS
        }
    );
    assert!(error.to_string().contains("961 angle pairs"));
    // Thirty by thirty is the largest grid.
    let plan = plan_sweep_2d(
        &design,
        CROWN_MAIN,
        &range(33.0, 35.9, 0.1),
        PAVILION_MAIN,
        &range(38.1, 41.0, 0.1),
    )
    .expect("thirty by thirty is taken");
    assert_eq!((plan.columns(), plan.rows()), (30, 30));
    assert_eq!(plan.len(), MAX_SWEEP_CELLS);
}

#[test]
fn an_axis_refusal_carries_the_one_tier_message() {
    let design = rbc();
    let error = plan_sweep_2d(
        &design,
        CROWN_MAIN,
        &range(33.0, 36.0, 0.0),
        PAVILION_MAIN,
        &range(40.0, 42.0, 1.0),
    )
    .unwrap_err();
    assert_eq!(
        error,
        Sweep2dError::Axis {
            across: true,
            error: SweepError::StepNotPositive
        }
    );
    assert_eq!(error.to_string(), "The step must be more than 0.");
}

#[test]
fn using_a_pair_is_one_undo_step_that_changes_and_restores_both() {
    let mut session = session_of(rbc());
    session
        .set_tier_relation(LOWER_GIRDLE, "[Pavilion Main] + 1.5")
        .expect("a relation");
    let before = session.design.clone();

    let change = apply_sweep_angles(&mut session, (CROWN_MAIN, 35.0), (PAVILION_MAIN, -40.5))
        .expect("applied");
    assert!(change.is_some());
    assert!(near(session.design.tiers[CROWN_MAIN].angle_deg, 35.0));
    assert!(near(session.design.tiers[PAVILION_MAIN].angle_deg, -40.5));
    assert!(
        near(session.design.tiers[LOWER_GIRDLE].angle_deg, -42.0),
        "the follower moved in the same step"
    );

    // One undo brings both angles (and the follower) back.
    assert!(session.undo().expect("undo").is_some());
    assert_eq!(session.design, before);
    assert!(near(session.design.tiers[CROWN_MAIN].angle_deg, 34.5));
    assert!(near(session.design.tiers[PAVILION_MAIN].angle_deg, -41.0));
}

#[test]
fn using_the_pair_a_design_already_has_changes_nothing() {
    let mut session = session_of(rbc());
    let generation = session.current_generation();
    assert!(matches!(
        apply_sweep_angles(&mut session, (CROWN_MAIN, 34.5), (PAVILION_MAIN, -41.0)),
        Ok(None)
    ));
    assert_eq!(session.current_generation(), generation);
    assert!(matches!(
        apply_sweep_angles(&mut session, (CROWN_MAIN, 34.5), (99, -41.0)),
        Err(SweepApplyError::Edit(_))
    ));
    assert_eq!(
        apply_sweep_angles(&mut session, (CROWN_MAIN, 35.0), (CROWN_MAIN, 36.0)),
        Err(SweepApplyError::RepeatedTier { tier: CROWN_MAIN })
    );
}

#[test]
fn the_same_tier_twice_is_refused_as_repeated() {
    let mut session = session_of(rbc());
    let before = session.design.clone();
    let error = apply_sweep_angles(&mut session, (PAVILION_MAIN, -40.0), (PAVILION_MAIN, -42.0))
        .expect_err("the same tier twice is refused");
    assert_eq!(
        error,
        SweepApplyError::RepeatedTier {
            tier: PAVILION_MAIN
        }
    );
    assert_eq!(
        error.to_string(),
        "Tier 6 is named twice. Pick two different tiers to sweep together."
    );
    assert_eq!(session.design, before, "the design is unchanged");
}

#[test]
fn a_one_by_n_grid_gives_the_one_tier_rows_and_notes() {
    let design = rbc();
    // The across axis is just the current angle; the down axis is the one-tier sweep's.
    let plan = plan_of(&design, range(34.5, 34.5, 1.0), range(43.0, 39.0, 1.0));
    assert_eq!((plan.columns(), plan.rows()), (1, 5));
    let grid = run(&design, &plan, 2);

    let one_tier_plan =
        plan_sweep(&design, PAVILION_MAIN, range(43.0, 39.0, 1.0)).expect("a valid plan");
    let material = test_support::diamond();
    let rows = sweep_tier_angle(
        &design,
        &one_tier_plan,
        &material,
        &options(2, false),
        &AtomicBool::new(false),
        &|_, _| {},
    );

    assert_eq!(grid.cells.len(), rows.rows.len());
    for (cell, row) in grid.cells.iter().zip(&rows.rows) {
        assert_eq!(cell.angle_b.to_bits(), row.angle_deg.to_bits());
        assert_eq!(cell.is_current, row.is_current);
        assert_eq!(cell.metrics, row.metrics);
        assert_eq!(cell.notes, row.notes);
    }

    // A row and a cell that lose the girdle band the current one has carry the same
    // remark, worded for an angle and for a pair of angles.
    let girdle = |has_girdle: bool| RowMetrics {
        has_girdle,
        ..figures(50.0, 5.0)
    };
    let mut rows = [
        SweepRow {
            angle_deg: -40.0,
            is_current: false,
            metrics: Some(girdle(false)),
            notes: Vec::new(),
        },
        SweepRow {
            angle_deg: -41.0,
            is_current: true,
            metrics: Some(girdle(true)),
            notes: Vec::new(),
        },
    ];
    rows::note_lost_girdles(&mut rows);
    assert_eq!(
        rows[0].notes_text(),
        "The girdle band is gone at this angle."
    );
    assert_eq!(rows[1].notes, [] as [String; 0]);
    let mut cells = [
        Sweep2dCell {
            col: 0,
            row: 0,
            angle_a: 34.5,
            angle_b: -40.0,
            metrics: Some(girdle(false)),
            notes: Vec::new(),
            is_current: false,
        },
        Sweep2dCell {
            col: 0,
            row: 1,
            angle_a: 34.5,
            angle_b: -41.0,
            metrics: Some(girdle(true)),
            notes: Vec::new(),
            is_current: true,
        },
    ];
    rows::note_lost_girdles(&mut cells);
    assert_eq!(
        cells[0].notes_text(),
        "The girdle band is gone at this pair of angles."
    );
    assert_eq!(cells[1].notes, [] as [String; 0]);
}

/// The scored design of an outcome that scored.
fn scored(outcome: Result<ScoreOutcome, Cancelled>) -> ScoredDesign {
    match outcome {
        Ok(ScoreOutcome::Scored(scored)) => *scored,
        Ok(ScoreOutcome::NoStone(reason)) => panic!("the design scores: {reason}"),
        Err(Cancelled) => panic!("not cancelled"),
    }
}

#[test]
fn score_design_matches_the_current_cell_with_and_without_the_solved_masts() {
    let design = rbc();
    let plan = plan_of(&design, range(34.5, 34.5, 1.0), range(41.0, 41.0, 1.0));
    let outcome = run(&design, &plan, 1);
    let cell = outcome.current_cell().expect("finished").metrics;

    let material = test_support::diamond();
    let cancel = AtomicBool::new(false);
    let alone = score_design(&design, None, &material, &options(1, false), &cancel);
    let current = cell.expect("a measured current cell");
    assert_eq!(
        alone,
        Ok(ScoreOutcome::Scored(Box::new(ScoredDesign {
            metrics: current,
            profiles: None,
        })))
    );
    let solved = design.solve().expect("the template solves");
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let direct = evaluate_gem_optical_metrics(
        &planes,
        &GemMaterial::diamond(),
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    );
    assert!(direct.measured && direct.fire_and_scintillation_measured);
    assert_eq!(
        current.brilliance_pct.to_bits(),
        direct.brilliance_pct.to_bits()
    );
    assert_eq!(
        current.windowing_pct.to_bits(),
        direct.windowing_pct.to_bits()
    );
    assert_eq!(
        current.extinction_pct.to_bits(),
        direct.extinction_pct.to_bits()
    );
    assert_eq!(current.fire_index.to_bits(), direct.fire_index.to_bits());
    assert_eq!(
        current.scintillation_pct.to_bits(),
        direct.scintillation_pct.to_bits()
    );
    assert_eq!(current.aset, direct.aset);
    let given = score_design(
        &design,
        Some(&solved),
        &material,
        &options(1, false),
        &cancel,
    );
    assert_eq!(given, alone);
    assert_eq!(
        score_design(
            &design,
            None,
            &material,
            &options(1, false),
            &AtomicBool::new(true)
        ),
        Err(Cancelled)
    );
}

/// One scoring call gives the quick figures and the tilt profiles of one
/// stone. Without a tilt average it is `score_design` and keeps no profiles; with one, the
/// kept profiles are the four axes and their all-tilts mean is the row's tilt average.
#[test]
fn score_design_with_profiles_keeps_the_profiles_its_tilt_average_is_the_mean_of() {
    let design = rbc();
    let solved = design.solve().expect("the template solves");
    let material = test_support::diamond();
    let cancel = AtomicBool::new(false);
    let plain = scored(score_design(
        &design,
        Some(&solved),
        &material,
        &options(1, false),
        &cancel,
    ));
    let quick = scored(score_design_with_profiles(
        &design,
        Some(&solved),
        &material,
        &options(1, false),
        &cancel,
    ));
    assert_eq!(quick.metrics, plain.metrics);
    assert_eq!(quick.profiles, None);
    assert_eq!(plain.profiles, None);

    let with_tilt = SweepOptions {
        tilt_average: true,
        workers: 1,
    };
    let scored_with = scored(score_design_with_profiles(
        &design,
        Some(&solved),
        &material,
        &with_tilt,
        &cancel,
    ));
    let profiles = scored_with.profiles.expect("the profiles are kept");
    assert_eq!(profiles.len(), 4);
    let gpu = design_to_gpu_planes_from_solved(&design, &solved);
    let direct = evaluate_all_axes_profiles_stepped_finished_threaded(
        FinishedStone::polished(StoneGeometry::planes_only(&gpu)),
        &GemMaterial::diamond(),
        None,
        &mut |_| true,
    )
    .expect("the workers start")
    .expect("uninterrupted trace");
    assert!(direct.iter().all(|axis| axis.measured));
    assert_eq!(profiles, direct);
    assert_eq!(
        scored_with.metrics.tilt,
        crate::metric_deltas::average_axis_profiles(&profiles)
    );
    assert!(scored_with.metrics.tilt.is_some());
    assert_eq!(
        scored_with.metrics.brilliance_pct.to_bits(),
        plain.metrics.brilliance_pct.to_bits()
    );
    assert_eq!(
        score_design_with_profiles(
            &design,
            Some(&solved),
            &material,
            &with_tilt,
            &AtomicBool::new(true)
        ),
        Err(Cancelled)
    );
}

#[test]
fn cancelling_keeps_the_finished_cells_in_order() {
    let design = rbc();
    // The current pair is Crown Main 34.5 (column 1) and Pavilion Main -41 (row 1).
    let plan = plan_of(&design, range(34.0, 35.0, 0.5), range(40.0, 42.0, 1.0));
    let material = test_support::diamond();
    let cancel = AtomicBool::new(false);
    let progress = |done: usize, _total: usize| {
        if done >= 2 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let outcome = sweep_two_tier_angles(
        &design,
        &plan,
        &material,
        &options(1, false),
        &cancel,
        &progress,
    );
    assert!(outcome.cancelled);
    assert_eq!(outcome.requested, 9);
    assert_eq!(outcome.cells.len(), 2);
    let places: Vec<(usize, usize)> = outcome.cells.iter().map(|c| (c.col, c.row)).collect();
    assert_eq!(
        places,
        vec![(0, 0), (1, 1)],
        "the current cell is scored first, then the first cell in row-major order"
    );
    assert!(outcome.current_cell().is_some());
    assert!(outcome.cell_at(2, 2).is_none());

    let stopped = sweep_two_tier_angles(
        &design,
        &plan,
        &material,
        &options(2, false),
        &AtomicBool::new(true),
        &|_, _| {},
    );
    assert!(stopped.cancelled);
    assert_eq!(
        stopped.cells,
        [] as [crate::sweep::two_tier::Sweep2dCell; 0]
    );
}

#[test]
fn a_stopped_grid_keeps_the_current_cell() {
    let design = rbc();
    let plan = plan_of(&design, range(34.0, 35.0, 0.5), range(40.0, 42.0, 1.0));
    let material = test_support::diamond();
    let cancel = AtomicBool::new(false);
    let progress = |done: usize, _total: usize| {
        if done >= 1 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let outcome = sweep_two_tier_angles(
        &design,
        &plan,
        &material,
        &options(1, false),
        &cancel,
        &progress,
    );
    assert!(outcome.cancelled);
    assert_eq!(outcome.cells.len(), 1);
    let kept = outcome
        .current_cell()
        .expect("the current cell was scored first");
    assert_eq!((kept.col, kept.row), (plan.current_col, plan.current_row));
}

#[test]
fn refining_makes_a_finer_grid_around_the_cell_that_keeps_the_current_pair() {
    let design = rbc();
    let plan = plan_of(&design, range(33.5, 35.5, 0.5), range(39.0, 43.0, 1.0));
    assert_eq!((plan.columns(), plan.rows()), (5, 5));
    // Around (column 3 = 35.0, row 3 = -42.0), five times finer.
    let finer = refine_around(&plan, &design, (3, 3), 5.0).expect("a refined grid");
    assert_eq!((finer.tier_a, finer.tier_b), (CROWN_MAIN, PAVILION_MAIN));
    let a: Vec<f64> = finer.angles_a.iter().map(|angle| angle.abs()).collect();
    assert!(a.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(a.iter().any(|angle| near(*angle, 35.0)), "{a:?}");
    assert!(
        a.iter().any(|angle| near(*angle, 34.5)),
        "the current angle stays"
    );
    assert!(near(a[1] - a[0], 0.1) || near(a[2] - a[1], 0.1), "{a:?}");
    assert!(finer.len() >= plan.len() && finer.len() <= plan.len() + 11);
    assert!(near(finer.angles_b[finer.current_row], -41.0));
    // A factor that is not more than 1 is refused: a refinement never coarsens.
    assert_eq!(
        refine_around(&plan, &design, (0, 0), 0.0),
        Err(Sweep2dError::NotFiner { factor: 0.0 })
    );
    assert!(matches!(
        refine_around(&plan, &design, (0, 0), 1.0),
        Err(Sweep2dError::NotFiner { .. })
    ));
    // Near the flat end the range slides rather than leaving the allowed angles.
    let flat = plan_sweep_2d(
        &design,
        CROWN_MAIN,
        &range(0.2, 0.6, 0.2),
        PAVILION_MAIN,
        &range(40.0, 42.0, 1.0),
    )
    .expect("a valid grid");
    let refined = refine_around(&flat, &design, (0, 0), 2.0).expect("a refined grid");
    assert!(
        refined
            .angles_a
            .iter()
            .all(|angle| angle.abs() >= MIN_SWEEP_ANGLE_DEG)
    );
}

#[test]
fn refining_halves_the_step_and_never_coarsens() {
    let design = rbc();
    let plan = plan_of(&design, range(33.5, 35.5, 0.5), range(39.0, 43.0, 1.0));
    assert_eq!(plan.angles_a, vec![33.5, 34.0, 34.5, 35.0, 35.5]);
    assert_eq!(plan.angles_b, vec![-39.0, -40.0, -41.0, -42.0, -43.0]);
    // Around (column 3 = 35.0, row 3 = 42.0), twice as fine.
    let finer = refine_around(&plan, &design, (3, 3), 2.0).expect("a refined grid");
    assert_eq!(finer.angles_a.len(), plan.angles_a.len());
    assert!(
        finer
            .angles_a
            .windows(2)
            .all(|pair| near(pair[1] - pair[0], 0.25)),
        "{:?}",
        finer.angles_a
    );
    assert!(
        finer
            .angles_b
            .windows(2)
            .all(|pair| near(pair[0] - pair[1], 0.5)),
        "{:?}",
        finer.angles_b
    );
    // A factor of 1 or less, or one that is not a number, would not make it finer.
    for factor in [1.0, 0.5, f64::NAN, f64::INFINITY] {
        let refusal = refine_around(&plan, &design, (3, 3), factor).expect_err("not finer");
        assert!(
            matches!(&refusal, Sweep2dError::NotFiner { .. }),
            "{refusal:?}"
        );
    }
    let refusal = refine_around(&plan, &design, (3, 3), 0.5).expect_err("not finer");
    assert_eq!(
        refusal.to_string(),
        "Refine Around This needs a grid at least a little finer: the factor must be more than 1."
    );
}

#[test]
fn refining_never_goes_below_the_smallest_step() {
    let design = rbc();
    let plan = plan_of(&design, range(34.0, 35.0, 0.01), range(40.0, 42.0, 1.0));
    assert_eq!((plan.columns(), plan.rows()), (101, 3));
    // Twice as fine as the smallest step a sweep takes stays at that step.
    let finer = refine_around(&plan, &design, (50, 1), 2.0).expect("a refined grid");
    assert!(
        finer
            .angles_a
            .windows(2)
            .all(|pair| near(pair[1] - pair[0], MIN_SWEEP_STEP_DEG)),
        "{:?}",
        finer.angles_a
    );
    assert!(near(finer.current_a_deg, 34.5));
    assert!(near(finer.current_b_deg, -41.0));
}

#[test]
fn the_csv_has_one_line_per_cell_in_row_major_order() {
    let design = rbc();
    let plan = plan_of(&design, range(34.0, 35.0, 1.0), range(40.0, 42.0, 1.0));
    let outcome = run(&design, &plan, 2);
    let csv = sweep2d_csv(&outcome);
    let lines: Vec<&str> = csv.split("\r\n").collect();
    // A header, one line per cell, and the empty remainder after the final line end.
    assert_eq!(lines.len(), 1 + outcome.cells.len() + 1);
    assert!(lines[0].starts_with("tier_a,tier_b,angle_a_deg,angle_b_deg,current,valid,"));
    assert!(lines[0].contains(",problem_facets,notes,contrast,aset_red_pct,"));
    assert!(lines[0].ends_with(",aset_dark_pct,aset_leak_pct,aset_lost_pct,figure_model"));
    let cells = &lines[1..=outcome.cells.len()];
    assert!(cells.iter().all(|line| line.ends_with(",2")), "{csv}");
    assert_eq!(lines[0].matches("contrast").count(), 1);
    assert!(!lines[0].contains("tilt_"));
    assert!(lines[1].starts_with("Crown Main,Pavilion Main,34.0000,40.0000,"));
    assert_eq!(lines[outcome.cells.len() + 1], "");
}

#[test]
fn the_best_cells_are_flagged_over_bare_figures_like_the_rows_are() {
    let design = rbc();
    let plan = plan_of(&design, range(34.0, 35.0, 0.5), range(40.0, 42.0, 1.0));
    let outcome = run(&design, &plan, 2);
    let rows: Vec<SweepRow> = outcome
        .cells
        .iter()
        .map(|cell| SweepRow {
            angle_deg: cell.angle_a,
            is_current: cell.is_current,
            metrics: cell.metrics,
            notes: Vec::new(),
        })
        .collect();
    assert_eq!(best_flags_of(&outcome.metrics()), best_flags(&rows));
    assert!(
        best_flags_of(&[None, None])
            .iter()
            .all(|f| *f == BestFlags::default())
    );
}

#[test]
fn the_estimate_is_the_one_tier_estimate_per_cell() {
    let cost = SolveCostEstimate {
        planes: 100,
        meet_derived_tiers: 0,
        has_tier_targets: false,
    };
    assert_eq!(
        estimate_seconds_2d(100, false, 4, cost).to_bits(),
        estimate_seconds(100, false, 4, cost).to_bits()
    );
}
