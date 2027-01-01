//! Timing tool for the axial line search of every coordinate sweep: how long one optimizer run
//! takes with the default budget, how that time splits by stage, and what share the axial tries
//! have in it.
//!
//! Two ignored tests, one per design (the 12-tier round brilliant "RBC-445" and the 103-tier
//! "`CrackOtto`-Step", both meet-derived so that most tiers are free to move). Run them with
//!
//! ```text
//! cargo test -p pleochroma-cut-core --release --lib -- --ignored timing_axial_tries --nocapture
//! ```
//!
//! Each design is run twice. `threads=1` makes the pair of candidates of a tier decision run one
//! after the other on the calling thread (a test-only switch in `evaluate_two_survivors`; the
//! result is the same bit for bit) and gives the projections no helper thread, so the whole
//! search is serial apart from the two `Full` scorings, which keep the machine's threads: the
//! sweep's thread limit is a parameter of the `pleochroma` crate that a test of this crate
//! cannot reach. `threads=default` is the run as the app makes it: the two candidates of a pair
//! on two threads, and the finite-difference probes of every projection shared between the
//! machine's threads (`projection_probes`; a switch for the whole process, so run the tools one
//! at a time). With the environment variable `PLEOCHROMA_TIMING_DEFAULT_ONLY` set, only that
//! second run is made.
//!
//! The axial time is the wall time of each axial try on the search's own thread, taken by a
//! test-only clock in `run_search`. The stage split cuts the run at the first progress report of
//! each stage.

use super::{
    super::{
        OptimizeConfig, OptimizeOptions, SearchHooks, SearchStage,
        constrained::projection_probes::seam, free_tier_indices, optimize_design_with,
    },
    fixtures::{design_with_real_meet_structure, rbc_445},
};
use crate::design::Design;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_vault::test_designs::{self, TestDesign};
use std::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// The 103-tier design of the optimizer's cost probe, from the design library
/// (`pleochroma_vault::test_designs`); `None` when the library or the design is missing.
fn crackotto_step() -> Option<String> {
    test_designs::asc(TestDesign::CrackOttoStep)
}
/// How long after its baseline the round brilliant's run may go on.
const SMALL_CAP: Duration = Duration::from_secs(60);
/// How long after its baseline the 103-tier run may go on before it is cancelled
/// (a candidate of that design is a solve of 103 meet-derived tiers, so the default budget would
/// take many minutes). The axial tries come first in every sweep, so the cancelled run holds
/// them in full.
const LARGE_CAP: Duration = Duration::from_secs(10);
/// The names of the slots of `SearchDiagnostics::phase_ns`, in order.
const PHASES: [&str; 7] = [
    "baseline",
    "projection",
    "solve",
    "validation",
    "fast_optics",
    "full_optics",
    "final_checks",
];

thread_local! {
    /// The time the axial tries of this thread's search took.
    static AXIAL_TIME: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    /// How many axial tries this thread's search made.
    static AXIAL_TRIES: Cell<usize> = const { Cell::new(0) };
    /// Whether the two candidates of a pair run one after the other.
    static SERIAL_PAIRS: Cell<bool> = const { Cell::new(false) };
}

/// Adds one axial try of `elapsed` to this thread's account.
pub(in crate::optimize) fn record_axial(elapsed: Duration) {
    AXIAL_TIME.with(|time| time.set(time.get() + elapsed));
    AXIAL_TRIES.with(|tries| tries.set(tries.get() + 1));
}

/// Whether the two candidates of a pair run one after the other on this thread.
pub(in crate::optimize) fn serial_pairs() -> bool {
    SERIAL_PAIRS.with(Cell::get)
}

/// Makes this thread's pairs run one after the other (`true`) or on two threads (`false`).
pub(in crate::optimize) fn set_serial_pairs(serial: bool) {
    SERIAL_PAIRS.with(|flag| flag.set(serial));
}

/// Sets this thread's axial account to zero.
fn reset_axial() {
    AXIAL_TIME.with(|time| time.set(Duration::ZERO));
    AXIAL_TRIES.with(|tries| tries.set(0));
}

/// What one run cost, by stage, in milliseconds.
struct StageSplit {
    /// Start to the first report: the capture, the solve and the first checks.
    prelude: f64,
    /// First report to the first coordinate report: the baseline scorings and the first try.
    baseline_scoring: f64,
    /// The coordinate stage from its first report.
    coordinate: f64,
    /// The polish stage from its first report.
    polish: f64,
    /// From the first final scoring to the end.
    finish: f64,
}

/// What one run reported.
struct Run {
    wall_ms: f64,
    evaluations: usize,
    polish_evaluations: usize,
    cancelled: bool,
    after_score: f32,
    stages: StageSplit,
    axial_tries: usize,
    axial_ms: f64,
    phase_ns: [u64; 7],
    phase_calls: [u64; 7],
    iterations: u64,
    rejected: u64,
}

