//! The multi-start engine and run on a real, small design: the Rich Teaching Design in
//! Quartz, whose pavilion (tier 0) and crown (tier 2) turn about their girdle edges. Every
//! test here runs without the design library.

use super::*;
use crate::{
    design::tier_hinge_points,
    optimize::{
        CANONICAL_LIGHTING_PRESET, ObjectivePreset, OptimizeResult, StartProgress,
        candidate::preform_volume,
        constrained::{FeasibleSpace, movable_masts},
        effective_starts, free_tier_indices_with, inclusive_max_evaluations_for,
        multistart::{MultiOutcome, polished_starts, screening_draws},
        optimize_design_with,
        search::{baseline_report, splitmix64_next},
        space::SearchSpace,
    },
    templates::TEMPLATES,
};
use pleochroma::optics::materials::GemMaterial;
use std::{
    cell::RefCell,
    sync::{Condvar, Mutex, atomic::Ordering},
    time::Duration,
};

/// Two free tiers make 16 evaluations the least a start may have, so 48 pays three starts.
const BUDGET: usize = 48;
/// The explicit polish cap of each polished start.
const POLISH: usize = 6;

struct Scene {
    design: Design,
    material: GemMaterial,
    options: OptimizeOptions,
}

fn scene() -> Scene {
    let spec = &TEMPLATES[4];
    let mut design = Design::fresh_from_spec(spec.fresh_spec(spec.default_material_selection()));
    design.tiers = spec.tiers();
    design.ensure_tier_ids();
    let solved = design.solve().expect("the teaching design solves");
    let mut options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinge_points(&design, &solved),
        keep_candidates: 2,
        candidate_separation_deg: Some(0.5),
        ..OptimizeOptions::default()
    };
    let free = free_tier_indices_with(&design, &options);
    assert_eq!(free, [0, 2], "one pavilion ring and one crown ring");
    for index in free {
        let angle = design.tiers[index].angle_deg;
        options
            .angle_bounds
            .insert(index, (angle - 5.0, angle + 5.0));
    }
    Scene {
        design,
        material: GemMaterial::by_name("Quartz").expect("Quartz resolves"),
        options,
    }
}

impl Scene {
    fn incumbent(&self) -> Vec<f64> {
        vec![
            self.design.tiers[0].angle_deg,
            self.design.tiers[2].angle_deg,
        ]
    }
}

fn config(max_evaluations: usize, starts: usize, max_lanes: usize) -> OptimizeConfig {
    OptimizeConfig {
        weights: ObjectivePreset::LowWindowing.weights(),
        max_evaluations,
        polish_max_evaluations: Some(POLISH),
        starts,
        max_lanes,
        ..OptimizeConfig::default()
    }
}

