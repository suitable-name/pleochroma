//! Reserve waves, polish slots, completion order and cancellation on a scripted engine. A
//! start is named by its first angle (`10 * id`).

use super::*;
use std::{
    cell::RefCell,
    sync::{Condvar, Mutex},
    time::Duration,
};

/// What the descent of one start comes to.
#[derive(Clone, Copy)]
struct Line {
    id: f64,
    score: f32,
    evaluations: usize,
    cancelled: bool,
}

const fn line(id: f64, score: f32, evaluations: usize) -> Line {
    Line {
        id,
        score,
        evaluations,
        cancelled: false,
    }
}

/// Lets tasks of one wave finish in the reverse of their order, without any sleep.
#[derive(Default)]
struct Turnstile {
    finished: Mutex<usize>,
    advanced: Condvar,
}

impl Turnstile {
    /// Waits until `before` tasks have finished, then counts this one.
    fn pass_after(&self, before: usize) {
        // The timeout only turns a missing second lane into a failure instead of a hang.
        let (mut finished, wait) = self
            .advanced
            .wait_timeout_while(
                self.finished.lock().expect("not poisoned"),
                Duration::from_secs(60),
                |n| *n < before,
            )
            .expect("not poisoned");
        assert!(!wait.timed_out(), "the other lanes never finished");
        *finished += 1;
        drop(finished);
        self.advanced.notify_all();
    }
}

#[derive(Default)]
struct Scripted {
    lines: Vec<Line>,
    /// `(first angle, budget, seed)` of every descent, in call order.
    descents: Mutex<Vec<(f64, usize, u64)>>,
    /// The first angle of every polish, in completion order.
    polishes: Mutex<Vec<f64>>,
    /// Tasks `0..n` of a wave finish in reverse order.
    reverse: Option<(usize, Turnstile)>,
}

impl Scripted {
    fn line_of(&self, angles: &[f64]) -> Line {
        *self
            .lines
            .iter()
            .find(|line| 10.0_f64.mul_add(-line.id, angles[0]).abs() < 1.0)
            .unwrap_or_else(|| panic!("no script line for {angles:?}"))
    }

    fn state(&self, angles: &[f64], line: Line) -> StartState {
        let mut pool = self.new_pool();
        pool.offer(angles.to_vec(), line.score);
        StartState {
            design: None,
            score: line.score,
            evaluations: line.evaluations,
            polish_evaluations: 0,
            polish_improvement: 0.0,
            cancelled: line.cancelled,
            pool,
        }
    }

    /// Holds the task for the start `id` until the higher-numbered ones finished.
    fn take_turn(&self, position: usize) {
        if let Some((tasks, turnstile)) = &self.reverse {
            turnstile.pass_after(tasks - 1 - position);
        }
    }
}

impl StartEngine for Scripted {
    fn score(&self, _: &[f64]) -> Option<f32> {
        None
    }

    fn descend(&self, run: &DescentRun<'_>, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        self.descents.lock().expect("not poisoned").push((
            run.angles[0],
            run.max_evaluations,
            run.seed,
        ));
        let line = self.line_of(run.angles);
        progress(line.evaluations, SearchStage::Coordinate);
        let position = self
            .lines
            .iter()
            .position(|l| l.id.to_bits() == line.id.to_bits())
            .expect("the line was just found");
        self.take_turn(position);
        self.state(run.angles, line)
    }

    fn polish(&self, state: &StartState, _: &dyn Fn(usize, SearchStage)) -> StartState {
        let angles = state.pool.entries()[0].angles.clone();
        self.polishes.lock().expect("not poisoned").push(angles[0]);
        let mut polished = state.clone();
        polished.score = state.score - 0.5;
        polished.polish_evaluations = 1;
        polished
    }

    fn new_pool(&self) -> CandidatePool {
        CandidatePool::new(8, 0.5)
    }
}

