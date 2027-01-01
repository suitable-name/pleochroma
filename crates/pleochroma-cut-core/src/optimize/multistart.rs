//! The multi-start driver: several descents from different starting points, merged.
//!
//! The parent module's "Several starts" section gives the strategy; this file is the generic
//! machinery.
//!
//! The driver knows nothing about [`crate::design::Design`]: it works on free-angle
//! vectors (in the run's free-tier order) and asks a [`StartEngine`] to score a point,
//! to descend from one and to polish one. The real engine lives in
//! `search::multi`; the tests use a synthetic two-basin function.
//!
//! Everything the result depends on is decided before a wave begins (per-start
//! budgets, seeds, starting points) or at a wave barrier from per-start evaluation
//! counts, and results are merged in start-index order, so the outcome is the same for
//! any number of lanes.

use super::{
    pool::{CandidatePool, similar},
    search::{SearchStage, StartProgress, splitmix64_next},
};
#[cfg(not(target_arch = "wasm32"))]
use pleochroma::share_out::start_helper;
use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

mod halton;
#[cfg(test)]
mod lane_tests;
pub(super) use halton::{halton_points, map_point};

/// Every [`LOCAL_PERIOD`]-th screening draw is a local one (a box shrunk around the
/// incumbent); the rest are global.
const LOCAL_PERIOD: usize = 3;

/// Screening draws per extra start.
const DRAWS_PER_START: usize = 4;

/// The most screening draws a run makes.
const MAX_DRAWS: usize = 64;

/// Evaluations per free tier every start must be able to afford: eight, fewer than four
/// sweeps (a sweep costs `2 * free + 4` evaluations).
const MIN_SWEEPS_PER_START: usize = 8;

/// How many starts a run really uses: `starts` capped so every start gets at least
/// `8 * free_tier_count` evaluations of `budget`, and never below one (`0` and `1` both
/// mean the single descent).
pub(super) fn effective_starts(starts: usize, budget: usize, free_tier_count: usize) -> usize {
    if starts <= 1 || free_tier_count == 0 {
        return 1;
    }
    starts
        .min(budget / MIN_SWEEPS_PER_START.saturating_mul(free_tier_count))
        .max(1)
}

/// The screening draws of a run with `starts` effective starts: four per extra start,
/// at most 64, none for a single start.
pub(super) fn screening_draws(starts: usize) -> usize {
    if starts <= 1 {
        0
    } else {
        DRAWS_PER_START.saturating_mul(starts - 1).min(MAX_DRAWS)
    }
}

/// How many starts get a polish stage: the best `max(1, keep_candidates)`, never more
/// than there are starts.
pub(super) fn polished_starts(starts: usize, keep_candidates: usize) -> usize {
    starts.min(keep_candidates.max(1))
}

/// Whether some angle of `a` and `b` differs by at least `separation_deg`: the pool's rule
/// ([`similar`]) read the other way round, so the driver and the pool agree on what a
/// different start is.
fn distinct(separation_deg: f64, a: &[f64], b: &[f64]) -> bool {
    !similar(separation_deg, a, b)
}

/// A free-angle vector with its `Fast` score.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct StartPoint {
    pub(super) angles: Vec<f64>,
    pub(super) score: f32,
}

/// One start's state: where its descent (and polish) ended.
#[derive(Debug, Clone)]
pub(super) struct StartState {
    /// Complete accepted authored state, carried through descent and polish.
    pub(super) design: Option<crate::design::Design>,
    /// Their `Fast` score (infinite for a start that could not be built).
    pub(super) score: f32,
    /// Evaluations the coordinate stage spent.
    pub(super) evaluations: usize,
    /// Evaluations the polish stage spent (`0` before the polish stage).
    pub(super) polish_evaluations: usize,
    /// The score improvement the polish stage adopted.
    pub(super) polish_improvement: f32,
    /// Whether the cancel flag cut the start short.
    pub(super) cancelled: bool,
    /// The distinct good states the start saw.
    pub(super) pool: CandidatePool,
}

