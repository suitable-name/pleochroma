//! The hinge stretch against heights and depths worked out by hand, and the row stage at its
//! budget edges.
//!
//! Every hinge of the stretch tests lies on the axis, so the pinned mast of a moved tier is
//! `height * cos(angle)` on the crown and `-height * cos(angle)` on the pavilion, whatever the
//! facet's azimuth.

use super::{
    super::test_support::{Rig, anchored_options},
    *,
};
use crate::optimize::{
    OptimizeOptions,
    space::measure_anchors,
    tests::fixtures::{brilliant, pinned_mast, yield_only_weights},
};
use glam::DVec3;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
};

/// The free tiers of the brilliant: star, crown main, upper girdle, pavilion main, lower
/// girdle.
const FREE: [usize; 5] = [1, 2, 3, 5, 6];
/// The table and the culet.
const FLAT: [usize; 2] = [0, 7];

/// The brilliant with its free tiers hinged on the axis at `heights`.
fn hinged(design: &Design, heights: [f64; 5]) -> SearchSpace {
    let options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: FREE
            .iter()
            .zip(heights)
            .map(|(&tier, y)| (tier, DVec3::new(0.0, y, 0.0)))
            .collect(),
        ..OptimizeOptions::default()
    };
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let anchors = measure_anchors(design, &options, &FREE, &solved, &planes);
    assert_eq!(anchors.len(), FREE.len(), "premise: every tier is hinged");
    SearchSpace::new(&options, anchors)
}

const HEIGHTS: [f64; 5] = [0.2, 0.5, 0.3, -0.2, -0.6];

fn stretch(design: &Design, space: &SearchSpace, side: FacetSide, k: f64) -> (bool, Design) {
    let mut point = design.clone();
    let done = RowFrame::new(design, &FREE).stretch_zone(&mut point, &FREE, side, k, space, &FLAT);
    (done, point)
}

fn cos_deg(angle: f64) -> f64 {
    angle.to_radians().cos()
}

fn assert_masts(point: &Design, expected: &[(usize, f64)]) {
    for &(tier, mast) in expected {
        let found = pinned_mast(point, tier);
        assert!(
            (found - mast).abs() < 1e-12,
            "tier {tier}: {found} / {mast}"
        );
    }
}

/// The crown stretches about its lowest hinge and the table follows; the pavilion is
/// left alone. Fails when the highest hinge is the fixed one.
#[test]
fn the_crown_stretches_about_its_lowest_hinge() {
    let design = brilliant();
    let space = hinged(&design, HEIGHTS);
    let (done, point) = stretch(&design, &space, FacetSide::Crown, 1.1);
    assert!(done);
    // Heights 0.2, 0.5, 0.3 about 0.2 become 0.2, 0.53, 0.31; the table 0.32 becomes 0.332.
    assert_masts(
        &point,
        &[
            (1, 0.2 * cos_deg(15.0)),
            (2, 0.53 * cos_deg(34.5)),
            (3, 0.31 * cos_deg(41.0)),
            (0, 0.332),
        ],
    );
    for tier in [4, 5, 6, 7] {
        assert_eq!(point.tiers[tier], design.tiers[tier], "tier {tier}");
    }
}

/// The pavilion stretches about its highest hinge, the one nearest the girdle, and the
/// culet follows. Fails when the lowest hinge is the fixed one.
#[test]
fn the_pavilion_stretches_about_its_highest_hinge() {
    let design = brilliant();
    let space = hinged(&design, HEIGHTS);
    let (done, point) = stretch(&design, &space, FacetSide::Pavilion, 1.1);
    assert!(done);
    // -0.2 stays, -0.6 becomes -0.64; the culet plane at -0.88 moves to -0.948.
    assert_masts(
        &point,
        &[
            (5, 0.2 * cos_deg(41.0)),
            (6, 0.64 * cos_deg(42.5)),
            (7, 0.948),
        ],
    );
    for tier in [0, 1, 2, 3, 4] {
        assert_eq!(point.tiers[tier], design.tiers[tier], "tier {tier}");
    }
}

