//! Tests for the multi-start search: the Halton points and the start box, the generic
//! driver on a synthetic two-basin function (no `Design`), and the real search end to
//! end on the anchored fixture (yield-only objective, small budgets).

use super::{
    super::{
        OptimizeConfig, OptimizeOptions, OptimizeResult, SearchHooks, SearchStage,
        effective_starts, free_tier_indices_with, inclusive_max_evaluations_for,
        multistart::{
            DescentRun, DriverHooks, MultiOutcome, MultiSpec, StartEngine, StartPoint, StartState,
            halton_points, map_point, run_multistart, screening_draws,
        },
        optimize_design_with,
        pool::CandidatePool,
        space::SearchSpace,
    },
    anchored::anchored_options,
    fixtures::{imported_rbc, yield_only_weights},
    stand_ins,
};
use crate::design::Design;
use pleochroma::optics::materials::GemMaterial;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
#[cfg(not(target_arch = "wasm32"))]
use std::{collections::BTreeSet, sync::Mutex};

// --- Halton points ---

#[test]
fn halton_points_are_deterministic_per_seed_and_differ_between_seeds() {
    let a = halton_points(7, 5, 16);
    assert_eq!(a, halton_points(7, 5, 16));
    let b = halton_points(8, 5, 16);
    assert_eq!(a.len(), b.len());
    assert_ne!(a, b, "the scrambling shift depends on the seed");
}

#[test]
fn halton_points_fill_the_unit_cube_without_repeats() {
    let points = halton_points(3, 4, 32);
    assert_eq!(points.len(), 32);
    for point in &points {
        assert_eq!(point.len(), 4);
        assert!(point.iter().all(|&u| (0.0..1.0).contains(&u)));
    }
    for (i, a) in points.iter().enumerate() {
        for b in &points[i + 1..] {
            assert_ne!(a, b, "a Halton sequence never repeats a point");
        }
    }
    // The first points do not depend on how many are asked for.
    assert_eq!(points[..8], halton_points(3, 4, 8)[..]);
}

/// A base above the draw count must not read every draw as `index / base`. Such a
/// dimension would be one linear ramp (all consecutive steps equal modulo one), shared by
/// every neighbour; the scrambled digits give it varied steps.
#[test]
fn halton_dimensions_with_a_base_above_the_draw_count_are_not_linear_ramps() {
    let draws = 16;
    let dims = 20;
    let points = halton_points(9, dims, draws);
    // The first six bases (2..13) are below the draw count; bases 17.. are not.
    for dim in 6..dims {
        let mut steps: Vec<u64> = points
            .windows(2)
            .map(|pair| {
                let step = pair[1][dim] - pair[0][dim];
                ((step - step.floor()) * 1e6).round().to_bits()
            })
            .collect();
        steps.sort_unstable();
        steps.dedup();
        assert!(
            steps.len() >= 4,
            "dimension {dim} moves in lockstep with a linear ramp: {steps:?}"
        );
    }
}

#[test]
fn halton_points_fall_back_to_uniforms_beyond_a_hundred_dimensions() {
    let points = halton_points(1, 120, 3);
    assert_eq!(points.len(), 3);
    assert!(
        points
            .iter()
            .all(|p| p.len() == 120 && p.iter().all(|&u| (0.0..1.0).contains(&u)))
    );
    assert_ne!(points[0], points[1]);
}

#[test]
fn mapped_points_stay_inside_their_boxes_and_local_ones_hug_the_incumbent() {
    let boxes = [(-9.0, 9.0), (40.0, 60.0)];
    let incumbent = [-6.0, 50.0];
    for point in halton_points(5, 2, 24) {
        let global = map_point(&point, &incumbent, &boxes, false);
        let local = map_point(&point, &incumbent, &boxes, true);
        for (angle, &(low, high)) in global.iter().chain(&local).zip(boxes.iter().cycle()) {
            assert!(*angle >= low && *angle <= high);
        }
        // 30 % of the reach: at most 0.3 * 15 = 4.5 and 0.3 * 10 = 3 from the incumbent.
        assert!((local[0] - incumbent[0]).abs() <= 4.5 + 1e-9);
        assert!((local[1] - incumbent[1]).abs() <= 3.0 + 1e-9);
    }
}

// --- The start box ---