fn point(first_angle: f64, score: f32) -> StartPoint {
    StartPoint {
        angles: vec![first_angle, 0.0],
        score,
    }
}

const SEED: u64 = 77;

/// The seed of start `index`, from the published `SplitMix64` step on the index itself.
fn seed_of(index: u64) -> u64 {
    if index == 0 {
        return SEED;
    }
    let mut z = index.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    SEED ^ (z ^ (z >> 31))
}

/// One wave run: the knobs, the planned starts (the incumbent first) and the reserve.
struct Plan<'a> {
    budget: usize,
    starts: &'a [f64],
    reserve: &'a [f64],
    max_lanes: usize,
    cancel: Option<&'a AtomicBool>,
}

impl Plan<'_> {
    const fn new<'a>(budget: usize, starts: &'a [f64], reserve: &'a [f64]) -> Plan<'a> {
        Plan {
            budget,
            starts,
            reserve,
            max_lanes: 1,
            cancel: None,
        }
    }
}

struct Ran {
    outcome: MultiOutcome,
    cancelled: bool,
    /// `(index, count, best score)` of every announced start.
    announced: Vec<(usize, usize, u32)>,
}

fn run_waves(engine: &Scripted, plan: &Plan<'_>) -> Ran {
    let spec = MultiSpec {
        starts: plan.starts.len(),
        max_lanes: plan.max_lanes,
        budget: plan.budget,
        polish_keep: 1,
        seed: SEED,
        separation_deg: 0.5,
        cancel: plan.cancel,
    };
    let announced = RefCell::new(Vec::new());
    let on_start = |progress: StartProgress| {
        announced.borrow_mut().push((
            progress.index,
            progress.count,
            progress.best_fast_score.to_bits(),
        ));
    };
    let hooks = DriverHooks {
        report: None,
        on_start: Some(&on_start),
    };
    let incumbent = point(plan.starts[0], 10.0);
    let driver = Driver {
        engine,
        spec: &spec,
        hooks: &hooks,
        boxes: &[(0.0, 100.0), (0.0, 1.0)],
        incumbent: &incumbent,
    };
    let starts = plan.starts.iter().map(|&a| point(a, 10.0)).collect();
    let reserve = plan.reserve.iter().map(|&a| point(a, 10.0)).collect();
    let mut evaluations = 0usize;
    let waves = driver.descend_waves(starts, reserve, &mut evaluations);
    let cancelled = waves.cancelled;
    let outcome = driver.finish(waves.states, evaluations, 0, cancelled);
    Ran {
        outcome,
        cancelled,
        announced: announced.into_inner(),
    }
}

/// `(first angle, budget)` of every descent.
fn budgets(engine: &Scripted) -> Vec<(u64, usize)> {
    engine
        .descents
        .lock()
        .expect("not poisoned")
        .iter()
        .map(|&(angle, budget, _)| (angle.to_bits(), budget))
        .collect()
}

fn expected_budgets(list: &[(f64, usize)]) -> Vec<(u64, usize)> {
    list.iter()
        .map(|&(angle, budget)| (angle.to_bits(), budget))
        .collect()
}

/// Fails when a duplicate of the incumbent or of an earlier sample is taken as a start,
/// or the ranked order of starts and reserve changes.
#[test]
fn the_starts_are_the_incumbent_and_the_best_distinct_samples() {
    let spec = MultiSpec {
        starts: 3,
        max_lanes: 1,
        budget: 100,
        polish_keep: 1,
        seed: SEED,
        separation_deg: 0.5,
        cancel: None,
    };
    let hooks = DriverHooks {
        report: None,
        on_start: None,
    };
    let incumbent = point(0.0, 10.0);
    let engine = Scripted::default();
    let driver = Driver {
        engine: &engine,
        spec: &spec,
        hooks: &hooks,
        boxes: &[(0.0, 100.0), (0.0, 1.0)],
        incumbent: &incumbent,
    };
    let screened = [0.2, 10.0, 10.1, 20.0, 30.0]
        .into_iter()
        .enumerate()
        .map(|(draw, angle)| Screened {
            angles: vec![angle, 0.0],
            score: 1.0,
            draw,
        })
        .collect();
    let (starts, reserve) = driver.pick_starts(screened);
    let firsts = |list: &[StartPoint]| list.iter().map(|p| p.angles[0]).collect::<Vec<_>>();
    assert_eq!(firsts(&starts), [0.0, 10.0, 20.0]);
    assert_eq!(firsts(&reserve), [0.2, 10.1, 30.0]);
}