/// A factor of one and a zone without a hinge change nothing. Fails when either writes
/// a mast.
#[test]
fn no_factor_and_no_hinge_leave_the_point_as_it_was() {
    let design = brilliant();
    let space = hinged(&design, HEIGHTS);
    for side in [FacetSide::Crown, FacetSide::Pavilion] {
        let (done, point) = stretch(&design, &space, side, 1.0);
        assert!(done);
        assert_eq!(point, design, "identity {side:?}");
        let (done, point) = stretch(&design, &SearchSpace::default(), side, 1.1);
        assert!(done);
        assert_eq!(point, design, "no anchor {side:?}");
    }
}

/// A hinge pin or a flat depth that would not be a positive mast refuses the point.
/// Fails when the refused write is ignored.
#[test]
fn an_unusable_pin_or_flat_depth_refuses_the_stretch() {
    let design = brilliant();
    // A crown hinge below the centre pins its plane behind it: -0.3 * cos(15) < 0.
    let below = hinged(&design, [-0.3, 0.5, 0.3, -0.2, -0.6]);
    assert!(!stretch(&design, &below, FacetSide::Crown, 1.1).0);

    let space = hinged(&design, HEIGHTS);
    let mut shallow = design;
    shallow.tiers[7].constraint = MeetConstraint::ScaleReference(0.01);
    // 0.01 + (k - 1) * (0.01 - 0.2): negative at 1.2, 0.0081 at 1.01.
    assert!(!stretch(&shallow, &space, FacetSide::Pavilion, 1.2).0);
    let (done, point) = stretch(&shallow, &space, FacetSide::Pavilion, 1.01);
    assert!(done);
    assert_masts(&point, &[(7, 0.0081)]);
}

/// A row share is read into `0..=1`, a share that is not finite as none, and the budget
/// is the floor of the share. Fails when a bad share buys evaluations.
#[test]
fn a_share_outside_the_unit_range_is_clamped_or_dropped() {
    for (given, read) in [
        (f64::NAN, 0.0),
        (f64::INFINITY, 0.0),
        (-0.5, 0.0),
        (7.0, 1.0),
        (0.4, 0.4),
    ] {
        let share = RowSearch {
            budget_share: given,
        }
        .sanitised()
        .budget_share;
        assert_eq!(share.to_bits(), f64::to_bits(read), "{given}");
    }
    assert_eq!(row_budget(10, 0.55), 5);
    assert_eq!(row_budget(0, 1.0), 0);
}

/// The brilliant under the look guard, every hinged tier free: three row variables.
fn rows_rig() -> Rig {
    let design = brilliant();
    let options = anchored_options(&design).with_look_mode(true);
    let config = OptimizeConfig {
        weights: yield_only_weights(),
        ..OptimizeConfig::default()
    };
    let rig = Rig::new(design, config, options);
    assert_eq!(
        RowFrame::new(&rig.design, &rig.baseline.free).vars().len(),
        3,
        "premise"
    );
    rig
}

/// A pool holding the start itself, so that a stage that drops or rewrites it shows.
fn seeded_pool(rig: &Rig) -> CandidatePool {
    let mut pool = CandidatePool::new(rig.options.pool_capacity(), 0.125);
    pool.offer_design(&rig.design, &rig.baseline.free, 500.0);
    pool
}

