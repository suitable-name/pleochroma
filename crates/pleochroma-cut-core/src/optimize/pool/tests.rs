//! Boundary tests of the pool: when two states are one candidate, what each offer leaves in the
//! pool, and the order the rivals come out in.

use super::{CandidatePool, PoolEntry, similar};
use crate::{design::Design, optimize::tests::fixtures::brilliant};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// A brilliant whose table (tier 0) is pinned at `mast`.
fn depths(mast: f64) -> Design {
    constrained(MeetConstraint::ScaleReference(mast))
}

fn constrained(constraint: MeetConstraint) -> Design {
    let mut design = brilliant();
    design.tiers[0].constraint = constraint;
    design
}

/// How many entries an enabled pool keeps after offering `first` and then `second`.
fn kept_of_two(separation: f64, first: &[f64], second: &[f64]) -> usize {
    let mut pool = CandidatePool::new(3, separation);
    pool.offer(first.to_vec(), 1.0);
    pool.offer(second.to_vec(), 2.0);
    pool.entries().len()
}

/// Two angles are one candidate only below the separation less the tolerance; fails
/// when the tolerance is dropped or the comparison is `<=`.
#[test]
fn the_separation_is_strict_and_allows_for_the_tolerance() {
    let cases = [(0.5 - 2e-9, 1), (0.5 - 1e-9, 2), (0.5 - 5e-10, 2), (0.5, 2)];
    for (angle, kept) in cases {
        assert_eq!(kept_of_two(0.5, &[0.0], &[angle]), kept, "{angle}");
        assert_eq!(kept_of_two(0.5, &[0.0], &[-angle]), kept, "-{angle}");
    }
}

/// A non-finite or non-positive separation becomes 1e-6; fails when it is used as given
/// (NaN keeps look-alikes apart, infinity merges everything).
#[test]
fn an_unusable_separation_becomes_the_smallest_one() {
    let unusable = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0];
    for separation in unusable {
        assert_eq!(kept_of_two(separation, &[0.0], &[5e-7]), 1, "{separation}");
        assert_eq!(kept_of_two(separation, &[0.0], &[2e-6]), 2, "{separation}");
    }
}

/// States of different length are never the same candidate; fails when the lengths are
/// zipped away.
#[test]
fn states_of_different_length_are_distinct() {
    assert_eq!(kept_of_two(0.5, &[0.0], &[0.0, 0.0]), 2);
    assert_eq!(kept_of_two(0.5, &[], &[0.0]), 2);
    assert!(!similar(0.5, &[], &[0.0]));
    assert!(similar(0.5, &[], &[]));
}

/// The pool after offering `first` (score 2) and then `second` (score 1) with no free angle.
fn mast_only(first: &Design, second: &Design) -> Vec<PoolEntry> {
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer_design(first, &[], 2.0);
    pool.offer_design(second, &[], 1.0);
    pool.into_entries()
}

/// With no free angle the masts tell states apart, relative to their size with an
/// absolute floor near zero; fails when every empty-angle state is merged, or the comparison is
/// absolute or unfloored. Where they merge, the better design is the one kept.
#[test]
fn a_mast_only_run_compares_the_masts_relatively_with_a_floor() {
    let cases = [
        (1.0, 1.0 + 9.9e-6, true),
        (1.0, 1.0 + 1.01e-5, false),
        (1000.0, 1000.005, true),
        (1000.0, 1000.02, false),
        (-1.0, -1.000_005, true),
        (0.0, 0.0, true),
        (0.0, 1e-15, true),
        (0.0, 1e-13, false),
    ];
    let mut checked = 0;
    for (a, b, same) in cases {
        let entries = mast_only(&depths(a), &depths(b));
        assert_eq!(entries.len(), if same { 1 } else { 2 }, "{a} {b}");
        assert_eq!(entries[0].design, Some(depths(b)), "{a} {b}");
        checked += 1;
    }
    assert_eq!(checked, 8);
}

/// Constraints that are not masts compare for equality and the tier count counts; fails
/// when a non-scale row is ignored or compared as a depth.
#[test]
fn a_mast_only_run_compares_other_constraints_for_equality() {
    let named = |name: &str| constrained(MeetConstraint::MeetNamed(vec![name.to_string()]));
    let existing = constrained(MeetConstraint::MeetExisting);
    assert_eq!(mast_only(&existing, &existing).len(), 1);
    assert_eq!(mast_only(&named("P1"), &named("P1")).len(), 1);
    assert_eq!(mast_only(&existing, &named("P1")).len(), 2);
    assert_eq!(mast_only(&named("P1"), &named("P2")).len(), 2);
    assert_eq!(mast_only(&existing, &depths(0.32)).len(), 2);
    let mut shorter = brilliant();
    shorter.tiers.pop();
    assert_eq!(mast_only(&brilliant(), &shorter).len(), 2);
}

