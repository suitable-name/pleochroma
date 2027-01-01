//! Cancellation at every checkpoint of both enumerations and through the solver.
//!
//! The stop predicate fires at exactly one chosen poll, so a checkpoint that ignores it
//! lets the run succeed and fails the test.

use super::{test_support::cone_normal, *};
use crate::geometry::meet_solver::{
    MeetConstraint, MeetTierInput, SolveError, SolvedTier, phase1_cache::Phase1Cache,
    solve_meet_points_with, work_probe::measure,
};
use std::cell::Cell;

/// Runs `operation` under a control that stops at poll number `at` only, and returns the
/// result with the number of polls made.
fn stopping_at<T>(at: usize, operation: impl FnOnce(&SolveControl<'_>) -> T) -> (T, usize) {
    let polls = Cell::new(0);
    let stop = || {
        polls.set(polls.get() + 1);
        polls.get() == at
    };
    let result = operation(&SolveControl::with_stop(&stop));
    (result, polls.get())
}

/// Triples counted when a run is cancelled after `pushed` of them: full batches only.
const fn flushed(pushed: usize) -> usize {
    pushed / 8 * 8
}

fn normals(first: u32, count: u32) -> Vec<DVec3> {
    (first..first + count)
        .map(|k| cone_normal(k, if k.is_multiple_of(2) { 0.6 } else { -0.6 }))
        .collect()
}

/// For every poll of `add_tier`, the triples pushed before it: one poll per new plane in
/// the three-new, two-new and one-new loop.
fn insertion_schedule(new: usize, old: usize) -> Vec<usize> {
    let pairs = |count: usize| count * count.saturating_sub(1) / 2;
    let mut pushed = 0;
    let mut schedule = Vec::new();
    for ja in 0..new {
        schedule.push(pushed);
        pushed += pairs(new - 1 - ja);
    }
    for ja in 0..new {
        schedule.push(pushed);
        pushed += (new - 1 - ja) * old;
    }
    for _ in 0..new {
        schedule.push(pushed);
        pushed += pairs(old);
    }
    assert_eq!(pushed, 1020, "C(20, 3) - C(10, 3)");
    schedule
}

fn old_cache() -> Phase1Cache {
    let mut cache = Phase1Cache::new();
    cache
        .add_tier(0, &normals(0, 10), 1.0, &SolveControl::default())
        .expect("a default control never cancels");
    cache
}

/// Every poll of the three new-plane loops. A cancel
/// leaves the cache half-updated (old candidates are revalidated before the first poll),
/// so what stays listed is an ordered part of the old list. Fails when a poll is deleted,
/// ignored or answered with success, or a candidate of the aborted insertion is listed.
#[test]
fn every_insertion_poll_cancels_after_exactly_the_work_before_it() {
    let new = normals(10, 10);
    let schedule = insertion_schedule(10, 10);
    let (result, polls) = stopping_at(usize::MAX, |control| {
        let mut cache = old_cache();
        measure(|| cache.add_tier(1, &new, 1.0, control))
    });
    assert_eq!(result.0, Ok(()));
    assert_eq!(polls, schedule.len(), "no-stop pass");
    assert_eq!(result.1.constructive_triples, 1020);

    let mut genuine = [false; 3];
    for (index, &pushed) in schedule.iter().enumerate() {
        let mut cache = old_cache();
        let bits = |v: DVec3| v.to_array().map(f64::to_bits);
        let held: Vec<[u64; 3]> = cache.candidates.iter().map(|c| bits(c.v)).collect();
        let ((added, work), polls) = stopping_at(index + 1, |control| {
            measure(|| cache.add_tier(1, &new, 1.0, control))
        });
        assert_eq!(added, Err(SolveError::Cancelled), "poll {}", index + 1);
        assert_eq!(polls, index + 1, "no poll after the cancel");
        assert_eq!(
            work.constructive_triples,
            flushed(pushed),
            "poll {}",
            index + 1
        );
        let mut before = held.iter();
        assert!(
            cache
                .candidates
                .iter()
                .all(|c| before.any(|&vertex| vertex == bits(c.v))),
            "nothing of the aborted insertion is published"
        );
        genuine[index / 10] |= work.constructive_triples > 0;
    }
    assert_eq!(
        genuine, [true; 3],
        "each loop was cancelled after real work"
    );
}

/// Every outer and inner poll of the fresh enumeration. Fails when the
/// outer or the inner poll is deleted, or a cancelled scan is returned as a list.
#[test]
fn every_enumeration_poll_cancels_after_exactly_the_work_before_it() {
    let real = 12;
    let mut planes = blank_planes();
    planes.extend(
        normals(0, 12)
            .into_iter()
            .enumerate()
            .map(|(owner, n)| SolvePlane { n, m: 1.0, owner }),
    );
    let mut schedule = Vec::new();
    let mut pushed = 0;
    for a in 0..real {
        schedule.push(pushed);
        for b in (a + 1)..real {
            schedule.push(pushed);
            pushed += real - 1 - b;
        }
    }
    assert_eq!((schedule.len(), pushed), (78, 220));
    // Poll 3 is inside the first outer pass; poll 13 is the second outer poll.
    assert_eq!((schedule[2], schedule[12]), (10, 55));

    let run = |control: &SolveControl<'_>| {
        measure(|| enumerate_candidate_vertices_cancellable(&planes, 6, Some(control)))
    };
    let ((full, work), polls) = stopping_at(usize::MAX, run);
    assert!(full.is_some_and(|list| !list.is_empty()));
    assert_eq!((polls, work.rebuilt_triples), (78, 220));
    for (index, &before) in schedule.iter().enumerate() {
        let ((list, work), polls) = stopping_at(index + 1, run);
        assert!(list.is_none(), "poll {}", index + 1);
        assert_eq!(polls, index + 1);
        assert_eq!(work.rebuilt_triples, flushed(before), "poll {}", index + 1);
    }
}

