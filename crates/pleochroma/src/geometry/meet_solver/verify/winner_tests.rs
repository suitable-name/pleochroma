//! Which candidate of a greedy round is published, and that nothing of a losing
//! trial reaches the result.

use super::{
    search_fixtures::{assert_close, box_tiers, corner_box, off, solve_counted, targets},
    *,
};
use crate::geometry::meet_solver::ConstructiveCause;

/// `Vol/W^3` of the corner box (table and culet 0.6, or `culet`) with its facet on
/// `level`. Level 0 cuts nothing, level 1 removes `h^3 / 3`, level 2 the wedge below.
fn corner_vol_w3(level: usize, culet: f64) -> f64 {
    let height = 0.6 + culet;
    let root = std::f64::consts::SQRT_2;
    let removed = match level {
        0 => 0.0,
        1 => height.powi(3) / 3.0,
        _ => (8.0 - root.mul_add(-height, 2.0).powi(3)) / (6.0 * root),
    };
    4.0_f64.mul_add(height, -removed) / 8.0
}

fn printed_volume_and_height(vol_w3: f64, hw: f64) -> ExternalProportions {
    ExternalProportions {
        vol_w3: Some(vol_w3),
        hw: Some(hw),
        ..Default::default()
    }
}

fn score(level: usize, culet: f64, printed: &ExternalProportions) -> f64 {
    let volume = off(
        corner_vol_w3(level, culet),
        printed.vol_w3.expect("printed"),
    );
    let height = off(f64::midpoint(0.6, culet), printed.hw.expect("printed"));
    f64::midpoint(volume, height)
}

fn level_trial(level: usize) -> Trial {
    (BTreeMap::from([(3, level)]), BTreeMap::from([(2, 0.6)]))
}

fn anchor_trial(culet: f64) -> Trial {
    (BTreeMap::new(), BTreeMap::from([(2, culet)]))
}

/// The level trials and the four fine steps of a first round from culet 0.6.
fn first_round() -> Vec<Trial> {
    let mut trials = vec![level_trial(0), level_trial(2)];
    trials.extend(ANCHOR_FINE_STEPS.map(|step| anchor_trial(0.6 * step)));
    trials
}

/// Fails when the first improvement is kept although a later trial beats it, or
/// the losing level override reaches the published facts.
#[test]
fn a_later_anchor_step_beats_an_earlier_level_move() {
    let tiers = corner_box(0.6, 0.6);
    let printed = printed_volume_and_height(0.5, 0.58);
    let ctx = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[2], &control)
        .expect("an unused control never cancels");
    let culet = 0.6 * 0.93;
    assert!(score(2, 0.6, &printed) < score(1, 0.6, &printed));
    assert!(score(1, culet, &printed) < score(2, 0.6, &printed));
    assert!(search.greedy_round(&control).expect("an unused control"));
    assert_eq!(search.trials, first_round());
    assert_eq!(search.level_overrides, BTreeMap::new());

    let (solved, facts, report) = search.publish(&control).expect("an unused control");
    assert_eq!(solved[2].mast.to_bits(), culet.to_bits());
    assert_close(
        solved[3].mast,
        std::f64::consts::FRAC_1_SQRT_2.mul_add(-culet, 1.0),
    );
    assert_eq!(facts[3].constructive.cause, ConstructiveCause::RankOne);
    assert_eq!(report.overrides_applied, 0);
    assert_eq!(report.anchor_moves_applied, 1);
    assert_eq!(report.pipeline_runs, 7);
    assert_close(report.initial_score, score(1, 0.6, &printed));
    assert_close(report.score_after_calibration, score(1, 0.6, &printed));
    assert_close(report.final_score, score(1, culet, &printed));
}