/// With a free angle the same depth difference is one candidate; fails when masts are
/// read although angles exist.
#[test]
fn equal_angles_with_distinct_depths_are_one_candidate_only_with_a_free_angle() {
    let (shallow, deep) = (depths(1.0), depths(2.0));
    assert_eq!(mast_only(&shallow, &deep).len(), 2);
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer_design(&shallow, &[1], 2.0);
    pool.offer_design(&deep, &[1], 1.0);
    let entries = pool.into_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].design, Some(deep));
}

/// A state without a design (a synthetic engine) counts as the same depths; fails when a
/// missing design makes states distinct.
#[test]
fn a_state_without_a_design_has_the_same_depths() {
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer(Vec::new(), 2.0);
    pool.offer(Vec::new(), 1.0);
    assert_eq!(pool.entries().len(), 1);
    pool.offer_design(&depths(5.0), &[], 0.5);
    assert_eq!(pool.entries().len(), 1);
    assert_eq!(pool.entries()[0].design, Some(depths(5.0)));
}

/// A disabled pool keeps nothing from a design or an entry, and no pool keeps a
/// non-finite score; fails when either guard is skipped on one of the offer routes.
#[test]
fn disabled_pools_and_unusable_scores_keep_nothing() {
    let design = brilliant();
    for capacity in [0, 1] {
        let mut pool = CandidatePool::new(capacity, 0.5);
        pool.offer_design(&design, &[1], 1.0);
        pool.offer_entry(one(3.0, 1.0, 0));
        assert_eq!(pool.entries().len(), 0, "capacity {capacity}");
    }
    let mut pool = CandidatePool::new(3, 0.5);
    for score in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        pool.offer_design(&design, &[1], score);
        pool.offer_entry(one(3.0, score, 0));
    }
    assert_eq!(pool.entries().len(), 0);
    pool.offer_design(&design, &[1], 1.0);
    assert_eq!(pool.entries().len(), 1, "the finite control is kept");
}

/// A one-angle state.
fn one(angle: f64, score: f32, start: usize) -> PoolEntry {
    PoolEntry {
        angles: vec![angle],
        design: None,
        score,
        start,
    }
}

/// Every offer leaves exactly this sequence: a duplicate with an equal or worse score is
/// dropped and a better one replaces it with its own start; fails when an equal score replaces.
#[test]
fn duplicates_are_dropped_or_replace_by_score() {
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer_entry(one(0.0, 2.0, 1));
    assert_eq!(pool.entries(), [one(0.0, 2.0, 1)]);
    pool.offer_entry(one(0.2, 2.0, 2));
    assert_eq!(pool.entries(), [one(0.0, 2.0, 1)], "the equal one is late");
    pool.offer_entry(one(0.2, 3.0, 3));
    assert_eq!(pool.entries(), [one(0.0, 2.0, 1)]);
    pool.offer_entry(one(0.2, 1.0, 4));
    assert_eq!(pool.entries(), [one(0.2, 1.0, 4)]);
}

/// A state resembling two entries evicts both only when it beats both; fails when one
/// better neighbor does not stop it.
#[test]
fn a_state_between_two_entries_must_beat_both() {
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer_entry(one(0.0, 1.0, 1));
    pool.offer_entry(one(0.6, 4.0, 2));
    pool.offer_entry(one(0.3, 2.0, 3));
    assert_eq!(pool.entries(), [one(0.0, 1.0, 1), one(0.6, 4.0, 2)]);

    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer_entry(one(0.0, 3.0, 1));
    pool.offer_entry(one(0.6, 4.0, 2));
    pool.offer_entry(one(0.3, 2.0, 3));
    assert_eq!(pool.entries(), [one(0.3, 2.0, 3)]);
}

/// Equal scores keep their arrival order and the latest is cut at capacity; fails when a
/// tie is inserted ahead of an earlier one.
#[test]
fn ties_keep_arrival_order_under_the_capacity() {
    let mut pool = CandidatePool::new(2, 0.5).offering_on_start(9);
    pool.offer_entry(one(0.0, 1.0, 1));
    pool.offer_entry(one(5.0, 1.0, 2));
    pool.offer_entry(one(9.0, 1.0, 3));
    assert_eq!(pool.entries(), [one(0.0, 1.0, 1), one(5.0, 1.0, 2)]);
    pool.offer_entry(one(7.0, 0.5, 4));
    let expected = [one(7.0, 0.5, 4), one(0.0, 1.0, 1)];
    assert_eq!(pool.entries(), expected);

    let mut unranked = pool.into_entries();
    unranked.swap(0, 1);
    assert_ne!(
        unranked, expected,
        "putting the weaker state first changes the winner"
    );
}

/// The mast-only state at `mast`.
fn state(mast: f64, score: f32, start: usize) -> PoolEntry {
    PoolEntry {
        angles: Vec::new(),
        design: Some(depths(mast)),
        score,
        start,
    }
}

/// States at masts 1 to 4, ranked in that order, seen on starts 10 to 13.
fn four(capacity: usize) -> CandidatePool {
    let mut pool = CandidatePool::new(capacity, 0.5);
    for (mast, score, start) in [
        (1.0, 1.0, 10),
        (2.0, 2.0, 11),
        (3.0, 3.0, 12),
        (4.0, 4.0, 13),
    ] {
        pool.offer_entry(state(mast, score, start));
    }
    pool
}