/// What a [`StartEngine::descend`] call is asked to do.
pub(super) struct DescentRun<'a> {
    /// The free angles to start from.
    pub(super) angles: &'a [f64],
    /// Their `Fast` score.
    pub(super) score: f32,
    /// The evaluation budget of this descent.
    pub(super) max_evaluations: usize,
    /// The seed of this descent's sweep orders.
    pub(super) seed: u64,
    /// The threads the descent's candidates may use at once: the machine's threads shared
    /// between the lanes of its wave. The result must not depend on it.
    pub(super) threads: usize,
}

/// What the driver needs from the problem it searches.
///
/// `Sync` because the lanes of a wave share one engine; everything an implementation
/// does must be a pure function of its arguments (no timing, no shared mutation).
pub(super) trait StartEngine: Sync {
    /// The `Fast` score of the free-angle vector `angles`, `None` when the point is
    /// rejected (unsafe angle, out of bounds, does not solve, closes badly, ...).
    fn score(&self, angles: &[f64]) -> Option<f32>;
    /// Coordinate descent from `run.angles`; `progress` receives this descent's own
    /// running evaluation count and stage.
    fn descend(&self, run: &DescentRun<'_>, progress: &dyn Fn(usize, SearchStage)) -> StartState;
    /// The polish stage on a finished descent. `progress` receives the running count
    /// STARTING from `state.evaluations` (the same convention as the single search).
    fn polish(&self, state: &StartState, progress: &dyn Fn(usize, SearchStage)) -> StartState;
    /// A fresh, empty candidate pool configured like the run's.
    fn new_pool(&self) -> CandidatePool;
}

/// The knobs of one multi-start run.
pub(super) struct MultiSpec<'a> {
    /// Effective number of starts (at least two for a multi-start run).
    pub(super) starts: usize,
    /// Lane override; `0` picks half the available parallelism.
    pub(super) max_lanes: usize,
    /// The coordinate-stage evaluation budget to split between the starts.
    pub(super) budget: usize,
    /// How many of the best starts get a polish stage.
    pub(super) polish_keep: usize,
    /// The run's seed.
    pub(super) seed: u64,
    /// Two states count as different starts only when some angle differs by this much.
    pub(super) separation_deg: f64,
    /// The cancel flag, polled between draws and by every descent.
    pub(super) cancel: Option<&'a AtomicBool>,
}

/// The caller's callbacks, invoked on the calling thread only.
pub(super) struct DriverHooks<'a> {
    pub(super) report: Option<&'a dyn Fn(usize, SearchStage)>,
    pub(super) on_start: Option<&'a dyn Fn(StartProgress)>,
}

/// What a multi-start run found.
pub(super) struct MultiOutcome {
    pub(super) best_design: Option<crate::design::Design>,
    /// The best state's `Fast` score: the incumbent's own when no start ran.
    pub(super) best_score: f32,
    /// Every start's pool, merged in start order; each state carries the index of the start
    /// it was seen on ([`PoolEntry::start`](super::pool::PoolEntry::start)).
    pub(super) pool: CandidatePool,
    /// Every evaluation spent: screening draws, descents and polishes.
    pub(super) evaluations: usize,
    /// How many of them were polish evaluations.
    pub(super) polish_evaluations: usize,
    /// The polish improvement of the best start.
    pub(super) polish_improvement: f32,
    /// Whether the cancel flag ended the run early.
    pub(super) cancelled: bool,
    /// How many starts ran their descent.
    pub(super) starts_run: usize,
    /// The start whose end point is the result.
    pub(super) best_start: usize,
}

/// The number of lanes a wave of `tasks` tasks uses: `max_lanes`, or half the available
/// parallelism, between one and `tasks`. Always one on `wasm32`.
#[cfg(not(target_arch = "wasm32"))]
fn lane_count(max_lanes: usize, tasks: usize) -> usize {
    let wanted = if max_lanes > 0 {
        max_lanes
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get() / 2)
    };
    wanted.clamp(1, tasks.max(1))
}

/// The `wasm32` arm of [`lane_count`]: no threads, one lane.
#[cfg(target_arch = "wasm32")]
const fn lane_count(_max_lanes: usize, _tasks: usize) -> usize {
    1
}

/// The threads one descent of a wave with `lanes` lanes may use.
///
/// The machine's threads shared between the lanes, never below two (the two directions of a
/// tier decision, as before the lanes shared anything). Always one on `wasm32`.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn descent_threads(lanes: usize) -> usize {
    let machine = std::thread::available_parallelism().map_or(1, usize::from);
    (machine / lanes.max(1)).max(2)
}