#[test]
fn the_start_box_is_the_tiers_bounds_or_the_default_range_on_its_own_side() {
    let mut options = OptimizeOptions::default();
    options.angle_bounds.insert(2, (4.0, -3.0));
    let space = SearchSpace::new(&options, BTreeMap::new());
    assert_eq!(space.start_box(2, 0.7), (-3.0, 4.0));
    assert_eq!(space.start_box(0, 52.0), (47.0, 57.0));
    assert_eq!(space.start_box(0, 3.0), (0.5, 8.0));
    assert_eq!(space.start_box(0, 88.0), (83.0, 89.5));
    assert_eq!(space.start_box(0, -40.0), (-45.0, -35.0));
    assert_eq!(space.start_box(0, -88.0), (-89.5, -83.0));
}

#[test]
fn the_cost_rule_gives_every_start_four_sweeps() {
    let config = OptimizeConfig {
        max_evaluations: 200,
        starts: 8,
        ..OptimizeConfig::default()
    };
    // 7 free tiers: 8 * 7 = 56 evaluations per start, so 200 affords three.
    assert_eq!(effective_starts(&config, 7), 3);
    assert_eq!(effective_starts(&config, 25), 1);
    assert_eq!(effective_starts(&OptimizeConfig::default(), 7), 1);
    assert_eq!(screening_draws(1), 0);
    assert_eq!(screening_draws(3), 8);
    assert_eq!(screening_draws(32), 64);
}

// --- The driver on a synthetic objective ---

/// A narrow trap at (-6, -6) worth 5 (the incumbent sits in it) and a wide bowl with its
/// minimum 0 at (6, 6): a single coordinate descent from the trap never leaves it.
struct TwoBasins;

impl TwoBasins {
    fn value(angles: &[f64]) -> f32 {
        let (trap_x, trap_y) = (angles[0] + 6.0, angles[1] + 6.0);
        let (bowl_x, bowl_y) = (angles[0] - 6.0, angles[1] - 6.0);
        let trap = trap_x.mul_add(trap_x, trap_y * trap_y);
        let bowl = bowl_x.mul_add(bowl_x, bowl_y * bowl_y);
        pleochroma::cast::f64_to_f32(50.0_f64.mul_add(trap, 5.0).min(0.5 * bowl))
    }
}

impl StartEngine for TwoBasins {
    fn score(&self, angles: &[f64]) -> Option<f32> {
        Some(Self::value(angles))
    }

    fn descend(&self, run: &DescentRun<'_>, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        let mut point = run.angles.to_vec();
        let mut score = run.score;
        let mut step = 2.0;
        let mut evaluations = 0usize;
        while step >= 0.125 && evaluations < run.max_evaluations {
            let mut improved = false;
            for axis in 0..point.len() {
                for delta in [step, -step] {
                    let mut trial = point.clone();
                    trial[axis] += delta;
                    let trial_score = Self::value(&trial);
                    evaluations += 1;
                    progress(evaluations, SearchStage::Coordinate);
                    if trial_score < score {
                        point = trial;
                        score = trial_score;
                        improved = true;
                    }
                }
            }
            if !improved {
                step /= 2.0;
            }
        }
        // The end point is the probe of the driver tests: it is the one state of the start's
        // pool, so the merged pool's best entry is the best start's end point.
        let mut pool = self.new_pool();
        pool.offer(point, score);
        StartState {
            design: None,
            score,
            evaluations,
            polish_evaluations: 0,
            polish_improvement: 0.0,
            cancelled: false,
            pool,
        }
    }

    fn polish(&self, state: &StartState, _progress: &dyn Fn(usize, SearchStage)) -> StartState {
        state.clone()
    }

    fn new_pool(&self) -> CandidatePool {
        CandidatePool::new(3, 0.5)
    }
}

/// The free angles the best start of a [`TwoBasins`] run ended on: the best state of the merged
/// pool, which holds each start's end point (see [`TwoBasins::descend`]).
fn best_angles(outcome: &MultiOutcome) -> Vec<f64> {
    outcome
        .pool
        .entries()
        .first()
        .expect("every descent offers its end point")
        .angles
        .clone()
}