/// Fails when a duplicate reserve is admitted, a follow-on budget is not the smaller of
/// the leftover and a start's share, or a stalled follow-on wave does not end the run.
#[test]
fn follow_on_waves_take_distinct_reserves_until_one_improves_nothing() {
    let engine = Scripted {
        lines: vec![
            line(0.0, 9.0, 10),
            line(1.0, 8.0, 10),
            line(2.0, 7.0, 5),
            line(3.0, 7.0, 5),
        ],
        ..Scripted::default()
    };
    // 10.1 duplicates start 10, so it is passed over; 40 is never run.
    let ran = run_waves(
        &engine,
        &Plan::new(100, &[0.0, 10.0], &[10.1, 20.0, 30.0, 40.0]),
    );
    assert_eq!(
        budgets(&engine),
        expected_budgets(&[(0.0, 50), (10.0, 50), (20.0, 50), (30.0, 50)])
    );
    let seeds: Vec<u64> = engine
        .descents
        .lock()
        .expect("not poisoned")
        .iter()
        .map(|&(_, _, seed)| seed)
        .collect();
    assert_eq!(seeds, [0, 1, 2, 3].map(seed_of));
    assert_eq!(ran.outcome.evaluations, 30);
    assert_eq!(ran.outcome.starts_run, 4);
    assert_eq!(ran.outcome.best_start, 2, "the first of the two sevens");
    assert_eq!(
        ran.announced,
        [
            (0, 2, 10.0_f32.to_bits()),
            (1, 2, 10.0_f32.to_bits()),
            (2, 3, 8.0_f32.to_bits()),
            (3, 4, 7.0_f32.to_bits()),
        ]
    );
}

/// Fails when the same leftover is given to more than one start of a wave, a wave is
/// started below `8 * free` (16) evaluations, or spending of earlier waves is forgotten.
#[test]
fn the_leftover_is_split_once_and_needs_the_wave_floor() {
    // Four starts of 25: they use 40, so two reserves get their share of the 60 left.
    let split = Scripted {
        lines: (0..7)
            .map(|id| {
                let id = f64::from(id);
                if id < 4.0 {
                    line(id, 9.0, 10)
                } else {
                    line(id, 5.0, 25)
                }
            })
            .collect(),
        ..Scripted::default()
    };
    let ran = run_waves(
        &split,
        &Plan::new(100, &[0.0, 10.0, 20.0, 30.0], &[40.0, 50.0, 60.0]),
    );
    assert_eq!(
        budgets(&split)[4..],
        expected_budgets(&[(40.0, 25), (50.0, 25)])
    );
    assert_eq!(ran.outcome.evaluations, 90, "ten are left, below the floor");

    // Exactly 16 left: one more start with a budget of 16, which spends the run.
    let at_floor = Scripted {
        lines: vec![
            line(0.0, 9.0, 22),
            line(1.0, 9.0, 22),
            line(2.0, 5.0, 16),
            line(3.0, 1.0, 1),
        ],
        ..Scripted::default()
    };
    let ran = run_waves(&at_floor, &Plan::new(60, &[0.0, 10.0], &[20.0, 30.0]));
    assert_eq!(
        budgets(&at_floor),
        expected_budgets(&[(0.0, 30), (10.0, 30), (20.0, 16)])
    );
    assert_eq!(ran.outcome.evaluations, 60);

    // Fifteen left: no further wave.
    let below = Scripted {
        lines: vec![line(0.0, 9.0, 23), line(1.0, 9.0, 22), line(2.0, 1.0, 1)],
        ..Scripted::default()
    };
    let ran = run_waves(&below, &Plan::new(60, &[0.0, 10.0], &[20.0]));
    assert_eq!(budgets(&below).len(), 2);
    assert_eq!(ran.outcome.starts_run, 2);
}

