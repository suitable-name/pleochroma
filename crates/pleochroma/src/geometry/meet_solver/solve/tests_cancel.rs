//! A stop at each boundary between preparation and publication returns `Cancelled`,
//! polls and reports nothing afterwards, and a fresh solve gives the uninterrupted result.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

use super::{
    super::{
        MeetConstraint, MeetTierInput, SolveControl, SolveError, SolvePhase, SolveProgress,
        SolvedTier, SolvedTierFacts,
        candidates::enumerate_candidate_vertices_cancellable,
        work_probe::{Work, measure},
    },
    context::{SolveContext, preparation_work},
    solve_meet_points_with_facts,
};

type Solved = (Vec<SolvedTier>, Vec<SolvedTierFacts>);

/// One solve under a stop predicate: what it returned, how often it polled, every progress
/// report with the number of polls made before it, and the candidate work done.
struct Trace {
    result: Result<Solved, SolveError>,
    polls: usize,
    reports: Vec<(SolveProgress, usize)>,
    work: Work,
}

/// Solves `tiers` with a predicate that is true from poll `stop_at` (1-based) on.
fn trace(gear: u32, tiers: &[MeetTierInput], stop_at: usize) -> Trace {
    let polls = Cell::new(0_usize);
    let reports = RefCell::new(Vec::new());
    let stop = || {
        polls.set(polls.get() + 1);
        polls.get() >= stop_at
    };
    let record = |report: SolveProgress| reports.borrow_mut().push((report, polls.get()));
    let control = SolveControl::with_stop(&stop).reporting(&record);
    let (result, work) = measure(|| solve_meet_points_with_facts(gear, tiers, &control));
    Trace {
        result,
        polls: polls.get(),
        reports: reports.into_inner(),
        work,
    }
}

/// Stops at `stop_at` and checks that the solve ends there: `Cancelled` (so nothing is
/// published), no later poll, exactly the first `reports` reports of `whole`, and a fresh
/// solve equal to `whole`. Returns the stopped run.
fn check_stop(
    gear: u32,
    tiers: &[MeetTierInput],
    whole: &Trace,
    stop_at: usize,
    reports: usize,
) -> Trace {
    let stopped = trace(gear, tiers, stop_at);
    assert_eq!(stopped.result, Err(SolveError::Cancelled), "stop {stop_at}");
    assert_eq!(stopped.polls, stop_at);
    assert_eq!(stopped.reports, whole.reports[..reports], "stop {stop_at}");
    let again = trace(gear, tiers, usize::MAX);
    assert_eq!(again.result, whole.result, "stop {stop_at}");
    stopped
}

fn tier(
    angle_deg: f64,
    indices: Vec<f64>,
    constraint: MeetConstraint,
    name: &str,
) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices,
        constraint,
        names: vec![name.to_string()],
        pick: None,
    }
}

fn anchor(angle_deg: f64, indices: Vec<f64>, mast: f64, name: &str) -> MeetTierInput {
    tier(
        angle_deg,
        indices,
        MeetConstraint::ScaleReference(mast),
        name,
    )
}

/// A box with a 45 degree crown and pavilion facet at index 0.5. Phase one puts the crown at
/// `1 - 0.6 / sqrt(2)`; the pavilion facet then cuts that vertex off, so the first
/// refinement sweep moves the crown and a second sweep runs.
fn two_sweep_box() -> Vec<MeetTierInput> {
    vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0, "girdle"),
        anchor(0.0, vec![], 0.6, "table"),
        anchor(-0.0, vec![], 0.6, "culet"),
        tier(45.0, vec![0.5], MeetConstraint::MeetExisting, "A"),
        tier(-45.0, vec![0.5], MeetConstraint::MeetExisting, "B"),
    ]
}