fn two_basin_run(max_lanes: usize, starts: usize) -> (MultiOutcome, Vec<(usize, SearchStage)>) {
    let spec = MultiSpec {
        starts,
        max_lanes,
        budget: 400,
        polish_keep: 1,
        seed: 11,
        separation_deg: 0.5,
        cancel: None,
    };
    let incumbent = StartPoint {
        angles: vec![-6.0, -6.0],
        score: TwoBasins::value(&[-6.0, -6.0]),
    };
    let reports = RefCell::new(Vec::new());
    let report = |evaluations: usize, stage: SearchStage| {
        reports.borrow_mut().push((evaluations, stage));
    };
    let outcome = run_multistart(
        &TwoBasins,
        &spec,
        &incumbent,
        &[(-9.0, 9.0), (-9.0, 9.0)],
        &DriverHooks {
            report: Some(&report),
            on_start: None,
        },
    );
    (outcome, reports.into_inner())
}

#[test]
fn several_starts_find_the_deeper_basin_the_single_descent_misses() {
    let incumbent = [-6.0, -6.0];
    let single = TwoBasins.descend(
        &DescentRun {
            angles: &incumbent,
            score: TwoBasins::value(&incumbent),
            max_evaluations: 400,
            seed: 11,
            threads: 2,
        },
        &|_, _| {},
    );
    assert_eq!(single.score, 5.0, "the trap holds a descent from inside it");

    let (outcome, _) = two_basin_run(1, 4);
    let best_score = TwoBasins::value(&best_angles(&outcome));
    assert!(
        best_score < 1.0,
        "a drawn start must reach the wide bowl, got {best_score}"
    );
    assert_ne!(outcome.best_start, 0);
    assert!(outcome.starts_run >= 2);
    assert!((best_angles(&outcome)[0] - 6.0).abs() < 2.0);
}