/// The `wasm32` arm of [`descent_threads`]: no threads.
#[cfg(target_arch = "wasm32")]
pub(super) const fn descent_threads(_lanes: usize) -> usize {
    1
}

/// What every lane of one wave shares: how the tasks are dealt out, the per-lane
/// evaluation counters and the count already spent before the wave.
struct LaneSet<'a> {
    lanes: usize,
    count: usize,
    live: &'a [AtomicUsize],
    base: usize,
}

/// The loop one lane runs: tasks `lane`, `lane + lanes`, ... in order. `set.live[lane]`
/// holds the evaluations the lane has spent so far; the lane the caller's thread runs
/// (`report` given) forwards `set.base +` the sum of all lanes to the caller after every
/// progress call.
fn lane_loop<T, F>(
    set: &LaneSet<'_>,
    lane: usize,
    task: &F,
    report: Option<&dyn Fn(usize, SearchStage)>,
    on_task_start: Option<&dyn Fn(usize)>,
) -> Vec<(usize, T)>
where
    F: Fn(usize, &dyn Fn(usize, SearchStage)) -> T,
{
    let mut done = 0usize;
    let mut results = Vec::new();
    for index in (lane..set.count).step_by(set.lanes) {
        if let Some(start) = on_task_start {
            start(index);
        }
        let last = Cell::new(0usize);
        let progress = |evaluations: usize, stage: SearchStage| {
            last.set(evaluations);
            set.live[lane].store(done + evaluations, Ordering::Relaxed);
            if let Some(report) = report {
                let total: usize = set.live.iter().map(|c| c.load(Ordering::Relaxed)).sum();
                report(set.base + total, stage);
            }
        };
        results.push((index, task(index, &progress)));
        done += last.get();
        set.live[lane].store(done, Ordering::Relaxed);
    }
    results
}

/// Runs `count` independent tasks over `lanes` lanes and returns their results in task
/// order. The calling thread runs lane 0 and every lane the system refused a thread for
/// (`hooks.report` and `on_task_start` are not `Sync` and only ever run there).
#[cfg(not(target_arch = "wasm32"))]
fn run_tasks<T, F>(
    count: usize,
    lanes: usize,
    base: usize,
    hooks: &DriverHooks<'_>,
    on_task_start: &dyn Fn(usize),
    task: F,
) -> Vec<T>
where
    T: Send,
    F: Fn(usize, &dyn Fn(usize, SearchStage)) -> T + Sync,
{
    let live: Vec<AtomicUsize> = (0..lanes).map(|_| AtomicUsize::new(0)).collect();
    let set = LaneSet {
        lanes,
        count,
        live: &live,
        base,
    };
    let mut results: Vec<(usize, T)> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(lanes.saturating_sub(1));
        for lane in 1..lanes {
            let (set, task) = (&set, &task);
            let Ok(handle) = start_helper(scope, move || lane_loop(set, lane, task, None, None))
            else {
                break;
            };
            handles.push(handle);
        }
        let started = handles.len();
        let mut all = lane_loop(&set, 0, &task, hooks.report, Some(on_task_start));
        // The lanes the system refused: their tasks are this thread's, one lane after the other.
        for lane in 1 + started..lanes {
            all.extend(lane_loop(
                &set,
                lane,
                &task,
                hooks.report,
                Some(on_task_start),
            ));
        }
        for handle in handles {
            all.extend(handle.join().expect("start lane must not panic"));
        }
        all
    });
    results.sort_by_key(|&(index, _)| index);
    results.into_iter().map(|(_, value)| value).collect()
}

/// The `wasm32` arm of [`run_tasks`]: the tasks run one after the other in task order,
/// so the progress hook keeps its per-tier-decision cadence.
#[cfg(target_arch = "wasm32")]
fn run_tasks<T, F>(
    count: usize,
    _lanes: usize,
    base: usize,
    hooks: &DriverHooks<'_>,
    on_task_start: &dyn Fn(usize),
    task: F,
) -> Vec<T>
where
    T: Send,
    F: Fn(usize, &dyn Fn(usize, SearchStage)) -> T + Sync,
{
    let live = [AtomicUsize::new(0)];
    let set = LaneSet {
        lanes: 1,
        count,
        live: &live,
        base,
    };
    lane_loop(&set, 0, &task, hooks.report, Some(on_task_start))
        .into_iter()
        .map(|(_, value)| value)
        .collect()
}

