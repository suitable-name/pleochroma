//! The eligible anchors, the coarse and fine calibration factors and the skipped
//! trials.

use super::{
    search_fixtures::{assert_close, box_tiers, corner_box, off, solve_counted, targets},
    *,
};

/// The anchor values of one trial without level overrides.
fn anchors(values: &[(usize, f64)]) -> Trial {
    (BTreeMap::new(), values.iter().copied().collect())
}

/// The trial that forces tier 3 to `level` while the culet keeps `culet`.
fn level(level: usize, culet: f64) -> Trial {
    (BTreeMap::from([(3, level)]), BTreeMap::from([(2, culet)]))
}

/// Fails when an out-of-range, derived or repeated adjustment index is searched,
/// or the eligible anchors are not taken in ascending order. Each coarse grid multiplies
/// the value the anchor had when its grid started.
#[test]
fn only_distinct_anchor_tiers_are_adjusted_in_ascending_order() {
    let tiers = corner_box(0.6, 0.6);
    let ctx = SolveContext::new(4, &tiers);
    let eligible = eligible_anchors(&ctx, &[3, 7, 2, 1, 2, usize::MAX]);
    assert_eq!(eligible, [1, 2]);

    let box_only = box_tiers(0.6, 0.6);
    let ctx = SolveContext::new(4, &box_only);
    let printed = targets(0.54, Some(1.25));
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &eligible, &control)
        .expect("an unused control never cancels");
    search
        .coarse_anchor_grid(&control)
        .expect("an unused control never cancels");
    // The table's 0.7 and 0.85 both improve; the culet's four trials run against 0.51.
    let mut expected: Vec<Trial> = [0.7, 0.85]
        .map(|factor| anchors(&[(1, 0.6 * factor), (2, 0.6)]))
        .to_vec();
    expected.extend([1.2, 1.4].map(|factor| anchors(&[(1, 0.6 * factor), (2, 0.6)])));
    expected.extend(ANCHOR_GRID.map(|factor| anchors(&[(1, 0.6 * 0.85), (2, 0.6 * factor)])));
    assert_eq!(search.trials, expected);
    assert_eq!(search.anchor_moves, 2);

    let (mixed, mixed_report, _) = solve_counted(4, &box_only, &printed, &[7, 2, 1, 2, 1]);
    let (sorted, sorted_report, _) = solve_counted(4, &box_only, &printed, &[1, 2]);
    assert_eq!(mixed_report.pipeline_runs, sorted_report.pipeline_runs);
    assert_eq!(mixed, sorted);
}

/// Fails when coarse factors compound, a fine step does not start from the current
/// winner, or the derived facet keeps a stale mast. Culet 0.6, table fixed at 0.6,
/// printed `H/W` 0.54 and `L/W` 1.25 (the box has 1, so no trial is ever accepted).
#[test]
fn coarse_factors_keep_one_base_and_fine_factors_follow_the_winner() {
    let tiers = corner_box(0.6, 0.6);
    let printed = targets(0.54, Some(1.25));
    let ctx = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[2], &control)
        .expect("an unused control never cancels");
    assert_close(
        search.best.mast[3],
        std::f64::consts::FRAC_1_SQRT_2.mul_add(-0.6, 1.0),
    );
    search
        .run(&control)
        .expect("an unused control never cancels");

    let coarse = 0.6 * 0.85;
    let fine = coarse * 0.93;
    let mut expected: Vec<Trial> = ANCHOR_GRID
        .map(|factor| anchors(&[(2, 0.6 * factor)]))
        .to_vec();
    for start in [coarse, fine] {
        expected.push(level(0, start));
        expected.push(level(2, start));
        expected.extend(ANCHOR_FINE_STEPS.map(|step| anchors(&[(2, start * step)])));
    }
    assert_eq!(search.trials, expected);

    let (solved, _, report) = search.publish(&control).expect("an unused control");
    let score = |culet: f64| f64::midpoint(off(f64::midpoint(0.6, culet), 0.54), 0.2);
    assert_close(report.initial_score, score(0.6));
    assert_close(report.score_after_calibration, score(coarse));
    assert_close(report.final_score, score(fine));
    assert!(!report.accepted);
    assert_eq!(report.pipeline_runs, 17);
    assert_eq!(report.anchor_moves_applied, 3);
    assert_eq!(report.overrides_applied, 0);
    assert_eq!(solved[1].mast.to_bits(), 0.6_f64.to_bits());
    assert_eq!(solved[2].mast.to_bits(), fine.to_bits());
    assert_close(
        solved[3].mast,
        std::f64::consts::FRAC_1_SQRT_2.mul_add(-fine, 1.0),
    );

    let (public, public_report, runs) = solve_counted(4, &tiers, &printed, &[2]);
    assert_eq!(public, solved);
    assert_eq!((public_report.pipeline_runs, runs), (17, 17));
}