#[test]
fn the_driver_gives_the_same_outcome_for_any_lane_count() {
    let (one, one_reports) = two_basin_run(1, 4);
    let (four, four_reports) = two_basin_run(4, 4);
    assert_eq!(best_angles(&one), best_angles(&four));
    assert_eq!(one.evaluations, four.evaluations);
    assert_eq!(one.starts_run, four.starts_run);
    assert_eq!(one.best_start, four.best_start);
    assert_eq!(one.polish_evaluations, four.polish_evaluations);

    // The screening reports come first and the counter never goes back. One lane reports every
    // draw; with several lanes the calling thread reports after each draw it ran itself, with
    // the total of every draw finished so far.
    let draws = screening_draws(4);
    assert!(
        one_reports[..draws]
            .iter()
            .enumerate()
            .all(|(i, &(count, stage))| count == i + 1 && stage == SearchStage::Screening),
        "one lane reports every draw in turn"
    );
    let four_screening = four_reports
        .iter()
        .take_while(|&&(_, stage)| stage == SearchStage::Screening)
        .count();
    assert!(
        (1..=draws).contains(&four_screening),
        "the calling thread's lane reports its own draws: {four_screening} of {draws}"
    );
    for reports in [&one_reports, &four_reports] {
        assert!(reports.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    }
}

/// [`TwoBasins`] that records the threads its draws are scored on.
#[cfg(not(target_arch = "wasm32"))]
struct ThreadNotingBasins {
    threads: Mutex<BTreeSet<String>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl StartEngine for ThreadNotingBasins {
    fn score(&self, angles: &[f64]) -> Option<f32> {
        self.threads
            .lock()
            .expect("the thread set is not poisoned")
            .insert(format!("{:?}", std::thread::current().id()));
        TwoBasins.score(angles)
    }

    fn descend(&self, run: &DescentRun<'_>, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        TwoBasins.descend(run, progress)
    }

    fn polish(&self, state: &StartState, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        TwoBasins.polish(state, progress)
    }

    fn new_pool(&self) -> CandidatePool {
        TwoBasins.new_pool()
    }
}

/// The screening draws are tasks over the lanes (draw `i` belongs to lane `i % lanes`),
/// not a serial loop on the calling thread. With four lanes the draws are scored on four
/// threads; with one lane on the calling thread alone. The outcome is the same either way
/// (see the lane-count test above).
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_screening_draws_run_on_the_lanes() {
    let scored_on = |max_lanes: usize| {
        let engine = ThreadNotingBasins {
            threads: Mutex::new(BTreeSet::new()),
        };
        let spec = MultiSpec {
            starts: 4,
            max_lanes,
            budget: 400,
            polish_keep: 1,
            seed: 11,
            separation_deg: 0.5,
            cancel: None,
        };
        let incumbent = StartPoint {
            angles: vec![-6.0, -6.0],
            score: TwoBasins::value(&[-6.0, -6.0]),
        };
        let _ = run_multistart(
            &engine,
            &spec,
            &incumbent,
            &[(-9.0, 9.0), (-9.0, 9.0)],
            &DriverHooks {
                report: None,
                on_start: None,
            },
        );
        engine.threads.into_inner().expect("not poisoned").len()
    };
    assert_eq!(scored_on(1), 1, "one lane scores on the calling thread");
    assert_eq!(
        scored_on(4),
        4,
        "four lanes score the draws on four threads"
    );
}

/// [`TwoBasins`] that counts its polish calls.
struct CountingBasins {
    polishes: AtomicUsize,
}

impl StartEngine for CountingBasins {
    fn score(&self, angles: &[f64]) -> Option<f32> {
        TwoBasins.score(angles)
    }

    fn descend(&self, run: &DescentRun<'_>, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        TwoBasins.descend(run, progress)
    }

    fn polish(&self, state: &StartState, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        self.polishes.fetch_add(1, Ordering::Relaxed);
        TwoBasins.polish(state, progress)
    }

    fn new_pool(&self) -> CandidatePool {
        TwoBasins.new_pool()
    }
}

/// A run polishes at most its effective start count of states. Descents that stop early
/// leave budget for extra waves, so there can be more states than starts.
#[test]
fn no_more_starts_are_polished_than_the_run_has_effective_starts() {
    let engine = CountingBasins {
        polishes: AtomicUsize::new(0),
    };
    let spec = MultiSpec {
        starts: 4,
        max_lanes: 1,
        budget: 400,
        polish_keep: 10,
        seed: 11,
        separation_deg: 0.5,
        cancel: None,
    };
    let incumbent = StartPoint {
        angles: vec![-6.0, -6.0],
        score: TwoBasins::value(&[-6.0, -6.0]),
    };
    let outcome = run_multistart(
        &engine,
        &spec,
        &incumbent,
        &[(-9.0, 9.0), (-9.0, 9.0)],
        &DriverHooks {
            report: None,
            on_start: None,
        },
    );
    let polishes = engine.polishes.load(Ordering::Relaxed);
    assert!(
        polishes <= spec.starts,
        "{polishes} polishes for {} effective starts",
        spec.starts
    );
    assert!((1..=outcome.starts_run).contains(&polishes));
}

// --- The real search on the anchored fixture ---

const BOUND_DEG: f64 = 1.0;

fn bounded_options(design: &Design) -> OptimizeOptions {
    let mut options = anchored_options(design);
    options.keep_candidates = 3;
    options.candidate_separation_deg = Some(0.5);
    for index in free_tier_indices_with(design, &options) {
        let angle = design.tiers[index].angle_deg;
        options
            .angle_bounds
            .insert(index, (angle - BOUND_DEG, angle + BOUND_DEG));
    }
    options
}

fn config(max_evaluations: usize, starts: usize, max_lanes: usize) -> OptimizeConfig {
    OptimizeConfig {
        weights: yield_only_weights(),
        seed: 7,
        max_evaluations,
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: Some(12),
        starts,
        max_lanes,
        ..OptimizeConfig::default()
    }
}

struct Fixture {
    design: Design,
    options: OptimizeOptions,
    free: usize,
}

/// The search over `design`, over `only` when given.
fn fixture_of(design: Design, only: Option<[usize; 2]>) -> Fixture {
    let mut options = bounded_options(&design);
    if let Some(only) = only {
        options.only_tiers = Some(only.into());
    }
    let free = free_tier_indices_with(&design, &options).len();
    assert!(free > 0, "the fixture has tiers to search");
    Fixture {
        design,
        options,
        free,
    }
}

/// The stand-in's two mains (a small search), then the library design when there is one.
fn fixtures() -> Vec<Fixture> {
    let mut all = vec![fixture_of(stand_ins::imported(), Some([2, 5]))];
    assert_eq!(all[0].free, 2, "both mains of the stand-in are free");
    all.extend(imported_rbc().map(|design| fixture_of(design, None)));
    all
}

fn run(fixture: &Fixture, config: &OptimizeConfig) -> (OptimizeResult, Vec<SearchStage>) {
    let stages = RefCell::new(Vec::new());
    let on_progress = |_evaluations: usize, stage: SearchStage| stages.borrow_mut().push(stage);
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let result = optimize_design_with(
        &fixture.design,
        &GemMaterial::diamond(),
        config,
        &fixture.options,
        &hooks,
    )
    .expect("the imported design must solve");
    (result, stages.into_inner())
}

#[test]
fn one_start_is_the_search_it_always_was() {
    fixtures().iter().for_each(check_one_start);
}

fn check_one_start(fixture: &Fixture) {
    let (plain, plain_stages) = run(fixture, &config(30, 1, 0));
    let (lanes, _) = run(fixture, &config(30, 1, 5));
    let (zero, _) = run(fixture, &config(30, 0, 0));
    assert!(plain.outcome.evaluations > 0, "the run searched");
    assert_eq!(plain, lanes);
    assert_eq!(plain, zero);
    assert_eq!(plain.starts_run, 1);
    assert_eq!(plain.best_start, 0);
    assert!(!plain_stages.contains(&SearchStage::Screening));
}

/// Stays ignored for the same reason as the budget test below: three starts need
/// `3 * 8 * free` evaluations, twice (serial and parallel), and fewer starts or tiers would
/// not exercise a second lane. The default form is
/// `rich_quartz::the_lesson_does_not_depend_on_the_lane_count`; this library-size form runs on
/// request.
#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn the_result_does_not_depend_on_the_lane_count() {
    fixtures().iter().for_each(check_lane_count);
}

fn check_lane_count(fixture: &Fixture) {
    let budget = 3 * 8 * fixture.free;
    assert_eq!(
        effective_starts(&config(budget, 3, 3), fixture.free),
        3,
        "three descents share the lanes"
    );
    let (serial, _) = run(fixture, &config(budget, 3, 1));
    let (parallel, _) = run(fixture, &config(budget, 3, 3));
    assert!(serial.outcome.evaluations > 0, "the run searched");
    assert_eq!(serial, parallel);
}

/// Stays ignored because a multi-start run needs at least eight evaluations per free
/// tier and start (`effective_starts` degrades below that, see the test after it), so three starts
/// cost `3 * 8 * free` evaluations of the library design at `Fast` fidelity, over 60 s; a
/// smaller fixture would test the single-start fallback instead. The run pins `best_start`
/// to the start of the first candidate: it is a start that ran, and `0` when nothing was
/// found. The default form is
/// `rich_quartz::the_lessons_best_start_is_the_start_that_saw_its_first_candidate`; this
/// library-size form runs on request.
#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn a_multi_start_run_stays_inside_its_inclusive_budget_and_reports_its_starts() {
    fixtures().iter().for_each(check_multi_start_budget);
}

