//! One sweep taken one decision at a time and several at once: what is committed, counted and
//! offered, how the width learns, and where a sweep or a descent stops.

use super::{
    super::test_support::{Rig, anchored_options},
    *,
};
use crate::optimize::{
    search::{splitmix64_next, sweep::seam},
    tests::fixtures::{brilliant, yield_only_weights},
};
use pleochroma::share_out::refuse_helpers;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
};

/// The step of the direct sweeps, in degrees.
const STEP: f64 = 0.5;

fn config() -> OptimizeConfig {
    OptimizeConfig {
        weights: yield_only_weights(),
        initial_step_deg: 1.0,
        min_step_deg: 0.25,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    }
}

fn rig_of(options: OptimizeOptions) -> Rig {
    let rig = Rig::new(brilliant(), config(), options);
    assert_eq!(rig.baseline.free, [1, 2, 3, 5, 6], "premise");
    rig
}

fn rig() -> Rig {
    rig_of(anchored_options(&brilliant()))
}

/// A width that works out `now` decisions at once (a power of two, at most four).
fn width_of(now: usize) -> Width {
    seam::force(Some(4));
    let mut width = Width::new(8);
    seam::force(None);
    while width.of(100) < now {
        width.learn(false);
    }
    width
}

/// The axial line search and the five free tiers.
fn all_tasks() -> Vec<SweepTask> {
    std::iter::once(SweepTask::Axial)
        .chain([1, 2, 3, 5, 6].map(SweepTask::Tier))
        .collect()
}

struct Swept {
    improved: bool,
    current: Design,
    score: f32,
    evaluations: usize,
    cancelled: bool,
    width: usize,
    pool: Vec<(Vec<u64>, u32)>,
    reports: Vec<usize>,
}