/// Calls `body` with the [`MultiRun`] the search would build for `scene`, with the
/// meet-preserving projection when `projected`.
fn with_run<T>(
    scene: &Scene,
    config: &OptimizeConfig,
    projected: bool,
    body: impl FnOnce(&MultiRun<'_>) -> T,
) -> T {
    let baseline = baseline_report(
        &scene.design,
        &scene.material,
        config,
        &scene.options,
        &SearchHooks::default(),
    )
    .expect("the baseline scores");
    let mut space = SearchSpace::new(&scene.options, baseline.anchors.clone());
    if projected {
        space.feasible = Some(FeasibleSpace {
            baseline: baseline.preservation.clone(),
            free: baseline.free.clone(),
            masts: movable_masts(&scene.design, &scene.options),
            policy: scene.options.preservation_policy,
            turn_request: None,
        });
    }
    let ctx = SearchContext {
        cancel: None,
        material: &scene.material,
        weights: &config.weights,
        baseline_warnings: &baseline.warnings,
        lighting: CANONICAL_LIGHTING_PRESET,
        space: &space,
        guard: None,
        shape_target: None,
        pattern_term: None,
        preform_volume: preform_volume(&scene.design),
        look_gate: None,
        look_badges: None,
    };
    body(&MultiRun {
        design: &scene.design,
        config,
        options: &scene.options,
        ctx: &ctx,
        baseline: &baseline,
        starts: effective_starts(config, baseline.free.len()),
        start_score: baseline.before_score_fast,
    })
}

/// A descent from `angles` with no evaluation budget: the initial design of the start.
fn begin(
    engine: &DesignEngine<'_>,
    angles: &[f64],
    score: f32,
    max_evaluations: usize,
    reports: &RefCell<usize>,
) -> StartState {
    engine.descend(
        &DescentRun {
            angles,
            score,
            max_evaluations,
            seed: 0,
            threads: 2,
        },
        &|_, _| *reports.borrow_mut() += 1,
    )
}

/// Fails when the incumbent is rewritten before its descent, a perturbed start is not
/// built, or a projected start cannot beat the incumbent.
#[test]
fn the_incumbent_starts_untouched_and_a_projected_start_competes() {
    let scene = scene();
    with_run(&scene, &config(BUDGET, 3, 1), true, |run| {
        let incumbent = scene.incumbent();
        let engine = DesignEngine {
            run,
            incumbent: &incumbent,
            cancel: None,
        };
        let reports = RefCell::new(0);

        let own = begin(&engine, &incumbent, 123.0, 0, &reports);
        assert_eq!(own.design.as_ref(), Some(&scene.design));
        assert_eq!(
            (own.evaluations, own.score.to_bits()),
            (0, 123.0_f32.to_bits())
        );

        // The quick optimum of the teaching design: a steeper pavilion, a lower crown.
        let turned = [-42.5, incumbent[1] - 4.9];
        let own_score = engine.score(&incumbent).expect("the design scores");
        let turned_score = engine.score(&turned).expect("the turned stone projects");
        assert!(
            turned_score < own_score,
            "{turned_score} against {own_score}"
        );
        let start = begin(&engine, &turned, turned_score, 0, &reports);
        let built = start.design.as_ref().expect("a projected start is built");
        assert_ne!(built, &scene.design);
        assert!((built.tiers[0].angle_deg - turned[0]).abs() <= 5.0);
        assert!(built.solve().is_ok());
        assert_eq!((start.evaluations, *reports.borrow()), (0, 0));

        let descended = begin(&engine, &turned, turned_score, 6, &reports);
        assert!(descended.evaluations > 0 && *reports.borrow() > 0);
        assert!(descended.score <= turned_score && descended.score < own_score);
    });
}

/// Fails when a start that cannot be written or projected is descended from, keeps a
/// design or counts work: outside its bounds, not a number, or without a projection.
#[test]
fn an_unprojectable_start_is_dead_and_is_never_descended() {
    let scene = scene();
    let incumbent = scene.incumbent();
    let dead = |angles: &[f64], projected: bool| {
        with_run(&scene, &config(BUDGET, 3, 1), projected, |run| {
            let engine = DesignEngine {
                run,
                incumbent: &incumbent,
                cancel: None,
            };
            let reports = RefCell::new(0);
            let state = begin(&engine, angles, 1.0, BUDGET, &reports);
            assert_eq!(state.design, None, "{angles:?}");
            assert!(state.score.is_infinite() && state.score > 0.0);
            assert_eq!((state.evaluations, state.polish_evaluations), (0, 0));
            assert!(!state.cancelled && state.pool.entries().is_empty());
            let polished = engine.polish(&state, &|_, _| *reports.borrow_mut() += 1);
            assert_eq!(polished.design, None);
            assert_eq!(polished.polish_evaluations, 0);
            assert_eq!(*reports.borrow(), 0, "no work was reported");
        });
    };
    // Six degrees past the pavilion's own angle: outside its bounds, so it cannot project.
    dead(&[-46.0, incumbent[1]], true);
    // No mast passes through the hinge at an angle that is not a number.
    dead(&[f64::NAN, incumbent[1]], true);
    // A drawn start needs the projection; the incumbent itself does not.
    dead(&[-41.0, incumbent[1]], false);
    with_run(&scene, &config(BUDGET, 3, 1), false, |run| {
        let engine = DesignEngine {
            run,
            incumbent: &incumbent,
            cancel: None,
        };
        let own = begin(&engine, &incumbent, 1.0, 0, &RefCell::new(0));
        assert_eq!(own.design.as_ref(), Some(&scene.design));
    });
}

/// Fails when a run whose screening was cancelled does not fall back on the design
/// itself.
#[test]
fn a_run_cancelled_before_any_start_returns_the_design_and_its_score() {
    let scene = scene();
    with_run(&scene, &config(BUDGET, 3, 1), true, |run| {
        let cancel = AtomicBool::new(true);
        let hooks = SearchHooks {
            cancel: Some(&cancel),
            on_progress: None,
            on_start: None,
        };
        let (design, pool, summary) = run_multi_start(run, &hooks);
        assert_eq!(design, scene.design);
        assert_eq!(pool.entries().len(), 0);
        assert!(summary.cancelled);
        assert_eq!(
            (summary.evaluations, summary.starts_run, summary.best_start),
            (0, 1, 0)
        );
        assert_eq!(summary.end_score.to_bits(), run.start_score.to_bits());
    });
}

/// Fails when a threshold moves by one evaluation, a reserve is charged for a polish,
/// the screening is left out, or a helper overflows.
#[test]
fn the_inclusive_limit_adds_screening_and_one_polish_per_polished_start() {
    // Five free tiers: 40 evaluations pay one start.
    let limit = |max_evaluations, polish_max, polish_step, keep| {
        let config = OptimizeConfig {
            max_evaluations,
            starts: 3,
            polish_max_evaluations: polish_max,
            polish_start_step_deg: polish_step,
            ..OptimizeConfig::default()
        };
        inclusive_max_evaluations_for(&config, keep, 5)
    };
    let on = Some(0.5);
    assert_eq!(limit(79, Some(10), on, 10), 79 + 10);
    assert_eq!(limit(80, Some(10), on, 10), 80 + 4 + 2 * 10);
    assert_eq!(limit(119, Some(10), on, 10), 119 + 4 + 2 * 10);
    assert_eq!(limit(120, Some(10), on, 10), 120 + 8 + 3 * 10);
    assert_eq!(limit(120, Some(10), on, 0), 120 + 8 + 10);
    assert_eq!(limit(120, Some(10), on, 2), 120 + 8 + 2 * 10);
    // The default polish cap is 3 * free + 20.
    assert_eq!(limit(120, None, on, 1), 120 + 8 + 35);
    for off in [None, Some(0.0), Some(-1.0)] {
        assert_eq!(limit(120, Some(10), off, 3), 120 + 8);
    }
    assert_eq!(limit(120, Some(usize::MAX), on, 3), usize::MAX);
    assert_eq!(limit(usize::MAX - 3, Some(10), on, 3), usize::MAX);

    let three = OptimizeConfig {
        starts: 3,
        ..OptimizeConfig::default()
    };
    assert_eq!(effective_starts(&three, usize::MAX), 1);
    assert_eq!(
        inclusive_max_evaluations_for(&three, 3, usize::MAX),
        usize::MAX
    );
    assert_eq!(screening_draws(usize::MAX), 64);
    assert_eq!(polished_starts(3, usize::MAX), 3);
}

/// What one public run reported.
struct Public {
    result: OptimizeResult,
    reports: Vec<(usize, SearchStage)>,
    announced: usize,
}

impl Public {
    fn counts(&self, stage: SearchStage) -> Vec<usize> {
        self.reports
            .iter()
            .filter(|report| report.1 == stage)
            .map(|report| report.0)
            .collect()
    }
}

/// The public search on `scene`; a cancel rises at the first report of `cancel_at`.
fn public(
    scene: &Scene,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
    cancel_at: Option<SearchStage>,
) -> Public {
    let cancel = AtomicBool::new(false);
    let reports = RefCell::new(Vec::new());
    let announced = RefCell::new(0);
    let on_progress = |evaluations: usize, stage: SearchStage| {
        reports.borrow_mut().push((evaluations, stage));
        if cancel_at == Some(stage) {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let on_start = |_: StartProgress| *announced.borrow_mut() += 1;
    let result = optimize_design_with(
        &scene.design,
        &scene.material,
        config,
        options,
        &SearchHooks {
            cancel: Some(&cancel),
            on_progress: Some(&on_progress),
            on_start: Some(&on_start),
        },
    )
    .expect("the teaching design optimizes");
    Public {
        result,
        reports: reports.into_inner(),
        announced: announced.into_inner(),
    }
}

/// Fails when screening is not counted, a start beyond the kept two is polished, the
/// reports and the totals disagree, or the run exceeds its limit.
#[test]
fn a_small_multi_start_run_counts_screening_descents_and_polishes() {
    let scene = scene();
    let cfg = config(BUDGET, 3, 1);
    assert_eq!(effective_starts(&cfg, 2), 3);
    // 48 coordinate, 8 draws and two polishes of 6.
    assert_eq!(inclusive_max_evaluations_for(&cfg, 2, 2), 68);
    let run = public(&scene, &cfg, &scene.options, None);
    let starts = run.result.starts_run;
    let outcome = &run.result.outcome;
    assert!(starts >= 2, "{starts} start(s) ran");
    assert!(run.result.best_start < starts);
    let expected_draws = [1, 2, 3, 4, 5, 6, 7, 8];
    let mut screening = run.counts(SearchStage::Screening);
    assert_eq!(screening, expected_draws);
    screening.remove(3);
    assert_ne!(
        screening, expected_draws,
        "omitting an interior draw fails even when the last reported count is eight"
    );
    let polish = outcome.polish_evaluations;
    assert!(
        polish > POLISH && polish <= 2 * POLISH,
        "two polished starts spent {polish}"
    );
    let coordinate = outcome.evaluations - 8 - polish;
    assert!(coordinate > 0 && coordinate <= BUDGET + 2 * starts);
    assert_eq!(
        run.counts(SearchStage::Coordinate).last(),
        Some(&(8 + coordinate))
    );
    assert_eq!(
        run.counts(SearchStage::Polish).last(),
        Some(&outcome.evaluations)
    );
    assert_eq!(run.announced, starts + 2, "every start and two polishes");

    let mut one = scene.options.clone();
    one.keep_candidates = 1;
    let run = public(&scene, &cfg, &one, None);
    assert_eq!(run.announced, run.result.starts_run + 1);
    assert!(run.result.outcome.polish_evaluations <= POLISH);

    let off = OptimizeConfig {
        polish_start_step_deg: None,
        ..cfg
    };
    let run = public(&scene, &off, &scene.options, None);
    assert_eq!(run.result.outcome.polish_evaluations, 0);
    assert_eq!(run.counts(SearchStage::Polish), [] as [usize; 0]);
    assert_eq!(run.counts(SearchStage::Screening).len(), 8);
}

/// Fails when a budget one short of two starts still screens.
#[test]
fn one_evaluation_below_two_starts_is_the_single_descent() {
    let scene = scene();
    let below = public(&scene, &config(31, 3, 1), &scene.options, None);
    let single = public(&scene, &config(31, 1, 0), &scene.options, None);
    assert_eq!(below.result, single.result);
    assert_eq!((below.result.starts_run, below.announced), (1, 0));
    assert_eq!(below.counts(SearchStage::Screening), [] as [usize; 0]);
    assert_eq!(effective_starts(&config(32, 3, 1), 2), 2);
}

/// [`DesignEngine`] that records what each descent and polish ended with and can hold the
/// incumbent's descent until another one finished.
struct Watched<'a> {
    engine: DesignEngine<'a>,
    seed: u64,
    /// `(start's seed, score bits, built)` of every descent.
    descents: Mutex<Vec<(u64, u32, bool)>>,
    /// The score bits every polish started from and ended with.
    polishes: Mutex<Vec<(u32, u32)>>,
    others_finished: Option<(Mutex<usize>, Condvar)>,
}

impl StartEngine for Watched<'_> {
    fn score(&self, angles: &[f64]) -> Option<f32> {
        self.engine.score(angles)
    }

    fn descend(&self, run: &DescentRun<'_>, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        let state = self.engine.descend(run, progress);
        if let Some((finished, advanced)) = &self.others_finished {
            let mut count = finished.lock().expect("not poisoned");
            if run.seed == self.seed {
                // The timeout only turns a missing second lane into a failure.
                let (held, wait) = advanced
                    .wait_timeout_while(count, Duration::from_secs(120), |n| *n == 0)
                    .expect("not poisoned");
                assert!(!wait.timed_out(), "no other start finished");
                drop(held);
            } else {
                *count += 1;
                drop(count);
                advanced.notify_all();
            }
        }
        self.descents.lock().expect("not poisoned").push((
            run.seed,
            state.score.to_bits(),
            state.design.is_some(),
        ));
        state
    }

    fn polish(&self, state: &StartState, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        let polished = self.engine.polish(state, progress);
        self.polishes
            .lock()
            .expect("not poisoned")
            .push((state.score.to_bits(), polished.score.to_bits()));
        polished
    }

    fn new_pool(&self) -> CandidatePool {
        self.engine.new_pool()
    }
}

/// Every pool entry as `(angle bits, score bits, start)`.
fn pool_of(pool: &CandidatePool) -> Vec<(Vec<u64>, u32, usize)> {
    pool.entries()
        .iter()
        .map(|entry| {
            (
                entry.angles.iter().map(|a| a.to_bits()).collect(),
                entry.score.to_bits(),
                entry.start,
            )
        })
        .collect()
}

struct Driven {
    outcome: MultiOutcome,
    descents: Vec<(u64, u32, bool)>,
    polishes: Vec<(u32, u32)>,
    /// The start index of every announcement.
    announced: Vec<usize>,
}

/// The run [`run_multi_start`] makes, on a watched engine.
fn drive(scene: &Scene, max_lanes: usize, hold_the_incumbent: bool) -> Driven {
    let cfg = config(BUDGET, 3, max_lanes);
    with_run(scene, &cfg, true, |run| {
        let incumbent = scene.incumbent();
        let watched = Watched {
            engine: DesignEngine {
                run,
                incumbent: &incumbent,
                cancel: None,
            },
            seed: cfg.seed,
            descents: Mutex::default(),
            polishes: Mutex::default(),
            others_finished: hold_the_incumbent.then(Default::default),
        };
        let boxes: Vec<(f64, f64)> = [0, 2]
            .into_iter()
            .zip(&incumbent)
            .map(|(tier, &angle)| run.ctx.space.start_box(tier, angle))
            .collect();
        let announced = RefCell::new(Vec::new());
        let on_start = |progress: StartProgress| announced.borrow_mut().push(progress.index);
        let outcome = run_multistart(
            &watched,
            &MultiSpec {
                starts: run.starts,
                max_lanes,
                budget: BUDGET,
                polish_keep: scene.options.candidate_capacity(),
                seed: cfg.seed,
                separation_deg: scene.options.separation_deg(cfg.min_step_deg),
                cancel: None,
            },
            &StartPoint {
                angles: incumbent.clone(),
                score: run.start_score,
            },
            &boxes,
            &DriverHooks {
                report: None,
                on_start: Some(&on_start),
            },
        );
        Driven {
            outcome,
            descents: watched.descents.into_inner().expect("not poisoned"),
            polishes: watched.polishes.into_inner().expect("not poisoned"),
            announced: announced.into_inner(),
        }
    })
}

/// Fails when the winner, the pool's provenance, the ties or the polished set depend on
/// the lane count or on which descent finishes first.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn serial_and_parallel_runs_of_a_real_design_agree_even_when_start_zero_finishes_late() {
    let scene = scene();
    let serial = drive(&scene, 1, false);
    let starts = serial.outcome.starts_run;
    assert!(starts >= 2, "{starts} start(s) ran");
    // Start 1's seed is the run's (0) mixed with one SplitMix64 step on the index.
    let mut index = 1_u64;
    let second_start = splitmix64_next(&mut index);
    assert!(
        serial
            .descents
            .iter()
            .any(|&(seed, _, built)| seed == second_start && built),
        "start 1 descends from a built design"
    );
    // The winner is the lowest of all the states the starts ended with.
    let lowest = serial
        .descents
        .iter()
        .map(|d| f32::from_bits(d.1))
        .chain(serial.polishes.iter().map(|p| f32::from_bits(p.1)))
        .min_by(f32::total_cmp)
        .expect("starts ran");
    assert_eq!(serial.outcome.best_score.to_bits(), lowest.to_bits());
    assert_eq!(serial.polishes.len(), 2);
    let polished = &serial.announced[serial.announced.len() - 2..];
    assert!(
        polished[0] < polished[1],
        "polish in slot order: {polished:?}"
    );

    let parallel = drive(&scene, 3, true);
    let (one, three) = (&serial.outcome, &parallel.outcome);
    assert_eq!(one.best_design, three.best_design);
    assert_eq!(one.best_start, three.best_start);
    assert_eq!(one.best_score.to_bits(), three.best_score.to_bits());
    assert_eq!(one.evaluations, three.evaluations);
    assert_eq!(one.polish_evaluations, three.polish_evaluations);
    assert_eq!(one.starts_run, three.starts_run);
    assert_eq!(pool_of(&one.pool), pool_of(&three.pool));
    let sorted = |mut list: Vec<(u32, u32)>| {
        list.sort_unstable();
        list
    };
    assert_eq!(sorted(serial.polishes), sorted(parallel.polishes));

    // The production entry, on three lanes, is the same run.
    with_run(&scene, &config(BUDGET, 3, 3), true, |run| {
        let (design, pool, summary) = run_multi_start(run, &SearchHooks::default());
        assert_eq!(Some(&design), one.best_design.as_ref());
        assert_eq!(pool_of(&pool), pool_of(&one.pool));
        assert_eq!(
            (summary.best_start, summary.evaluations, summary.starts_run),
            (one.best_start, one.evaluations, one.starts_run)
        );
    });
}

/// Fails when a cancel in the screening, the descents or the polish leaves a change in
/// the result, or a cancelled stage runs on into the polish.
#[test]
fn a_cancel_in_any_stage_of_a_real_run_leaves_the_design_unchanged() {
    let scene = scene();
    for lanes in [1, 3] {
        for stage in [
            SearchStage::Screening,
            SearchStage::Coordinate,
            SearchStage::Polish,
        ] {
            let run = public(
                &scene,
                &config(BUDGET, 3, lanes),
                &scene.options,
                Some(stage),
            );
            let result = &run.result;
            let case = format!("{stage:?} on {lanes} lane(s)");
            assert!(!run.counts(stage).is_empty(), "{case}: the stage ran");
            assert!(result.outcome.cancelled, "{case}");
            assert!(result.candidates.is_empty(), "{case}");
            assert!(result.outcome.changes.is_empty(), "{case}");
            assert_eq!(
                result.outcome.after_score.to_bits(),
                result.outcome.before_score.to_bits(),
                "{case}"
            );
            assert!(result.best_start < result.starts_run, "{case}");
            if stage != SearchStage::Polish {
                assert!(run.counts(SearchStage::Polish).is_empty(), "{case}");
            }
        }
    }
}