/// Fails when a first wave without improvement ends the run at once, a second such
/// wave does not, or a reserve of duplicates only starts a wave.
#[test]
fn a_stalled_follow_on_wave_or_a_duplicate_only_reserve_ends_the_run() {
    let lines = vec![
        line(0.0, 11.0, 5),
        line(1.0, 11.0, 5),
        line(2.0, 11.0, 5),
        line(3.0, 1.0, 5),
    ];
    let stalled = Scripted {
        lines: lines.clone(),
        ..Scripted::default()
    };
    run_waves(&stalled, &Plan::new(100, &[0.0, 10.0], &[20.0, 30.0]));
    assert_eq!(budgets(&stalled).len(), 3, "one follow-on wave, then stop");

    let duplicates = Scripted {
        lines,
        ..Scripted::default()
    };
    run_waves(&duplicates, &Plan::new(100, &[0.0, 10.0], &[0.1, 10.1]));
    assert_eq!(budgets(&duplicates).len(), 2);
}

/// Fails when a cancelled descent or a raised flag still starts a follow-on wave.
#[test]
fn a_cancelled_wave_starts_no_reserve() {
    let by_state = Scripted {
        lines: vec![
            line(0.0, 9.0, 5),
            Line {
                cancelled: true,
                ..line(1.0, 8.0, 5)
            },
            line(2.0, 1.0, 5),
        ],
        ..Scripted::default()
    };
    let ran = run_waves(&by_state, &Plan::new(100, &[0.0, 10.0], &[20.0]));
    assert!(ran.cancelled);
    assert_eq!(budgets(&by_state).len(), 2);

    let by_flag = Scripted {
        lines: vec![line(0.0, 9.0, 5), line(1.0, 8.0, 5), line(2.0, 1.0, 5)],
        ..Scripted::default()
    };
    let flag = AtomicBool::new(true);
    let ran = run_waves(
        &by_flag,
        &Plan {
            cancel: Some(&flag),
            ..Plan::new(100, &[0.0, 10.0], &[20.0])
        },
    );
    assert!(ran.cancelled);
    assert_eq!(budgets(&by_flag).len(), 2);
}

/// The first angle and start of every pool entry, and the winner.
fn merged(outcome: &MultiOutcome) -> (Vec<(u64, usize)>, usize, u32) {
    (
        outcome
            .pool
            .entries()
            .iter()
            .map(|entry| (entry.angles[0].to_bits(), entry.start))
            .collect(),
        outcome.best_start,
        outcome.best_score.to_bits(),
    )
}

/// Fails when a tie or the merge order follows the order of completion: the three
/// lanes finish in the order 2, 1, 0.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn reverse_completion_keeps_the_start_order_of_ties_and_pool() {
    // Each descent uses its whole share of 30, so no follow-on wave runs.
    let lines = vec![line(0.0, 5.0, 30), line(1.0, 5.0, 30), line(2.0, 5.0, 30)];
    let serial = Scripted {
        lines: lines.clone(),
        ..Scripted::default()
    };
    let one = run_waves(&serial, &Plan::new(90, &[0.0, 10.0, 20.0], &[]));
    // Two lanes return tasks 0 and 2, then 1: only the task index puts them back in order.
    let paired = Scripted {
        lines: lines.clone(),
        ..Scripted::default()
    };
    let two = run_waves(
        &paired,
        &Plan {
            max_lanes: 2,
            ..Plan::new(90, &[0.0, 10.0, 20.0], &[])
        },
    );
    assert_eq!(merged(&one.outcome), merged(&two.outcome));
    let reversed = Scripted {
        lines,
        reverse: Some((3, Turnstile::default())),
        ..Scripted::default()
    };
    let three = run_waves(
        &reversed,
        &Plan {
            max_lanes: 3,
            ..Plan::new(90, &[0.0, 10.0, 20.0], &[])
        },
    );
    assert_eq!(merged(&one.outcome), merged(&three.outcome));
    assert_eq!(
        three.outcome.best_start, 0,
        "equal scores: the lowest start"
    );
    assert_eq!(
        merged(&three.outcome).0,
        [
            (0.0_f64.to_bits(), 0),
            (10.0_f64.to_bits(), 1),
            (20.0_f64.to_bits(), 2),
        ]
    );
}