/// A screened sample: its angles, `Fast` score and draw number.
struct Screened {
    angles: Vec<f64>,
    score: f32,
    draw: usize,
}

/// What one screening draw came to: scored, rejected by the engine, or never started
/// because the cancel flag was already set.
enum Draw {
    Scored(Screened),
    Rejected,
    Skipped,
}

/// The seed of start `index`'s sweeps: the run's own for the incumbent (so start 0
/// sweeps exactly like the single-start search), a splitmix64 mix for the others.
const fn start_seed(seed: u64, index: usize) -> u64 {
    if index == 0 {
        return seed;
    }
    let mut state = index as u64;
    seed ^ splitmix64_next(&mut state)
}

/// The descents' outcome: every start's state in start order, the best `Fast` score any
/// reached and whether the cancel flag cut the waves short.
struct Waves {
    states: Vec<StartState>,
    best_score: f32,
    cancelled: bool,
}

/// One multi-start run: the engine, the knobs and callbacks, and the search box.
struct Driver<'a, E: StartEngine> {
    engine: &'a E,
    spec: &'a MultiSpec<'a>,
    hooks: &'a DriverHooks<'a>,
    boxes: &'a [(f64, f64)],
    incumbent: &'a StartPoint,
}

impl<E: StartEngine> Driver<'_, E> {
    fn is_cancelled(&self) -> bool {
        self.spec
            .cancel
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    /// Phase S. Draws and screens the extra starting points: `screening_draws` draws
    /// from the box, each scored at `Fast` (one evaluation each, rejected ones too),
    /// ranked best first with ties by draw number. Also reports whether the cancel flag
    /// stopped the screening.
    ///
    /// The points are fixed by the draw index before any is scored and each score is a pure
    /// function of its point, so the draws run as tasks over the lanes ([`run_tasks`]; one lane
    /// on `wasm32`) and the ranking is the same for any lane count. The calling thread reports
    /// the running total of finished draws after each draw it ran itself.
    fn screen(&self, evaluations: &mut usize) -> (Vec<Screened>, bool) {
        let draws = screening_draws(self.spec.starts);
        let unit = halton_points(self.spec.seed, self.boxes.len(), draws);
        // Only `Sync` pieces of the driver go into the task: the hooks are not `Sync`.
        let engine = self.engine;
        let incumbent = &self.incumbent.angles;
        let boxes = self.boxes;
        let cancel = self.spec.cancel;
        let outcomes: Vec<Draw> = run_tasks(
            draws,
            lane_count(self.spec.max_lanes, draws),
            *evaluations,
            self.hooks,
            &|_task| {},
            |draw, progress| {
                if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    return Draw::Skipped;
                }
                let local = draw % LOCAL_PERIOD == 0;
                let angles = map_point(&unit[draw], incumbent, boxes, local);
                let outcome = engine.score(&angles).map_or(Draw::Rejected, |score| {
                    Draw::Scored(Screened {
                        angles,
                        score,
                        draw,
                    })
                });
                progress(1, SearchStage::Screening);
                outcome
            },
        );
        let mut screened: Vec<Screened> = Vec::new();
        let mut cancelled = false;
        for outcome in outcomes {
            match outcome {
                Draw::Skipped => cancelled = true,
                Draw::Rejected => *evaluations += 1,
                Draw::Scored(sample) => {
                    *evaluations += 1;
                    screened.push(sample);
                }
            }
        }
        screened.sort_by(|a, b| a.score.total_cmp(&b.score).then(a.draw.cmp(&b.draw)));
        (screened, cancelled)
    }

    /// Splits the ranked samples into the starts (the incumbent first, then the best
    /// samples that are pairwise distinct, up to the effective start count) and the
    /// ranked reserve of the rest.
    fn pick_starts(&self, screened: Vec<Screened>) -> (Vec<StartPoint>, Vec<StartPoint>) {
        let mut starts = vec![self.incumbent.clone()];
        let mut reserve = Vec::new();
        for sample in screened {
            let point = StartPoint {
                angles: sample.angles,
                score: sample.score,
            };
            let apart = starts
                .iter()
                .all(|s| distinct(self.spec.separation_deg, &s.angles, &point.angles));
            if starts.len() < self.spec.starts && apart {
                starts.push(point);
            } else {
                reserve.push(point);
            }
        }
        (starts, reserve)
    }

    /// Phases C and X. Runs the descents in waves: the planned starts first, each with
    /// an equal share of the budget, then, while at least `8 * free` evaluations are
    /// left over (descents stop early on plateaus), the next best reserve samples,
    /// until the budget is spent, the reserve is empty or a whole extra wave improved
    /// nothing. Every decision is taken at a wave barrier from per-start counts.
    fn descend_waves(
        &self,
        starts: Vec<StartPoint>,
        mut reserve: Vec<StartPoint>,
        evaluations: &mut usize,
    ) -> Waves {
        let planned = starts.len();
        let per_start = (self.spec.budget / planned).max(1);
        let wave_floor = MIN_SWEEPS_PER_START * self.boxes.len();
        let mut run_points: Vec<Vec<f64>> = starts.iter().map(|s| s.angles.clone()).collect();
        let mut waves = Waves {
            states: Vec::new(),
            best_score: self.incumbent.score,
            cancelled: false,
        };
        let mut wave_tasks = starts;
        let mut wave_budget = per_start;
        let mut wave_number = 0usize;
        while !wave_tasks.is_empty() {
            let first = waves.states.len();
            let count_now = planned.max(first + wave_tasks.len());
            let best_now = waves.best_score;
            let announce = |task: usize| {
                if let Some(on_start) = self.hooks.on_start {
                    on_start(StartProgress {
                        index: first + task,
                        count: count_now,
                        best_fast_score: best_now,
                    });
                }
            };
            let engine = self.engine;
            let seed = self.spec.seed;
            let lanes = lane_count(self.spec.max_lanes, wave_tasks.len());
            // A wave with fewer starts than the machine has lanes for leaves threads over: each
            // descent may use its share for the decisions of a sweep.
            let threads = descent_threads(lanes);
            let wave: Vec<StartState> = run_tasks(
                wave_tasks.len(),
                lanes,
                *evaluations,
                self.hooks,
                &announce,
                |task, progress| {
                    let point = &wave_tasks[task];
                    engine.descend(
                        &DescentRun {
                            angles: &point.angles,
                            score: point.score,
                            max_evaluations: wave_budget,
                            seed: start_seed(seed, first + task),
                            threads,
                        },
                        progress,
                    )
                },
            );
            let wave_best = wave
                .iter()
                .map(|state| state.score)
                .min_by(f32::total_cmp)
                .unwrap_or(f32::INFINITY);
            *evaluations += wave.iter().map(|state| state.evaluations).sum::<usize>();
            waves.cancelled |= wave.iter().any(|state| state.cancelled) || self.is_cancelled();
            let improved = wave_best < waves.best_score;
            waves.best_score = waves.best_score.min(wave_best);
            waves.states.extend(wave);
            wave_number += 1;

            let spent: usize = waves.states.iter().map(|state| state.evaluations).sum();
            let leftover = self.spec.budget.saturating_sub(spent);
            if waves.cancelled || (wave_number > 1 && !improved) || leftover < wave_floor {
                break;
            }
            let wanted = (leftover / per_start).max(1);
            let mut next: Vec<StartPoint> = Vec::new();
            reserve.retain(|candidate| {
                let take = next.len() < wanted
                    && run_points
                        .iter()
                        .all(|p| distinct(self.spec.separation_deg, p, &candidate.angles));
                if take {
                    run_points.push(candidate.angles.clone());
                    next.push(candidate.clone());
                }
                !take
            });
            if next.is_empty() {
                break;
            }
            wave_budget = (leftover / next.len()).clamp(1, per_start);
            wave_tasks = next;
        }
        waves
    }

    /// Phase P. Polishes the best `max(1, keep_candidates)` starts by their
    /// coordinate-stage score (ties by start index) in place, never more than the run's
    /// effective start count: extra waves can leave more states than that, and the run's
    /// evaluation budget (`inclusive_max_evaluations_for`) pays for no more polishes.
    /// Returns the polish evaluations spent and whether the cancel flag cut a polish short.
    fn polish_best(
        &self,
        states: &mut [StartState],
        evaluations: usize,
        best_score: f32,
    ) -> (usize, bool) {
        let mut ranked: Vec<usize> = (0..states.len()).collect();
        ranked.sort_by(|&a, &b| states[a].score.total_cmp(&states[b].score).then(a.cmp(&b)));
        ranked.truncate(polished_starts(
            states.len().min(self.spec.starts),
            self.spec.polish_keep,
        ));
        ranked.sort_unstable();
        let count_now = states.len();
        let announce = |task: usize| {
            if let Some(on_start) = self.hooks.on_start {
                on_start(StartProgress {
                    index: ranked[task],
                    count: count_now,
                    best_fast_score: best_score,
                });
            }
        };
        let engine = self.engine;
        let polished: Vec<StartState> = run_tasks(
            ranked.len(),
            lane_count(self.spec.max_lanes, ranked.len()),
            evaluations,
            self.hooks,
            &announce,
            |task, progress| {
                let state = &states[ranked[task]];
                let offset = state.evaluations;
                engine.polish(state, &|count, stage| {
                    progress(count.saturating_sub(offset), stage);
                })
            },
        );
        let mut polish_evaluations = 0usize;
        let mut cancelled = false;
        for (&slot, state) in ranked.iter().zip(polished) {
            polish_evaluations += state.polish_evaluations;
            cancelled |= state.cancelled;
            states[slot] = state;
        }
        (polish_evaluations, cancelled)
    }

    /// Phase F. Picks the best state (lowest score, ties by start index; the incumbent
    /// when no start ran) and merges every start's pool in start order.
    fn finish(
        &self,
        states: Vec<StartState>,
        evaluations: usize,
        polish_evaluations: usize,
        cancelled: bool,
    ) -> MultiOutcome {
        let mut best_start = 0usize;
        for (index, state) in states.iter().enumerate() {
            if state.score.total_cmp(&states[best_start].score).is_lt() {
                best_start = index;
            }
        }
        let starts_run = states.len().max(1);
        let polish_improvement = states
            .get(best_start)
            .map_or(0.0, |state| state.polish_improvement);
        let best_design = states.get(best_start).and_then(|s| s.design.clone());
        let best_score = states
            .get(best_start)
            .map_or(self.incumbent.score, |state| state.score);
        let mut pool = self.engine.new_pool();
        // Each state is seen on the start whose index it has: the one `best_start` names.
        for (index, state) in states.into_iter().enumerate() {
            for entry in state.pool.into_entries() {
                pool.offer_entry(entry.on_start(index));
            }
        }
        MultiOutcome {
            best_design,
            best_score,
            pool,
            evaluations,
            polish_evaluations,
            polish_improvement,
            cancelled,
            starts_run,
            best_start,
        }
    }
}