/// Fails when the search keeps trying after an accepted coarse trial. The printed
/// `H/W` is that of the culet at `0.5 * 1.2`.
#[test]
fn a_coarse_win_stops_the_search_at_the_accepted_trial() {
    let tiers = box_tiers(0.6, 0.5);
    let printed = targets(0.6, None);
    let ctx = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[2], &control)
        .expect("an unused control never cancels");
    search
        .run(&control)
        .expect("an unused control never cancels");
    assert_eq!(
        search.trials,
        [0.7, 0.85, 1.2].map(|factor| anchors(&[(2, 0.5 * factor)]))
    );
    let (solved, _, report) = search.publish(&control).expect("an unused control");
    assert!(report.accepted);
    assert_close(report.initial_score, off(0.55, 0.6));
    assert_close(report.score_after_calibration, 0.0);
    assert_close(report.final_score, 0.0);
    assert_eq!(report.pipeline_runs, 4);
    assert_eq!(report.anchor_moves_applied, 1);
    assert_eq!(solved[2].mast.to_bits(), (0.5_f64 * 1.2).to_bits());
}

/// Fails when a fine win is taken for a coarse one, or a step runs after the
/// accepted one. The printed `H/W` is that of the culet at `0.6 * 1.035`.
#[test]
fn a_fine_win_leaves_the_calibrated_score_at_the_initial_one() {
    let tiers = box_tiers(0.6, 0.6);
    let printed = targets(f64::midpoint(0.6, 0.6 * 1.035), None);
    let (solved, report, runs) = solve_counted(4, &tiers, &printed, &[2]);
    assert!(report.accepted, "{report:?}");
    assert_eq!(
        report.score_after_calibration.to_bits(),
        report.initial_score.to_bits()
    );
    assert_close(report.final_score, 0.0);
    // The plain run, four coarse trials, then 0.93, 0.965 and the winning 1.035.
    assert_eq!((report.pipeline_runs, runs), (8, 8));
    assert_eq!(report.anchor_moves_applied, 1);
    assert_eq!(solved[2].mast.to_bits(), (0.6_f64 * 1.035).to_bits());
}

/// Fails when a zero, unchanged, underflowing or overflowing product is run or
/// counted as a move.
#[test]
fn trials_that_cannot_change_the_mast_are_skipped() {
    let tiny = f64::from_bits(1);
    assert_eq!(anchor_trial_mast(0.0, 1.4), None);
    assert_eq!(anchor_trial_mast(tiny, 1.2), None, "no bit changes");
    assert_eq!(anchor_trial_mast(tiny, 0.5), None, "underflows to zero");
    assert_eq!(anchor_trial_mast(f64::MAX, 1.2), None, "overflows");
    assert_eq!(anchor_trial_mast(1.0, 1.0), None);
    assert_eq!(anchor_trial_mast(1.0, 1.4), Some(1.4));

    for culet in [0.0, tiny] {
        let (_, report, runs) =
            solve_counted(4, &box_tiers(0.6, culet), &targets(0.54, None), &[2]);
        assert_eq!((report.pipeline_runs, runs), (1, 1), "culet {culet:e}");
        assert_eq!(report.anchor_moves_applied, 0);
    }

    let tiers = box_tiers(0.6, 0.6);
    let printed = targets(0.54, None);
    let ctx = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[2], &control)
        .expect("an unused control never cancels");
    search.anchor_values.insert(2, f64::MAX);
    search
        .coarse_anchor_grid(&control)
        .expect("an unused control never cancels");
    assert_eq!(
        search.trials,
        [0.7, 0.85].map(|factor| anchors(&[(2, f64::MAX * factor)]))
    );
    assert_eq!(search.runs, 3);
}

/// Fails when a matching solid costs more than the plain run although its anchors
/// are adjustable.
#[test]
fn a_matching_solid_with_adjustable_anchors_needs_only_the_plain_run() {
    let (_, report, runs) = solve_counted(4, &box_tiers(0.6, 0.6), &targets(0.6, None), &[1, 2]);
    assert!(report.accepted);
    assert_eq!((report.pipeline_runs, runs), (1, 1));
    assert_eq!(report.anchor_moves_applied, 0);
}