/// Fails when the polished states are not written back to their own ranked slots, or
/// ties at the polish cut are not broken by start index.
#[test]
fn polish_takes_the_best_slots_and_writes_each_back() {
    let engine = Scripted::default();
    let spec = MultiSpec {
        starts: 4,
        max_lanes: 2,
        budget: 100,
        polish_keep: 2,
        seed: SEED,
        separation_deg: 0.5,
        cancel: None,
    };
    let hooks = DriverHooks {
        report: None,
        on_start: None,
    };
    let incumbent = point(0.0, 10.0);
    let driver = Driver {
        engine: &engine,
        spec: &spec,
        hooks: &hooks,
        boxes: &[(0.0, 100.0), (0.0, 1.0)],
        incumbent: &incumbent,
    };
    let states = |scores: [f32; 4]| -> Vec<StartState> {
        scores
            .into_iter()
            .zip(0..4)
            .map(|(score, id)| {
                let id = f64::from(id);
                engine.state(&[10.0 * id, 0.0], line(id, score, 3))
            })
            .collect()
    };
    let scores = |list: &[StartState]| list.iter().map(|s| s.score).collect::<Vec<_>>();
    let angles = |list: &[StartState]| {
        list.iter()
            .map(|s| s.pool.entries()[0].angles[0])
            .collect::<Vec<_>>()
    };

    let mut ranked = states([5.0, 1.0, 3.0, 2.0]);
    let (spent, cancelled) = driver.polish_best(&mut ranked, 12, 1.0);
    assert_eq!((spent, cancelled), (2, false));
    assert_eq!(scores(&ranked), [5.0, 0.5, 3.0, 1.5]);
    assert_eq!(angles(&ranked), [0.0, 10.0, 20.0, 30.0]);

    let mut tied = states([2.0; 4]);
    driver.polish_best(&mut tied, 12, 2.0);
    assert_eq!(scores(&tied), [1.5, 1.5, 2.0, 2.0]);

    // Three slots on two lanes come back as tasks 0, 2, 1 and must still land in order.
    let three_spec = MultiSpec {
        polish_keep: 3,
        ..spec
    };
    let three = Driver {
        engine: &engine,
        spec: &three_spec,
        hooks: &hooks,
        boxes: &[(0.0, 100.0), (0.0, 1.0)],
        incumbent: &incumbent,
    };
    let mut wide = states([5.0, 1.0, 3.0, 2.0]);
    three.polish_best(&mut wide, 12, 1.0);
    assert_eq!(scores(&wide), [5.0, 0.5, 2.5, 1.5]);
    assert_eq!(angles(&wide), [0.0, 10.0, 20.0, 30.0]);
}

/// An engine whose descents and polishes stop on the run's flag and count who is inside.
struct Stoppable<'a> {
    cancel: &'a AtomicBool,
    running: AtomicUsize,
    polishes: AtomicUsize,
}

impl Stoppable<'_> {
    fn work(&self, stage: SearchStage, progress: &dyn Fn(usize, SearchStage)) -> bool {
        self.running.fetch_add(1, Ordering::SeqCst);
        progress(1, stage);
        self.running.fetch_sub(1, Ordering::SeqCst);
        self.cancel.load(Ordering::Relaxed)
    }
}