/// The rivals named by their masts, each with the score and start it must still carry.
fn states(masts: &[u8]) -> Vec<PoolEntry> {
    masts
        .iter()
        .map(|&mast| state(f64::from(mast), f32::from(mast), 9 + usize::from(mast)))
        .collect()
}

/// The lead is rotated to the front before the cut and its peers keep their order; fails
/// when the list is truncated first, or the lead is swapped instead of rotated. Whole entries
/// are compared, so a design moved without its score or start fails.
#[test]
fn the_lead_is_promoted_before_the_cut_and_peers_keep_their_order() {
    let not_held = depths(9.0);
    let cases: [(f64, &[u8]); 4] = [
        (7.0, &[1, 2, 3]),
        (1.0, &[1, 2, 3]),
        (3.0, &[3, 1, 2]),
        (4.0, &[4, 1, 2]),
    ];
    for (lead, expected) in cases {
        let rivals = four(4).rivals_led_by(&not_held, &depths(lead), &[]);
        assert_eq!(rivals, states(expected), "lead {lead}");
    }
}

/// The end point is never a rival, led or not, told apart by depth alone; fails when
/// the best state survives the exclusion or leads the list.
#[test]
fn the_end_point_is_excluded_before_the_lead_is_promoted() {
    let best = depths(2.0);
    let cases: [(f64, &[u8]); 4] = [
        (4.0, &[4, 1, 3]),
        (1.0, &[1, 3, 4]),
        (2.0, &[1, 3, 4]),
        (7.0, &[1, 3, 4]),
    ];
    for (lead, expected) in cases {
        let rivals = four(4).rivals_led_by(&best, &depths(lead), &[]);
        assert_eq!(rivals, states(expected), "lead {lead}");
    }
    assert_eq!(four(4).rivals_for_design(&best, &[]), states(&[1, 3, 4]));
    assert_eq!(
        four(4).rivals_for_design(&depths(9.0), &[]),
        states(&[1, 2, 3])
    );
}

/// Capacities zero and one give no rival, and two gives one, the lead when it is held.
#[test]
fn small_capacities_give_no_rival_or_only_the_lead() {
    let not_held = depths(9.0);
    for capacity in [0, 1] {
        let led = four(capacity).rivals_led_by(&not_held, &depths(2.0), &[]);
        assert_eq!(led.len(), 0, "capacity {capacity}");
        let plain = four(capacity).rivals_for_design(&not_held, &[]);
        assert_eq!(plain.len(), 0, "capacity {capacity}");
    }
    let led = four(2).rivals_led_by(&not_held, &depths(2.0), &[]);
    assert_eq!(led, states(&[2]));
    let plain = four(2).rivals_led_by(&not_held, &depths(7.0), &[]);
    assert_eq!(plain, states(&[1]));
}

/// Shifted start numbers are raised once and travel with their own state through the
/// rotation; fails when the rivals shift them again or mix them up.
#[test]
fn shifted_starts_travel_with_their_states() {
    let rivals = four(4)
        .shifted_starts(3)
        .rivals_led_by(&depths(9.0), &depths(4.0), &[]);
    assert_eq!(
        rivals,
        vec![
            state(4.0, 4.0, 16),
            state(1.0, 1.0, 13),
            state(2.0, 2.0, 14)
        ]
    );
}

/// A brilliant with its star tier (tier 1) at `angle` and its table at `mast`.
fn turned(angle: f64, mast: f64) -> Design {
    let mut design = depths(mast);
    design.tiers[1].angle_deg = angle;
    design
}

/// With a free angle the lead is found by its angle, whatever its depths; fails when
/// masts are read although angles exist.
#[test]
fn a_lead_with_a_free_angle_is_found_by_its_angle() {
    let mut pool = CandidatePool::new(4, 0.5);
    for (angle, score) in [(10.0, 1.0), (12.0, 2.0), (14.0, 3.0)] {
        pool.offer_design(&turned(angle, 1.0), &[1], score);
    }
    let rivals = pool.rivals_led_by(&turned(30.0, 1.0), &turned(14.0, 9.0), &[1]);
    let angles: Vec<_> = rivals.iter().map(|e| (e.angles[0], e.score)).collect();
    assert_eq!(angles, [(14.0, 3.0), (10.0, 1.0), (12.0, 2.0)]);
    assert_eq!(rivals[0].design, Some(turned(14.0, 1.0)));
}

/// A lead that resembles two kept states promotes the better ranked one; fails when the
/// last match is taken.
#[test]
fn a_lead_between_two_states_promotes_the_better_one() {
    let mut pool = CandidatePool::new(4, 0.5);
    pool.offer(vec![5.0], 1.0);
    pool.offer(vec![0.6], 2.0);
    pool.offer(vec![0.0], 3.0);
    let rivals = pool.rivals_led_by_angles((&[9.0][..], None), (&[0.3][..], None));
    assert_eq!(
        rivals,
        [one(0.6, 2.0, 0), one(5.0, 1.0, 0), one(0.0, 3.0, 0)]
    );
}