/// One sweep over `tasks` from the start at `score`, `width` decisions at once.
fn sweep(
    rig: &Rig,
    tasks: &[SweepTask],
    score: f32,
    width: usize,
    max_evaluations: usize,
    cancel_at_report: Option<usize>,
) -> Swept {
    let cancel = AtomicBool::new(false);
    let reports = RefCell::new(Vec::new());
    let on_progress = |evaluations: usize, _: SearchStage| {
        reports.borrow_mut().push(evaluations);
        if Some(reports.borrow().len()) == cancel_at_report {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let ctx = rig.ctx(Some(&cancel));
    let run = Sweeps {
        ctx: &ctx,
        baseline: &rig.baseline,
        hooks: &hooks,
        max_evaluations,
    };
    let mut descent = Descent {
        current: rig.design.clone(),
        score,
        evaluations: 0,
        pool: CandidatePool::new(rig.options.pool_capacity(), 0.125),
        width: width_of(width),
        cancelled: false,
    };
    let improved = descent.sweep(tasks, STEP, &run);
    Swept {
        improved,
        current: descent.current,
        score: descent.score,
        evaluations: descent.evaluations,
        cancelled: descent.cancelled,
        width: descent.width.of(100),
        pool: descent
            .pool
            .into_entries()
            .into_iter()
            .map(|e| {
                let bits = e.angles.iter().copied().map(f64::to_bits).collect();
                (bits, e.score.to_bits())
            })
            .collect(),
        reports: reports.into_inner(),
    }
}

/// The pavilion main's angle after stretching the whole stone by `steps` axial steps of
/// [`STEP`]: `tan a' = exp(steps * step) * tan 41`.
fn main_after(steps: f64) -> f64 {
    let factor = (steps * STEP.to_radians()).exp();
    -(factor * 41.0_f64.to_radians().tan()).atan().to_degrees()
}

/// How far, in degrees, the projection of one axial try may leave an angle from the plain
/// stretch. The stretch scales the girdle's mean height (0.0065 above the origin) by 0.0088,
/// which the girdle gauge refuses; the correction moves planes by those 5.7e-5 at most, which
/// at the stone's reach of 1.02 is a turn of 0.0032 degrees. (The pavilion main needs no turn:
/// its column of the correction is the rounding of the `f32` planes, and takes a share.)
const SETTLED_DEG: f64 = 3.3e-3;

/// The candidate a decision would commit.
fn best_of(decided: &Decided) -> &Design {
    let best = decided.found.best.expect("the decision gains");
    &decided.found.accepted[best].0
}

/// The decisions `batch` worked out from `current` with a score every candidate beats.
fn decide(rig: &Rig, current: &Design, batch: &[SweepTask], left: usize) -> Vec<Decided> {
    let ctx = rig.ctx(None);
    sweep::decide_batch(
        batch,
        &SweepState {
            current,
            score: f32::MAX,
            step_deg: STEP,
            left,
            ctx: &ctx,
        },
    )
}

/// The axial family is searched along its line: a gain at the first stretch does not hide a
/// larger one further out, and the budget cuts the line short. Fails when the first stretch
/// that helps is taken.
#[test]
fn the_line_search_takes_the_best_stretch_the_budget_pays_for() {
    let rig = rig();
    let settles_at =
        |angle: f64, steps: f64| (angle - main_after(steps)).abs() < steps * SETTLED_DEG;
    let [_, first_gain] = [(100, 4, 2.0), (2, 2, 1.0)].map(|(left, tried, steps)| {
        let decided = decide(&rig, &rig.design, &[SweepTask::Axial], left);
        assert_eq!(decided[0].found.evaluations, tried);
        let main = best_of(&decided[0]).tiers[5].angle_deg;
        assert!(
            settles_at(main, steps),
            "left {left}: the pavilion main stands at {main}, not {}",
            main_after(steps)
        );
        main
    });
    assert!(
        !settles_at(first_gain, 2.0),
        "returning the first gain also on the full budget fails the angle check"
    );
}

/// An early gain throws away the decision worked out beside it, which is made again from
/// the new state. Fails when the stale result is read or counted.
#[test]
fn a_gain_makes_the_decisions_behind_it_again_from_the_new_state() {
    let rig = rig();
    let tasks = [SweepTask::Axial, SweepTask::Axial];
    drop(seam::take_axial());

    let swept = sweep(&rig, &tasks, f32::MAX, 2, 100, None);

    let axial = seam::take_axial();
    assert_eq!(
        swept.evaluations, 8,
        "the thrown-away search is not counted"
    );
    assert_eq!(swept.reports, [4, 8]);
    assert!(swept.improved);

    // The calling thread's log: four stretches from the start, then four from the stone the
    // first decision committed.
    let stale = decide(&rig, &rig.design, &tasks, 100);
    let committed = best_of(&stale[0]);
    assert_eq!(axial.len(), 8);
    assert!(axial[..4].iter().all(|t| (t.1[5] + 41.0).abs() < 1e-12));
    let main = committed.tiers[5].angle_deg.to_bits();
    assert!(axial[4..].iter().all(|t| t.1[5].to_bits() == main));

    // What consuming the stale decision would have given differs from the fresh one.
    let fresh = decide(&rig, committed, &tasks[1..], 100);
    assert_eq!(&swept.current, best_of(&fresh[0]));
    assert_ne!(best_of(&stale[1]), best_of(&fresh[0]));
}

/// Several decisions at once commit, count and offer exactly what one at a time does.
/// Fails when the width shows in the result or in the telemetry.
#[test]
fn a_wide_sweep_ends_where_the_serial_sweep_ends() {
    let (serial, serial_counted) = wide_or_serial(1);
    let (wide, wide_counted) = wide_or_serial(4);

    assert!(serial.improved, "premise: a deeper stone yields more");
    assert_eq!(wide.current, serial.current);
    assert_eq!(wide.score.to_bits(), serial.score.to_bits());
    assert_eq!(wide.evaluations, serial.evaluations);
    assert_eq!(wide.reports, serial.reports);
    assert_eq!(wide.pool, serial.pool);
    assert_eq!(wide.improved, serial.improved);
    assert_eq!(wide_counted, serial_counted);
}

/// One sweep of every task from the start, `width` decisions at once, with what the run's
/// telemetry counted.
fn wide_or_serial(width: usize) -> (Swept, impl PartialEq + std::fmt::Debug) {
    let rig = rig();
    let start = rig.baseline.before_score_fast;
    let swept = sweep(&rig, &all_tasks(), start, width, 1000, None);
    let diagnostics = rig.baseline.preservation.diagnostics();
    let counted = (
        diagnostics.phase_calls,
        diagnostics.iterations,
        diagnostics.rejected,
    );
    (swept, counted)
}

/// A batch has a decision for every task, whoever worked it out, and counts as one with
/// helpers does.
#[test]
fn a_refused_decision_is_worked_out_in_its_turn() {
    let rig = rig();
    let batch = || {
        decide(&rig, &rig.design, &all_tasks(), 100)
            .iter()
            .map(|decided| {
                let scores: Vec<u32> = decided
                    .found
                    .accepted
                    .iter()
                    .map(|(_, score)| score.to_bits())
                    .collect();
                (
                    decided.found.evaluations,
                    decided.found.best,
                    scores,
                    decided.counted.is_some(),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = batch();
    assert_eq!(expected.len(), 6);
    assert!(!expected[0].3 && expected[1..].iter().all(|decided| decided.3));
    // One refusal ends the starts, and each tier decision left to this thread asks once more
    // for the helper of its second direction.
    for (granted, refusals) in [(2, 4), (0, 6)] {
        let refused = refuse_helpers(granted);
        assert_eq!(batch(), expected, "{granted} helpers");
        assert_eq!(refused.refused(), refusals, "{granted} helpers");
    }

    let (wide, wide_counted) = wide_or_serial(4);
    let refused = refuse_helpers(0);
    let (alone, alone_counted) = wide_or_serial(4);
    assert!(refused.refused() > 0);
    assert_eq!(alone.current, wide.current);
    assert_eq!(alone.score.to_bits(), wide.score.to_bits());
    assert_eq!(alone.evaluations, wide.evaluations);
    assert_eq!(alone.reports, wide.reports);
    assert_eq!(alone.pool, wide.pool);
    assert_eq!(alone_counted, wide_counted);
}

/// A quiet sweep reads every decision, commits nothing and widens. Fails when a sweep
/// without a gain changes the stone or stays narrow.
#[test]
fn a_quiet_sweep_reads_everything_and_widens() {
    let rig = rig();

    let swept = sweep(&rig, &all_tasks(), -1.0, 1, 1000, None);

    assert!(!swept.improved && !swept.cancelled);
    assert_eq!(swept.current, rig.design);
    assert_eq!(swept.evaluations, 14);
    assert_eq!(swept.reports, [4, 6, 8, 10, 12, 14]);
    assert_eq!(swept.width, 4);
}

/// The budget and a cancel stop a sweep in the middle of a batch: what was worked out
/// past that point is not counted. Fails when the rest of the batch is read.
#[test]
fn the_budget_and_a_cancel_stop_in_the_middle_of_a_batch() {
    let rig = rig();

    let spent = sweep(&rig, &all_tasks(), -1.0, 4, 5, None);
    assert_eq!(spent.reports, [4, 6]);
    assert_eq!(spent.evaluations, 6, "the pair that began below the budget");
    assert!(!spent.cancelled);

    let short = sweep(&rig, &all_tasks(), -1.0, 4, 3, None);
    assert_eq!(short.reports, [3], "the line search ends at the budget");
    assert_eq!(short.evaluations, 3);

    let stopped = sweep(&rig, &all_tasks(), -1.0, 4, 1000, Some(2));
    assert_eq!(stopped.reports, [4, 6]);
    assert_eq!(stopped.evaluations, 6);
    assert!(stopped.cancelled);
    assert_eq!(stopped.current, rig.design);
}

/// C6/02: the coordinate stage offers every state it accepts, also one that reads worse than the
/// start on screening: only the `Full` ratings decide against the start. The start is given a
/// screening score below every yield loss, so no state beats it. Fails when
/// [`Descent::read`] offers only the states that beat the start on screening.
#[test]
fn a_coordinate_state_that_reads_worse_on_screening_still_reaches_the_pool() {
    let mut rig = rig();
    rig.baseline.before_score_fast = -1.0;

    let swept = sweep(&rig, &all_tasks(), -1.0, 1, 1000, None);

    assert!(!swept.improved && swept.current == rig.design, "premise");
    assert!(!swept.pool.is_empty(), "an accepted state is kept");
    assert!(
        swept
            .pool
            .iter()
            .all(|&(_, score)| f32::from_bits(score) > rig.baseline.before_score_fast)
    );
}

/// C6/02: the polish stage offers every point it accepts, also one that reads worse than the
/// start on screening. No point beats the score the stage starts from or the start's, so the
/// design stays. Fails when [`run_polish_stage`] offers only the points that beat the start on
/// screening.
#[test]
fn a_polish_point_that_reads_worse_on_screening_still_reaches_the_pool() {
    let mut rig = rig();
    rig.baseline.before_score_fast = -1.0;
    let config = OptimizeConfig {
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: Some(12),
        ..config()
    };
    let coord = CoordinateStageOutcome {
        design: rig.design.clone(),
        score: -1.0,
        evaluations: 0,
        cancelled: false,
        pool: CandidatePool::new(rig.options.pool_capacity(), 0.125),
    };

    let outcome = run_polish_stage(
        &rig.baseline,
        &config,
        &rig.ctx(None),
        &SearchHooks::default(),
        coord,
    );

    assert_eq!(outcome.current, rig.design, "premise: nothing is adopted");
    let entries = outcome.pool.entries();
    assert!(!entries.is_empty(), "an accepted point is kept");
    assert!(
        entries
            .iter()
            .all(|entry| entry.score > rig.baseline.before_score_fast)
    );
}

/// One descent from the start that nothing can improve.
fn quiet_descent(rig: &Rig, config: &OptimizeConfig, seed: u64) -> (usize, Vec<usize>) {
    let reports = RefCell::new(Vec::new());
    let on_progress = |evaluations: usize, _: SearchStage| {
        reports.borrow_mut().push(evaluations);
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let outcome = run_search(
        &rig.design,
        config,
        &rig.ctx(None),
        &rig.baseline,
        CandidatePool::new(rig.options.pool_capacity(), 0.125),
        &hooks,
        &StartRun {
            max_evaluations: 1000,
            seed,
            initial_score: -1.0,
            threads: 1,
        },
    );
    assert_eq!(outcome.design, rig.design);
    (outcome.evaluations, reports.into_inner())
}

/// Every quiet sweep halves the step, the four axial stretches open it, and the polish
/// takes over only below its threshold, not at it. Fails on a non-strict handoff.
#[test]
fn quiet_sweeps_halve_the_step_until_the_floor_or_below_the_polish_threshold() {
    let rig = rig();
    for (threshold, sweeps) in [(None, 3), (Some(0.5), 2), (Some(0.51), 1)] {
        let config = OptimizeConfig {
            polish_start_step_deg: threshold,
            ..config()
        };
        drop(seam::take_axial());
        let (evaluations, _) = quiet_descent(&rig, &config, 0);
        let signs: Vec<f64> = seam::take_axial().iter().map(|entry| entry.0).collect();
        assert_eq!(evaluations, 14 * sweeps, "{threshold:?}");
        assert_eq!(
            signs,
            [1.0, -1.0, 2.0, -2.0].repeat(sweeps),
            "{threshold:?}"
        );
    }
}

/// A Fisher-Yates shuffle of five slots on `splitmix64`, written here so the expected order
/// does not come from [`seeded_permutation`].
fn shuffled_five(seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..5).collect();
    let mut state = seed;
    for i in (1..5_u64).rev() {
        let j = splitmix64_next(&mut state) % (i + 1);
        let at = |v: u64| usize::try_from(v).expect("below five");
        order.swap(at(i), at(j));
    }
    order
}

/// Each sweep visits the tiers in the order its seed and sweep number shuffle them. The
/// upper girdle may only step down here, so its pair spends one evaluation and shows where it
/// came. Fails when the sweep index or the seed does not reach the order.
#[test]
fn the_tiers_are_visited_in_the_seeded_order_of_each_sweep() {
    // The published first outputs of SplitMix64 from a zero state.
    let mut state = 0;
    for expected in [
        0xE220_A839_7B1D_CDAF_u64,
        0x6E78_9E6A_A1B9_65F4,
        0x06C4_5D18_8009_454F,
    ] {
        assert_eq!(splitmix64_next(&mut state), expected);
    }
    let mut options = anchored_options(&brilliant());
    options.angle_bounds.insert(3, (36.0, 41.0));
    let rig = rig_of(options);
    let mut positions = Vec::new();
    for seed in [0_u64, 1] {
        let (evaluations, reports) = quiet_descent(&rig, &config(), seed);
        assert_eq!(evaluations, 39, "three sweeps of thirteen");
        let steps: Vec<usize> = std::iter::once(0)
            .chain(reports.iter().copied())
            .zip(&reports)
            .map(|(before, &after)| after - before)
            .collect();
        for (sweep_index, sweep) in (0_u64..).zip(steps.chunks(6)) {
            let order = shuffled_five(seed ^ sweep_index.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let at = order.iter().position(|&slot| slot == 2).expect("slot 2");
            let mut expected = [4, 2, 2, 2, 2, 2];
            expected[1 + at] = 1;
            assert_eq!(sweep, expected, "seed {seed}, sweep {sweep_index}");
            positions.push(at);
        }
    }
    assert!(
        positions.iter().any(|&at| at != 2),
        "permuted: {positions:?}"
    );
}