impl StartEngine for Stoppable<'_> {
    fn score(&self, angles: &[f64]) -> Option<f32> {
        Some(pleochroma::cast::f64_to_f32(angles[0]))
    }

    fn descend(&self, run: &DescentRun<'_>, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        let cancelled = self.work(SearchStage::Coordinate, progress);
        StartState {
            design: None,
            score: run.score,
            evaluations: 1,
            polish_evaluations: 0,
            polish_improvement: 0.0,
            cancelled,
            pool: self.new_pool(),
        }
    }

    fn polish(&self, state: &StartState, progress: &dyn Fn(usize, SearchStage)) -> StartState {
        self.polishes.fetch_add(1, Ordering::SeqCst);
        let cancelled = self.work(SearchStage::Polish, &|count, stage| {
            progress(count + state.evaluations, stage);
        });
        let mut polished = state.clone();
        polished.polish_evaluations = 1;
        polished.cancelled = cancelled;
        polished
    }

    fn new_pool(&self) -> CandidatePool {
        CandidatePool::new(3, 0.5)
    }
}

/// What a run whose flag rose at the first report of `during` came to.
struct Stopped {
    outcome: MultiOutcome,
    polishes: usize,
    still_running: usize,
}

fn cancelled_during(during: SearchStage, max_lanes: usize) -> Stopped {
    let cancel = AtomicBool::new(false);
    let engine = Stoppable {
        cancel: &cancel,
        running: AtomicUsize::new(0),
        polishes: AtomicUsize::new(0),
    };
    let spec = MultiSpec {
        starts: 3,
        max_lanes,
        budget: 300,
        polish_keep: 3,
        seed: SEED,
        separation_deg: 0.5,
        cancel: Some(&cancel),
    };
    let report = |_: usize, stage: SearchStage| {
        if stage == during {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let outcome = run_multistart(
        &engine,
        &spec,
        &point(50.0, 50.0),
        &[(0.0, 100.0), (0.0, 1.0)],
        &DriverHooks {
            report: Some(&report),
            on_start: None,
        },
    );
    Stopped {
        outcome,
        polishes: engine.polishes.load(Ordering::SeqCst),
        still_running: engine.running.load(Ordering::SeqCst),
    }
}

/// Fails when a run cancelled in its descents still polishes, or returns before its
/// lanes are done, or loses the incumbent as the worst case.
#[test]
fn a_cancel_during_the_descents_skips_the_polish() {
    for lanes in [1, 3] {
        let stopped = cancelled_during(SearchStage::Coordinate, lanes);
        let outcome = stopped.outcome;
        assert!(outcome.cancelled, "{lanes} lane(s)");
        assert_eq!(stopped.polishes, 0);
        assert_eq!(stopped.still_running, 0);
        assert_eq!(outcome.polish_evaluations, 0);
        assert_eq!(
            outcome.evaluations,
            8 + outcome.starts_run,
            "eight draws and one evaluation for each descent"
        );
        assert!(outcome.best_score <= 50.0);
        assert!(outcome.best_start < outcome.starts_run);
    }
}

/// Fails when a cancel raised in the polish stage is not passed on to the outcome or
/// its polish evaluations are not counted.
#[test]
fn a_cancel_during_the_polish_marks_the_run_cancelled() {
    for lanes in [1, 3] {
        let stopped = cancelled_during(SearchStage::Polish, lanes);
        let outcome = stopped.outcome;
        assert!(outcome.cancelled, "{lanes} lane(s)");
        assert!(stopped.polishes >= 1);
        assert_eq!(stopped.still_running, 0);
        assert_eq!(outcome.polish_evaluations, stopped.polishes);
        assert!(outcome.best_score <= 50.0);
        assert!(outcome.best_start < outcome.starts_run);
    }
}