/// The first report of `stage` among `stamps`.
fn first_stamp(stamps: &[(Instant, SearchStage)], stage: SearchStage) -> Option<Instant> {
    stamps
        .iter()
        .find(|(_, seen)| *seen == stage)
        .map(|&(at, _)| at)
}

/// Cuts the run from `start` to `end` at the first report of each stage.
fn stage_split(stamps: &[(Instant, SearchStage)], start: Instant, end: Instant) -> StageSplit {
    let first = |stage| first_stamp(stamps, stage);
    let base = first(SearchStage::BaselineFull).unwrap_or(start);
    let last = first(SearchStage::FinalFull).unwrap_or(end).max(base);
    let coordinate = first(SearchStage::Coordinate)
        .unwrap_or(last)
        .clamp(base, last);
    let polish = first(SearchStage::Polish)
        .unwrap_or(last)
        .clamp(coordinate, last);
    let ms = |from: Instant, to: Instant| to.saturating_duration_since(from).as_secs_f64() * 1e3;
    StageSplit {
        prelude: ms(start, base),
        baseline_scoring: ms(base, coordinate),
        coordinate: ms(coordinate, polish),
        polish: ms(polish, last),
        finish: ms(last, end),
    }
}

/// One run of the optimizer on `design` with the default budget and options, cancelled `cap`
/// after its baseline. `serial` runs the candidates of a pair one after the other.
/// `None` when the design does not solve.
fn timed_run(design: &Design, serial: bool, cap: Duration) -> Option<Run> {
    let stamps: RefCell<Vec<(Instant, SearchStage)>> = RefCell::new(Vec::new());
    let cancel = AtomicBool::new(false);
    let on_progress = |_evaluations: usize, stage: SearchStage| {
        let now = Instant::now();
        let mut seen = stamps.borrow_mut();
        seen.push((now, stage));
        // The cap counts from the first report after the baseline's, so the baseline scorings
        // do not use it up.
        let searching_since = seen
            .iter()
            .find(|(_, seen_stage)| *seen_stage != SearchStage::BaselineFull)
            .map(|&(at, _)| at);
        if searching_since.is_some_and(|since| now.duration_since(since) > cap) {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    reset_axial();
    set_serial_pairs(serial);
    seam::set_as_released(!serial);
    let start = Instant::now();
    let result = optimize_design_with(
        design,
        &GemMaterial::diamond(),
        &OptimizeConfig::default(),
        &OptimizeOptions::default(),
        &hooks,
    );
    let end = Instant::now();
    set_serial_pairs(false);
    seam::set_as_released(false);
    let result = result.ok()?;
    let outcome = &result.outcome;
    let diagnostics = outcome.provenance.as_ref().map(|found| &found.diagnostics);
    Some(Run {
        wall_ms: end.duration_since(start).as_secs_f64() * 1e3,
        evaluations: outcome.evaluations,
        polish_evaluations: outcome.polish_evaluations,
        cancelled: outcome.cancelled,
        after_score: outcome.after_score,
        stages: stage_split(&stamps.borrow(), start, end),
        axial_tries: AXIAL_TRIES.with(Cell::get),
        axial_ms: AXIAL_TIME.with(Cell::get).as_secs_f64() * 1e3,
        phase_ns: diagnostics.map_or([0; 7], |found| found.phase_ns),
        phase_calls: diagnostics.map_or([0; 7], |found| found.phase_calls),
        iterations: diagnostics.map_or(0, |found| found.iterations),
        rejected: diagnostics.map_or(0, |found| found.rejected),
    })
}

fn print_header() {
    println!(
        "MEASURE columns (axial): one optimizer run, default budget and options. threads=1: the \
         two candidates of a pair run one after the other and no projection takes a helper \
         thread; threads=default: the pair on two threads and the probes of every projection \
         shared between the machine's threads, as in the app \
         (the two Full scorings use the machine's threads in both). free = tiers the run may \
         move; evals = candidate evaluations (coord_evals + polish_evals); cancelled = the run \
         was stopped by the tool's time cap (the numbers are then those of the part that ran). \
         Stage columns in ms: prelude_ms (capture, solve), baseline_scoring_ms (baseline \
         scorings, up to the first coordinate report), coordinate_ms, polish_ms, final_ms. \
         axial_tries = axial tries made, axial_ms = their wall time, axial_try_ms = the mean of \
         one, axial_share_run = axial_ms / wall_ms, axial_share_coordinate = axial_ms over the \
         coordinate stage with its first try added back, per_pair_ms = the wall time of one \
         tier decision (its pair of candidates), axial_share_full_sweep = the share of two \
         tries in a complete sweep (2 tries + free pairs), axial_saved_at_most = the share of \
         the run saved if the two tries ran at the same time and cost the same (half of \
         axial_ms). The second line of each run (diag) holds the run's own SearchDiagnostics: \
         phase time in ms summed over threads (solve and validation are inside projection) and \
         calls."
    );
}

fn report_run(case: &str, design: &Design, threads: &str, run: &Run) {
    let tiers = design.tiers.len();
    let free = free_tier_indices(design).len();
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let Run {
        wall_ms,
        evaluations,
        polish_evaluations,
        cancelled,
        after_score,
        axial_tries,
        axial_ms,
        ..
    } = *run;
    let coord_evals = evaluations.saturating_sub(polish_evaluations);
    let stages = &run.stages;
    let try_ms = axial_ms / axial_tries.max(1) as f64;
    let coordinate_total_ms = stages.coordinate + try_ms;
    let pair_evals = coord_evals.saturating_sub(axial_tries);
    let pairs = pair_evals as f64 / 2.0;
    let per_pair_ms = (coordinate_total_ms - axial_ms).max(0.0) / pairs.max(1.0);
    let sweep_ms = (free as f64).mul_add(per_pair_ms, 2.0 * try_ms);
    let share_run = axial_ms / wall_ms;
    let share_coordinate = axial_ms / coordinate_total_ms;
    let share_sweep = 2.0 * try_ms / sweep_ms;
    let saved_at_most = axial_ms / 2.0 / wall_ms;
    let StageSplit {
        prelude: prelude_ms,
        baseline_scoring: baseline_scoring_ms,
        coordinate: coordinate_ms,
        polish: polish_ms,
        finish: final_ms,
    } = *stages;
    println!(
        "MEASURE axial case={case} tiers={tiers} free={free} threads={threads} cores={cores} \
         evals={evaluations} coord_evals={coord_evals} polish_evals={polish_evaluations} \
         cancelled={cancelled} after_score={after_score:.4} wall_ms={wall_ms:.3} \
         prelude_ms={prelude_ms:.3} baseline_scoring_ms={baseline_scoring_ms:.3} \
         coordinate_ms={coordinate_ms:.3} polish_ms={polish_ms:.3} final_ms={final_ms:.3} \
         axial_tries={axial_tries} axial_ms={axial_ms:.3} axial_try_ms={try_ms:.3} \
         axial_share_run={share_run:.3} axial_share_coordinate={share_coordinate:.3} \
         per_pair_ms={per_pair_ms:.3} axial_share_full_sweep={share_sweep:.3} \
         axial_saved_at_most={saved_at_most:.3}"
    );
    let phases = PHASES
        .iter()
        .zip(run.phase_ns.iter().zip(&run.phase_calls))
        .map(|(name, (ns, calls))| {
            format!("{name}_ms={:.3} {name}_calls={calls}", *ns as f64 / 1e6)
        })
        .collect::<Vec<_>>()
        .join(" ");
    let (iterations, rejected) = (run.iterations, run.rejected);
    println!(
        "MEASURE axial case={case} threads={threads} diag {phases} iterations={iterations} \
         rejected={rejected}"
    );
}

/// The environment variable that leaves the serial run out: it does not depend on how threads
/// are shared, and on the 103-tier design it takes eight minutes.
const DEFAULT_ONLY: &str = "PLEOCHROMA_TIMING_DEFAULT_ONLY";

/// Runs `design` serially and with the default threads and prints both; only with the default
/// threads when [`DEFAULT_ONLY`] is set.
fn run_case(case: &str, design: &Design, cap: Duration) {
    let default_only = std::env::var_os(DEFAULT_ONLY).is_some();
    for (threads, serial) in [("1", true), ("default", false)] {
        if serial && default_only {
            continue;
        }
        match timed_run(design, serial, cap) {
            Some(run) => report_run(case, design, threads, &run),
            None => println!("MEASURE axial case={case} threads={threads} skipped=does_not_solve"),
        }
    }
}

/// One optimizer run on the round brilliant "RBC-445" (12 tiers), split by stage, and the share
/// of its axial tries, with the pairs serial and on two threads.
#[test]
#[ignore = "timing tool: measures the axial tries in one optimizer run on the round brilliant; \
            run with --release -- --ignored --nocapture"]
fn timing_axial_tries_round_brilliant() {
    let Some(design) = rbc_445() else {
        return;
    };
    print_header();
    run_case("rbc_445", &design, SMALL_CAP);
}

/// [`timing_axial_tries_round_brilliant`] on the 103-tier "`CrackOtto`-Step", cancelled after
/// ten seconds of search.
#[test]
#[ignore = "timing tool: measures the axial tries in one optimizer run on the 103-tier design; \
            run with --release -- --ignored --nocapture"]
fn timing_axial_tries_103_tiers() {
    let Some(text) = crackotto_step() else {
        return;
    };
    print_header();
    let design = design_with_real_meet_structure("the design", &text);
    run_case("crackotto_step_103", &design, LARGE_CAP);
}
