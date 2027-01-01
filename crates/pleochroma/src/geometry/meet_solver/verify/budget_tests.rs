//! The plane-dependent run budget and the two round limits, against pipeline runs
//! observed to start.

use super::{
    search_fixtures::{
        anchor, assert_close, box_tiers, counting_runs, derived, off, solve_counted, targets,
    },
    *,
};

/// `count` index positions of a 96 gear.
fn positions(count: u32) -> Vec<f64> {
    (0..count).map(f64::from).collect()
}

/// An all-anchor box at gear 96 whose table and culet repeat over many indices, plus
/// further copies of the table: `6 + 4 + table + culet + extra` planes, all copies of
/// one plane measuring as one.
fn crowded_box(table: u32, culet: u32, extra: &[u32]) -> Vec<MeetTierInput> {
    let mut tiers = vec![
        anchor(90.0, vec![0.0, 24.0, 48.0, 72.0], 1.0),
        anchor(0.0, positions(table), 0.6),
        anchor(-0.0, positions(culet), 0.6),
    ];
    tiers.extend(
        extra
            .iter()
            .map(|&count| anchor(0.0, positions(count), 0.6)),
    );
    tiers
}

/// Fails when a run cap, the `planes^4` budget or a round limit changes, or the
/// six blank planes are left out of the plane total.
#[test]
fn the_limits_follow_the_plane_total_including_the_blank() {
    // 1e10 / 60^4 = 771, / 150^4 = 19.75, / 300^4 = 1.23, / 400^4 = 0.39.
    for (planes, plain, calibrated) in [(60, 120, 170), (150, 19, 19), (300, 1, 1), (400, 1, 1)] {
        assert_eq!(search_limits(planes, false), (plain, 4), "{planes}");
        assert_eq!(search_limits(planes, true), (calibrated, 8), "{planes}");
    }

    let cases = [
        (crowded_box(25, 25, &[]), 60, 120, 170),
        (crowded_box(96, 44, &[]), 150, 19, 19),
        (crowded_box(96, 96, &[96, 2]), 300, 1, 1),
    ];
    let mut checked = 0;
    for (tiers, planes, plain, calibrated) in cases {
        let ctx = SolveContext::new(96, &tiers);
        assert_eq!(ctx.total_planes, planes);
        let printed = targets(0.2, None);
        let control = SolveControl::default();
        for (adjustable, expected) in [(&[][..], (plain, 4)), (&[2][..], (calibrated, 8))] {
            let search = VerifiedSearch::start(&ctx, &printed, adjustable, &control)
                .expect("an unused control never cancels");
            assert_eq!((search.max_runs, search.max_rounds), expected);
        }
        checked += 1;
    }
    assert_eq!(checked, 3);
}

/// Fails when a 300-plane design runs any repair trial.
#[test]
fn a_design_of_300_planes_gets_the_plain_solve_only() {
    let tiers = crowded_box(96, 96, &[96, 2]);
    let (_, report, runs) = solve_counted(96, &tiers, &targets(0.2, None), &[1, 2]);
    assert!(!report.accepted);
    assert_eq!((report.pipeline_runs, runs), (1, 1));
}

/// The culet after the coarse win 0.7 and `steps` fine steps 0.93.
fn culet_after(steps: usize) -> f64 {
    (0..steps).fold(0.6 * 0.7, |culet, _| culet * 0.93)
}

/// Fails when the search runs past the 19 runs of 150 planes, counts only accepted
/// trials, restarts the count between phases, or drops the best trial of the round the
/// budget interrupts. The printed `H/W` 0.2 is out of reach, so every round's first step
/// 0.93 is its best.
#[test]
fn a_150_plane_search_stops_at_19_runs_and_publishes_the_interrupted_rounds_best() {
    let tiers = crowded_box(96, 44, &[]);
    let printed = targets(0.2, None);
    let (solved, report, runs) = solve_counted(96, &tiers, &printed, &[2]);
    // 1 plain + 4 coarse + three rounds of 4, then 0.93 and 0.965 of the fourth.
    assert_eq!((report.pipeline_runs, runs), (19, 19));
    assert_eq!(report.anchor_moves_applied, 5);
    assert_eq!(solved[2].mast.to_bits(), culet_after(4).to_bits());
    let height_over_width = f64::midpoint(0.6, culet_after(4));
    assert_close(report.final_score, off(height_over_width, 0.2));

    // The same search on 12 planes is stopped by the eighth round instead.
    let (solved, report, runs) = solve_counted(4, &box_tiers(0.6, 0.6), &printed, &[2]);
    assert_eq!((report.pipeline_runs, runs), (37, 37));
    assert_eq!(solved[2].mast.to_bits(), culet_after(8).to_bits());
}