/// Runs the whole multi-start search; see the parent module's "Several starts" section.
///
/// `incumbent` is the design's own free angles and `Fast` score (start 0), `boxes` the
/// per-free-tier box the extra starts are drawn from.
pub(super) fn run_multistart<E: StartEngine>(
    engine: &E,
    spec: &MultiSpec<'_>,
    incumbent: &StartPoint,
    boxes: &[(f64, f64)],
    hooks: &DriverHooks<'_>,
) -> MultiOutcome {
    let driver = Driver {
        engine,
        spec,
        hooks,
        boxes,
        incumbent,
    };
    let mut evaluations = 0usize;
    let (screened, screening_cancelled) = driver.screen(&mut evaluations);
    if screening_cancelled {
        return driver.finish(Vec::new(), evaluations, 0, true);
    }
    let (starts, reserve) = driver.pick_starts(screened);
    let mut waves = driver.descend_waves(starts, reserve, &mut evaluations);
    let mut polish_evaluations = 0usize;
    if !waves.cancelled {
        let (spent, cancelled) =
            driver.polish_best(&mut waves.states, evaluations, waves.best_score);
        polish_evaluations = spent;
        evaluations += spent;
        waves.cancelled |= cancelled;
    }
    driver.finish(
        waves.states,
        evaluations,
        polish_evaluations,
        waves.cancelled,
    )
}

#[cfg(test)]
mod sampling_tests;
#[cfg(test)]
mod wave_tests;