fn check_multi_start_budget(fixture: &Fixture) {
    let budget = 3 * 8 * fixture.free;
    let cfg = config(budget, 3, 2);
    assert_eq!(effective_starts(&cfg, fixture.free), 3);
    let (result, stages) = run(fixture, &cfg);
    assert!((1..=3).contains(&result.starts_run));
    assert!(result.best_start < result.starts_run);
    if result.candidates.is_empty() {
        assert_eq!(
            result.best_start, 0,
            "no candidate names the design's own descent"
        );
    }
    let limit = inclusive_max_evaluations_for(&cfg, fixture.options.keep_candidates, fixture.free);
    assert!(
        result.outcome.evaluations <= limit + 2 * result.starts_run,
        "{} evaluations against a limit of {limit}",
        result.outcome.evaluations
    );
    assert_eq!(stages.first(), Some(&SearchStage::BaselineFull));
    assert!(stages.contains(&SearchStage::Screening));
    assert_eq!(stages.last(), Some(&SearchStage::FinalFull));
    assert!(result.outcome.after_score <= result.outcome.before_score);
}

/// The cost rule is eight evaluations per free tier and start (fewer than four
/// sweeps, a sweep costing `2 * free + 4`): one evaluation less and the run is the single start.
#[test]
fn a_budget_below_eight_evaluations_per_tier_degrades_to_the_single_start() {
    fixtures().iter().for_each(check_degraded_budget);
}