/// Fails when a cap reached inside the coarse grid or inside a greedy round is
/// overrun, or the improvement found on the last allowed run is not published.
#[test]
fn a_small_cap_ends_either_phase_with_the_last_runs_winner() {
    let tiers = box_tiers(0.6, 0.6);
    let printed = targets(0.2, None);
    let ctx = SolveContext::new(4, &tiers);
    for (cap, culet, moves) in [(2, culet_after(0), 1), (6, culet_after(1), 2)] {
        let (result, runs) = counting_runs(|control| {
            let mut search = VerifiedSearch::start(&ctx, &printed, &[2], control)?;
            search.max_runs = cap;
            search.run(control)?;
            search.publish(control)
        });
        let (solved, _, report) = result.expect("a progress control never cancels");
        assert_eq!((report.pipeline_runs, runs), (cap, cap));
        assert_eq!(report.anchor_moves_applied, moves);
        assert_eq!(solved[2].mast.to_bits(), culet.to_bits());
        assert_close(report.final_score, off(f64::midpoint(0.6, culet), 0.2));
    }
}

/// Fails when the calibrated search commits more or fewer than eight rounds. The
/// printed `H/W` 1.2 stays out of reach, so each round commits the step 1.075.
#[test]
fn a_calibrated_search_ends_after_eight_rounds_with_a_ninth_move_left() {
    let tiers = box_tiers(0.6, 0.6);
    let printed = targets(1.2, None);
    let ctx = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[2], &control)
        .expect("an unused control never cancels");
    search
        .run(&control)
        .expect("an unused control never cancels");
    // Coarse commits 1.2 and 1.4, then eight fine commits.
    let culet = (0..8).fold(0.6_f64 * 1.4, |culet, _| culet * 1.075);
    assert_eq!(search.anchor_moves, 10);
    assert_eq!(search.runs, 37);
    assert_eq!(search.anchor_values[&2].to_bits(), culet.to_bits());
    assert!(search.greedy_round(&control).expect("an unused control"));
    assert_eq!(search.anchor_moves, 11);
}

/// An octagon of apothem 1 and height 0.1 with a 45 degree facet on each of its eight
/// top corners, each a tier of its own.
fn octagon_with_corner_facets() -> Vec<MeetTierInput> {
    let mut tiers = vec![
        anchor(90.0, positions(8), 1.0),
        anchor(0.0, vec![], 0.05),
        anchor(-0.0, vec![], 0.05),
    ];
    tiers.extend(positions(8).iter().map(|&i| derived(45.0, i + 0.5)));
    tiers
}

/// Fails when the level-repair search commits more or fewer than four rounds. The
/// rank-1 level cuts each corner by `2.41421 * 0.1^3 / 3`; forcing level 0 gives it
/// back, a gain of 0.0024 of the printed volume, and eight such repairs are on offer.
#[test]
fn a_plain_repair_search_ends_after_four_rounds_with_a_fifth_repair_left() {
    let tiers = octagon_with_corner_facets();
    let half_angle = std::f64::consts::FRAC_PI_8.tan();
    let uncut = 8.0 * half_angle * 0.1;
    let wedge = (1.0 + std::f64::consts::SQRT_2) * 0.1_f64.powi(3) / 3.0;
    let printed_volume = 1.02 * uncut / 8.0;
    let printed = ExternalProportions {
        vol_w3: Some(printed_volume),
        ..Default::default()
    };
    let score = |cuts: f64| off(cuts.mul_add(-wedge, uncut) / 8.0, printed_volume);

    let (_, report, runs) = solve_counted(8, &tiers, &printed, &[]);
    assert_eq!(report.overrides_applied, 4, "{report:?}");
    assert_eq!(report.pipeline_runs, runs);
    assert!(report.pipeline_runs < 120, "{report:?}");
    assert_close(report.initial_score, score(8.0));
    assert_close(report.final_score, score(4.0));
    assert!(!report.accepted);

    let ctx = SolveContext::new(8, &tiers);
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[], &control)
        .expect("an unused control never cancels");
    search
        .run(&control)
        .expect("an unused control never cancels");
    assert_eq!(search.level_overrides.len(), 4);
    assert!(search.greedy_round(&control).expect("an unused control"));
    assert_eq!(search.level_overrides.len(), 5);
}