/// Fails when a later, weaker improvement replaces the best one, when its state
/// leaks into the result, or when a forced tier or an anchor gets a level move.
#[test]
fn a_level_move_survives_weaker_anchor_improvements() {
    let tiers = corner_box(0.6, 0.6);
    let printed = printed_volume_and_height(0.47, 0.59);
    let ctx = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[2], &control)
        .expect("an unused control never cancels");
    assert!(score(1, 0.6 * 0.93, &printed) < score(1, 0.6, &printed));
    assert!(score(2, 0.6, &printed) < score(1, 0.6 * 0.93, &printed));
    let first: Vec<usize> = search
        .candidate_moves()
        .iter()
        .filter_map(|mv| match *mv {
            RepairMove::Level(tier, _) => Some(tier),
            RepairMove::Anchor(..) => None,
        })
        .collect();
    assert_eq!(first, [3, 3], "anchors 0 to 2 get no level move");
    assert!(search.greedy_round(&control).expect("an unused control"));
    assert_eq!(search.trials, first_round());
    let next = search.candidate_moves();
    assert_eq!(next.len(), ANCHOR_FINE_STEPS.len());
    assert!(next.iter().all(|mv| matches!(mv, RepairMove::Anchor(2, _))));

    let (solved, facts, report) = search.publish(&control).expect("an unused control");
    assert_eq!(solved[2].mast.to_bits(), 0.6_f64.to_bits());
    assert_close(solved[3].mast, std::f64::consts::FRAC_1_SQRT_2 * 0.6);
    assert_eq!(
        facts[3].constructive.cause,
        ConstructiveCause::RepairOverride
    );
    assert_eq!(report.overrides_applied, 1);
    assert_eq!(report.anchor_moves_applied, 0);
    assert_close(report.final_score, score(2, 0.6, &printed));
}

/// Fails when a round goes on after an accepted trial. The printed figures are
/// those of level 2, the second trial.
#[test]
fn an_accepted_level_move_ends_the_round_at_once() {
    let tiers = corner_box(0.6, 0.6);
    let printed = printed_volume_and_height(corner_vol_w3(2, 0.6), 0.6);
    let ctx = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[2], &control)
        .expect("an unused control never cancels");
    assert!(!search.greedy_round(&control).expect("an unused control"));
    assert_eq!(search.trials, [level_trial(0), level_trial(2)]);
    let (_, _, report) = search.publish(&control).expect("an unused control");
    assert!(report.accepted, "{report:?}");
    assert_eq!(report.overrides_applied, 1);
    assert_eq!(report.pipeline_runs, 3);
}

/// Fails when the later of two equal trials wins, or a losing trial's culet stays.
/// Two identical culet anchors make each step on one equal the step on the other bit for
/// bit, and the step 0.93 improves less than the step 0.965.
#[test]
fn the_first_of_two_equal_winners_is_published() {
    let mut tiers = box_tiers(0.6, 0.6);
    let second = tiers[2].clone();
    tiers.insert(2, second);
    // [girdle, table, culet, culet]
    let printed = targets(0.585, Some(1.25));
    let (solved, report, runs) = solve_counted(4, &tiers, &printed, &[2, 3]);
    let score = |culet: f64| f64::midpoint(off(f64::midpoint(0.6, culet), 0.585), 0.2);
    let winner = 0.6 * 0.965;
    assert!(score(winner) < score(0.6 * 0.93));
    assert!(score(0.6 * 0.93) < score(0.6));
    assert_eq!(solved[2].mast.to_bits(), winner.to_bits());
    assert_eq!(solved[3].mast.to_bits(), 0.6_f64.to_bits());
    assert_eq!(solved[1].mast.to_bits(), 0.6_f64.to_bits());
    assert_eq!(report.anchor_moves_applied, 1);
    assert_close(report.initial_score, score(0.6));
    assert_close(report.score_after_calibration, score(0.6));
    assert_close(report.final_score, score(winner));
    // The plain run, eight coarse trials and two rounds of eight fine steps.
    assert_eq!((report.pipeline_runs, runs), (25, 25));
}