fn check_degraded_budget(fixture: &Fixture) {
    let budget = 8 * fixture.free - 1;
    let cfg = config(budget, 4, 2);
    assert_eq!(effective_starts(&cfg, fixture.free), 1);
    let (result, stages) = run(fixture, &cfg);
    let (single, _) = run(fixture, &config(budget, 1, 0));
    assert!(result.outcome.evaluations > 0, "the run searched");
    assert_eq!(result, single);
    assert_eq!(result.starts_run, 1);
    assert!(!stages.contains(&SearchStage::Screening));
}

#[test]
fn cancelling_from_the_first_screening_report_still_returns_a_result_no_worse_than_the_start() {
    fixtures().iter().for_each(check_cancel_in_screening);
}

fn check_cancel_in_screening(fixture: &Fixture) {
    let budget = 3 * 8 * fixture.free;
    let cancel = AtomicBool::new(false);
    let on_progress = |_evaluations: usize, stage: SearchStage| {
        if matches!(stage, SearchStage::Screening | SearchStage::Coordinate) {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let result = optimize_design_with(
        &fixture.design,
        &GemMaterial::diamond(),
        &config(budget, 3, 2),
        &fixture.options,
        &hooks,
    )
    .expect("the imported design must solve");
    assert!(result.outcome.cancelled);
    // The flag rises inside the first screening report, so the calling thread's lane skips its
    // next draw: the screening is cancelled, no descent starts and the run ends on the design
    // itself with nothing to propose.
    assert_eq!(result.starts_run, 1, "no descent ran");
    assert_eq!(result.best_start, 0);
    assert!(result.candidates.is_empty(), "nothing was found");
    assert!(result.outcome.changes.is_empty(), "no change was proposed");
    assert_eq!(
        result.outcome.after_score.to_bits(),
        result.outcome.before_score.to_bits(),
        "the design is reported as it is"
    );
}

/// [`TwoBasins`] whose descents leave their end state in their pool, so the merged pool has
/// states to carry a start.
struct PoolingBasins;

impl StartEngine for PoolingBasins {
    fn score(&self, angles: &[f64]) -> Option<f32> {
        TwoBasins.score(angles)
    }

    fn descend(&self, run: &DescentRun<'_>, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        let mut state = TwoBasins.descend(run, progress);
        let end = state.pool.entries()[0].angles.clone();
        state.pool = self.new_pool();
        state.pool.offer(end, state.score);
        state
    }

    fn polish(&self, state: &StartState, _progress: &dyn Fn(usize, SearchStage)) -> StartState {
        state.clone()
    }

    fn new_pool(&self) -> CandidatePool {
        CandidatePool::new(8, 0.5)
    }
}

/// Every state of the merged pool carries the index of the start it was seen on, the
/// number `best_start` uses, so a result built from a pool state of another start can name
/// that start. A pool state without its start would let `best_start` name only the start of
/// the `Fast` best.
#[test]
fn every_pool_state_of_a_multi_start_run_carries_the_start_it_was_seen_on() {
    let spec = MultiSpec {
        starts: 4,
        max_lanes: 1,
        budget: 400,
        polish_keep: 1,
        seed: 11,
        separation_deg: 0.5,
        cancel: None,
    };
    let incumbent = StartPoint {
        angles: vec![-6.0, -6.0],
        score: TwoBasins::value(&[-6.0, -6.0]),
    };
    let outcome = run_multistart(
        &PoolingBasins,
        &spec,
        &incumbent,
        &[(-9.0, 9.0), (-9.0, 9.0)],
        &DriverHooks {
            report: None,
            on_start: None,
        },
    );
    let entries = outcome.pool.entries();
    assert!(
        entries.iter().all(|entry| entry.start < outcome.starts_run),
        "a start number is below the starts run"
    );
    assert_eq!(
        entries[0].start, outcome.best_start,
        "the best state of the merged pool is the end point of the best start"
    );
    assert!(
        entries.iter().any(|entry| entry.start == 0),
        "the trapped incumbent's own end state is in the pool as start 0"
    );
    assert_ne!(outcome.best_start, 0, "a drawn start reaches the wide bowl");
}