/// Fails when a poll between preparation and finish is dropped (the schedule shifts),
/// a stop becomes a partial result, or a later phase still reports after a stop.
#[test]
fn a_stop_at_each_phase_boundary_cancels_without_later_work() {
    let tiers = two_sweep_box();
    let whole = trace(4, &tiers, usize::MAX);
    assert!(whole.result.is_ok());
    let seen: Vec<(SolvePhase, u32, u32, usize)> = whole
        .reports
        .iter()
        .map(|&(r, polls)| (r.phase, r.sweep, r.blocks_done, polls))
        .collect();
    // Polls: 1 preparation, 5 tiers, 18 anchor planes, 1 pass, then per unsettled tier 1
    // plus 3 for its plane; 1 before the estimate; per sweep 1, 36 of the enumeration over 8
    // real planes and 5 tiers.
    let mut expected = vec![
        (SolvePhase::Constructive, 1, 3, 25),
        (SolvePhase::Constructive, 1, 5, 33),
        (SolvePhase::LeastSquares, 1, 0, 34),
    ];
    let sweeps = u32::try_from((seen.len() - expected.len()) / 2).expect("a few sweeps");
    assert!(sweeps >= 2, "{seen:?}");
    for sweep in 1..=sweeps {
        let start = 35 + 42 * usize::try_from(sweep - 1).expect("a few sweeps");
        expected.push((SolvePhase::Refine, sweep, 0, start));
        expected.push((SolvePhase::Refine, sweep, 5, start + 41));
    }
    assert_eq!(seen, expected);
    // The one poll after the last sweep is the one before `finish`.
    assert_eq!(whole.polls, seen[seen.len() - 1].3 + 1);
    let all = whole.reports.len();
    let per_sweeps = 56 * usize::try_from(sweeps).expect("a few sweeps");
    assert_eq!(whole.work.constructive_triples, 56);
    assert_eq!(whole.work.rebuilt_triples, per_sweeps);

    // In context construction: the second tier's poll, after the girdle's four normals.
    let before = preparation_work();
    let trace_of_stop = trace(4, &tiers, 3);
    assert_eq!(preparation_work(), (before.0 + 4, before.1));
    assert_eq!(trace_of_stop.work.constructive_triples, 0);
    check_stop(4, &tiers, &whole, 3, 0);
    // Between the unsettled tiers: `A` is in the cache (20 + 15 triples), `B` is not.
    let stopped = check_stop(4, &tiers, &whole, 30, 1);
    assert_eq!(stopped.work.constructive_triples, 35);
    // At the estimate boundary.
    let stopped = check_stop(4, &tiers, &whole, 34, 2);
    assert_eq!(stopped.work.constructive_triples, 56);
    assert_eq!(stopped.work.rebuilt_triples, 0);
    // In the second sweep, at its enumeration's first poll.
    let stopped = check_stop(4, &tiers, &whole, 78, 6);
    assert_eq!(stopped.work.rebuilt_triples, 56);
    // Before `finish`.
    let stopped = check_stop(4, &tiers, &whole, whole.polls, all);
    assert_eq!(stopped.work.rebuilt_triples, per_sweeps);
}

/// Fails when the incidence scan does not poll, or turns a stop into partial facts.
#[test]
fn a_stop_inside_the_incidence_scan_publishes_nothing() {
    let tiers = vec![
        anchor(90.0, (0..32).map(f64::from).collect(), 1.0, "girdle"),
        anchor(0.0, vec![], 0.6, "table"),
        anchor(-0.0, vec![], 0.6, "culet"),
        // Names two planes that never meet, so the scan reads every candidate.
        tier(
            45.0,
            vec![0.0],
            MeetConstraint::MeetNamed(vec!["table".to_string(), "culet".to_string()]),
            "C",
        ),
    ];
    let whole = trace(32, &tiers, usize::MAX);
    let facts = &whole.result.as_ref().expect("an uninterrupted solve").1;
    assert_eq!(facts[3].resolved_named, [1, 2]);

    let control = SolveControl::default();
    let ctx = SolveContext::new(32, &tiers);
    let result = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &control)
        .expect("not cancelled");
    let planes = ctx.sweep_planes(&result.mast);
    let candidates = enumerate_candidate_vertices_cancellable(&planes, 6, None)
        .expect("not cancelled")
        .len();
    assert!(candidates > 256, "{candidates}");

    let last_report = whole.reports.last().expect("reports").1;
    // The poll before `finish`, then the enumeration over 35 real planes, then one poll per
    // 256 candidates.
    let enumeration = 35 * 36 / 2;
    let scan_start = last_report + 1 + enumeration;
    assert_eq!(whole.polls, scan_start + candidates.div_ceil(256));
    let stopped = check_stop(32, &tiers, &whole, scan_start + 2, whole.reports.len());
    assert_eq!(stopped.work.rebuilt_triples, whole.work.rebuilt_triples);
}