const fn tier(angle_deg: f64, indices: Vec<f64>, constraint: MeetConstraint) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices,
        constraint,
        names: Vec::new(),
        pick: None,
    }
}

/// An octagonal prism (girdle apothem 1, table and culet at 0.6) with a four-fold 45
/// degree crown tier that the solver places: from geometry alone, or, when `named`, as
/// "Meet G1" with the girdle tier carrying that name.
fn octagon(named: bool) -> Vec<MeetTierInput> {
    use MeetConstraint::ScaleReference;
    let meet = if named {
        MeetConstraint::MeetNamed(vec!["G1".to_owned()])
    } else {
        MeetConstraint::MeetExisting
    };
    let mut tiers = vec![
        tier(90.0, (0..8).map(f64::from).collect(), ScaleReference(1.0)),
        tier(0.0, Vec::new(), ScaleReference(0.6)),
        tier(-0.0, Vec::new(), ScaleReference(0.6)),
        tier(45.0, vec![0.0, 2.0, 4.0, 6.0], meet),
    ];
    if named {
        tiers[0].names.push("G1".to_owned());
    }
    tiers
}

/// The crown's levels over the prism are `(x + y) / sqrt 2`. From geometry alone it takes
/// the second one, `(sqrt 2 - 1 + 0.6) / sqrt 2 = 1 - 0.2 sqrt 2`; meeting the girdle it
/// takes the highest one through a girdle corner, `1.6 / sqrt 2 = 0.8 sqrt 2`.
fn assert_known_octagon(solved: &[SolvedTier], named: bool) {
    let crown = if named {
        0.8 * std::f64::consts::SQRT_2
    } else {
        0.2_f64.mul_add(-std::f64::consts::SQRT_2, 1.0)
    };
    let want = [1.0, 0.6, 0.6, crown];
    assert_eq!(solved.len(), want.len());
    for (tier, mast) in solved.iter().zip(want) {
        assert!((tier.mast - mast).abs() < 1e-9, "{} != {mast}", tier.mast);
    }
}

/// Every checkpoint a solve of the octagon reaches,
/// with and without the named meet that adds the final incidence scan. Fails when an
/// interrupted enumeration is taken as an empty success.
#[test]
fn every_solver_checkpoint_gives_a_typed_cancel_and_a_clean_fresh_solve() {
    let mut cases = 0;
    for named in [false, true] {
        interrupt_every_checkpoint(named);
        cases += 1;
    }
    assert_eq!(cases, 2);
}

fn interrupt_every_checkpoint(named: bool) {
    let tiers = octagon(named);
    let solve = |control: &SolveControl<'_>| measure(|| solve_meet_points_with(8, &tiers, control));
    let ((clean, clean_work), total) = stopping_at(usize::MAX, solve);
    assert_known_octagon(&clean.expect("an unused stop never cancels"), named);
    // C(14, 3) triples of the 14 planes: once incrementally, once per refinement sweep
    // and, with a named meet, once more for the final incidence.
    assert_eq!(clean_work.constructive_triples, 364);
    let scans = if named { 2 } else { 1 };
    assert!(clean_work.rebuilt_triples >= scans * 364);
    assert!(total < 2000, "finite poll budget, got {total}");

    let (mut in_insertion, mut in_refinement, mut in_last_scan) = (false, false, false);
    let last_scan_start = clean_work.rebuilt_triples - 364;
    for at in 1..=total {
        let ((result, work), polls) = stopping_at(at, solve);
        assert_eq!(result.map(|_| ()), Err(SolveError::Cancelled), "poll {at}");
        assert_eq!(polls, at, "no poll after the cancel");
        in_insertion |= work.rebuilt_triples == 0
            && work.constructive_triples > 0
            && work.constructive_triples < 364;
        in_refinement |=
            work.rebuilt_triples > 0 && work.rebuilt_triples < clean_work.rebuilt_triples;
        in_last_scan |= work.rebuilt_triples > last_scan_start
            && work.rebuilt_triples < clean_work.rebuilt_triples;
        let fresh = solve_meet_points_with(8, &tiers, &SolveControl::default());
        assert_known_octagon(&fresh.expect("a default control never cancels"), named);
    }
    assert!(in_insertion, "a cancel inside phase 1 after real work");
    assert!(in_refinement, "a cancel inside phase 3 after real work");
    assert!(in_last_scan, "a cancel inside the last full scan");
}