/// One row stage with the whole budget of `max_evaluations` for the rows.
fn run_stage(
    rig: &Rig,
    max_evaluations: usize,
    cancel: &AtomicBool,
    cancel_at_first_report: bool,
) -> (RowsStageOutcome, Vec<(usize, SearchStage)>) {
    let log = RefCell::new(Vec::new());
    let on_progress = |evaluations: usize, stage: SearchStage| {
        log.borrow_mut().push((evaluations, stage));
        if cancel_at_first_report {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let config = OptimizeConfig {
        max_evaluations,
        ..rig.config
    };
    let outcome = run_rows_stage(
        &rig.design,
        &config,
        &rig.ctx(Some(cancel)),
        &rig.baseline,
        seeded_pool(rig),
        &hooks,
        RowSearch { budget_share: 1.0 },
    );
    (outcome, log.into_inner())
}

fn assert_skipped(rig: &Rig, outcome: &RowsStageOutcome, log: &[(usize, SearchStage)]) {
    assert_eq!(outcome.evaluations, 0);
    assert!(!outcome.cancelled);
    assert_eq!(outcome.design, rig.design);
    assert_eq!(
        outcome.score.to_bits(),
        rig.baseline.before_score_fast.to_bits()
    );
    assert_eq!(outcome.pool.entries(), seeded_pool(rig).entries());
    assert_eq!(log, []);
}

fn rows_reports(count: usize) -> Vec<(usize, SearchStage)> {
    (1..=count).map(|n| (n, SearchStage::Rows)).collect()
}

/// Three variables need five evaluations: four skip the stage with pool and design
/// untouched, five are all spent and reported. Fails when the stage runs below the threshold
/// or past its budget.
#[test]
fn the_row_stage_needs_the_variables_plus_two_evaluations() {
    let rig = rows_rig();
    let cancel = AtomicBool::new(false);

    let (below, log) = run_stage(&rig, 4, &cancel, false);
    assert_skipped(&rig, &below, &log);

    let (at, log) = run_stage(&rig, 5, &cancel, false);
    assert_eq!(at.evaluations, 5);
    assert_eq!(log, rows_reports(5));
    assert!(!at.cancelled);
    assert!(at.score <= rig.baseline.before_score_fast);
}

/// Without a free tier there is no row variable and no budget runs the stage.
#[test]
fn a_run_without_row_variables_skips_the_stage_at_any_budget() {
    let design = brilliant();
    let rig = Rig::new(
        design,
        OptimizeConfig::default(),
        OptimizeOptions::default(),
    );
    assert_eq!(rig.baseline.free, [] as [usize; 0]);

    let (outcome, log) = run_stage(&rig, 100, &AtomicBool::new(false), false);

    assert_skipped(&rig, &outcome, &log);
}

/// Refused points count as evaluations and leave the design and the pool as they were.
/// Fails when a refused point is not counted or is kept.
#[test]
fn refused_row_points_count_and_change_nothing() {
    let mut rig = rows_rig();
    let mut bounded = rig.options.clone();
    for &tier in &rig.baseline.free {
        let angle = rig.design.tiers[tier].angle_deg;
        bounded
            .angle_bounds
            .insert(tier, (angle - 1e-7, angle + 1e-7));
    }
    rig.space = super::super::search_space(&rig.design, &bounded, &rig.baseline);

    let (outcome, log) = run_stage(&rig, 5, &AtomicBool::new(false), false);

    assert_eq!(outcome.evaluations, 5);
    assert_eq!(log, rows_reports(5));
    assert_eq!(outcome.design, rig.design);
    assert_eq!(
        outcome.score.to_bits(),
        rig.baseline.before_score_fast.to_bits()
    );
    assert_eq!(outcome.pool.entries(), seeded_pool(&rig).entries());
}

/// A row point reaches the pool whatever its screening score says against the start's,
/// because only the `Full` ratings decide that. The start is given a screening score no point
/// can beat. Fails when the stage offers only the points that beat the start on screening.
#[test]
fn a_row_point_that_reads_worse_on_screening_still_reaches_the_pool() {
    let mut rig = rows_rig();
    rig.baseline.before_score_fast = -1.0e9;

    let (outcome, _) = run_stage(&rig, 20, &AtomicBool::new(false), false);

    assert_eq!(outcome.design, rig.design, "no point beats the start");
    // The seeded entry scores 500; a yield-only score is at most 100.
    assert!(
        outcome
            .pool
            .entries()
            .iter()
            .any(|entry| entry.score < 500.0),
        "a turned state is kept for the final ratings"
    );
}

/// A cancel during the first simplex ends the stage after its three points, before any
/// further step. Fails when the simplex goes on stepping.
#[test]
fn a_cancelled_row_stage_stops_after_its_first_simplex() {
    let rig = rows_rig();

    let (outcome, log) = run_stage(&rig, 100, &AtomicBool::new(false), true);

    assert!(outcome.cancelled);
    assert_eq!(outcome.evaluations, 3, "one point per variable");
    assert_eq!(log, rows_reports(3));
}
