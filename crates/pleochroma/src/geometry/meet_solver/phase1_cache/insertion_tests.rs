//! Every cache insertion, revalidation and merge against the independent triple loop.

use super::{CachedCandidate, Phase1Cache, PlaneRec, merge_sorted, revalidate};
use crate::geometry::meet_solver::{
    SolveControl,
    candidates::{
        enumerate_candidate_vertices_cancellable,
        test_support::{
            OraclePlane, RESIDUAL, assert_vertex, ladder, oracle_vertices, solve_planes,
        },
    },
};
use glam::DVec3;

type Key = [(usize, usize); 3];
/// Key, violator and point bits of one cached candidate.
type Held = (Key, Option<usize>, [u64; 3]);

fn add(cache: &mut Phase1Cache, all: &mut Vec<OraclePlane>, owner: usize, ns: &[DVec3], mast: f64) {
    cache
        .add_tier(owner, ns, mast, &SolveControl::default())
        .expect("a default control never cancels");
    all.extend(ns.iter().enumerate().map(|(instance, &n)| OraclePlane {
        owner,
        instance,
        normal: n.to_array(),
        offset: mast,
    }));
    all.sort_by_key(|plane| (plane.owner, plane.instance));
}

/// The cache against the oracle (keys, points, violators) and, as secondary evidence,
/// bit for bit against a fresh enumeration.
fn check(step: &str, cache: &Phase1Cache, all: &[OraclePlane]) {
    let want = oracle_vertices(all);
    let keys: Vec<Key> = cache.candidates.iter().map(|c| c.key).collect();
    let want_keys: Vec<Key> = want.iter().map(|c| c.key).collect();
    assert_eq!(keys, want_keys, "{step}");
    for (got, expected) in cache.candidates.iter().zip(&want) {
        assert_vertex(step, got.v, got.violated, expected);
    }
    let fresh =
        enumerate_candidate_vertices_cancellable(&solve_planes(all), 6, None).expect("no control");
    assert_eq!(fresh.len(), cache.candidates.len(), "{step}");
    for (got, other) in cache.candidates.iter().zip(&fresh) {
        assert_eq!(
            got.v.to_array().map(f64::to_bits),
            other.v.to_array().map(f64::to_bits)
        );
        assert_eq!(got.violated, other.violated, "{step}");
    }
}

/// The violators recorded for `key`, empty when the cache does not hold it.
fn verdict(cache: &Phase1Cache, key: Key) -> Vec<Option<usize>> {
    cache
        .candidates
        .iter()
        .filter(|c| c.key == key)
        .map(|c| c.violated)
        .collect()
}

fn snapshot(cache: &Phase1Cache) -> Vec<Held> {
    cache
        .candidates
        .iter()
        .map(|c| (c.key, c.violated, c.v.to_array().map(f64::to_bits)))
        .collect()
}

/// The keys of `after` that `before` did not hold, and whether the last key of `after`
/// is one of them.
fn last_is_new(before: &[Held], cache: &Phase1Cache) -> bool {
    let last = cache.candidates.last().expect("a nonempty cache").key;
    before.iter().all(|&(key, ..)| key != last)
}

/// The corner `(1, 1, 1)` of the box built by the tiers of owners 5, 1 and 7.
const CORNER: Key = [(5, 0), (5, 1), (5, 2)];

/// The box tiers, inserted out of owner order: one, three and two instances.
fn build_box(cache: &mut Phase1Cache, all: &mut Vec<OraclePlane>) {
    add(cache, all, 5, &[DVec3::X, DVec3::Y, DVec3::Z], 1.0);
    check("three new planes", cache, all);
    assert_eq!(cache.candidates.len(), 1);
    assert_eq!(verdict(cache, CORNER), [None]);

    let before = snapshot(cache);
    add(cache, all, 1, &[DVec3::NEG_X], 1.0);
    check("one new and two old planes", cache, all);
    assert_eq!(cache.candidates.len(), 2);
    assert_eq!(cache.candidates[0].key, [(1, 0), (5, 1), (5, 2)]);
    assert!(!last_is_new(&before, cache), "the old list's tail");

    let before = snapshot(cache);
    add(cache, all, 7, &[DVec3::NEG_Y, DVec3::NEG_Z], 1.0);
    check("two new and one old plane", cache, all);
    assert!(last_is_new(&before, cache), "the new list's tail");
}

/// Fails when a triple family is omitted, the list
/// keeps insertion order, or a second owner's violation is retained.
#[test]
fn every_insertion_matches_the_independent_triple_loop() {
    let mut cache = Phase1Cache::new();
    let mut all = Vec::new();
    build_box(&mut cache, &mut all);
    let corners: [Key; 8] = [
        [(1, 0), (5, 1), (5, 2)],
        [(1, 0), (5, 1), (7, 1)],
        [(1, 0), (5, 2), (7, 0)],
        [(1, 0), (7, 0), (7, 1)],
        CORNER,
        [(5, 0), (5, 1), (7, 1)],
        [(5, 0), (5, 2), (7, 0)],
        [(5, 0), (7, 0), (7, 1)],
    ];
    let keys: Vec<Key> = cache.candidates.iter().map(|c| c.key).collect();
    assert_eq!(keys, corners);
    assert!(cache.candidates.iter().all(|c| c.violated.is_none()));

    // x + y + z <= 1.5 * sqrt(3) cuts only the corner (1, 1, 1).
    add(&mut cache, &mut all, 3, &[DVec3::ONE.normalize()], 1.5);
    check("first cut", &cache, &all);
    assert_eq!(verdict(&cache, CORNER), [Some(3)], "marked, nonempty");

    // x + y <= 1.2 * sqrt(2) cuts the same corner for a second owner.
    add(
        &mut cache,
        &mut all,
        2,
        &[DVec3::new(1.0, 1.0, 0.0).normalize()],
        1.2,
    );
    check("second cut", &cache, &all);
    assert_eq!(verdict(&cache, CORNER), [] as [Option<usize>; 0], "removed");
    assert!(!cache.candidates.is_empty());

    // A plane coincident with owner 5's first one: each of its corners gets a second key.
    add(&mut cache, &mut all, 0, &[DVec3::X], 1.0);
    check("coincident plane", &cache, &all);
    for key in [[(0, 0), (7, 0), (7, 1)], [(5, 0), (7, 0), (7, 1)]] {
        assert_eq!(verdict(&cache, key), [None], "{key:?}");
    }

    // Every triple with x = 200 lies outside the blank: nothing is added or changed.
    let before = snapshot(&cache);
    add(&mut cache, &mut all, 4, &[DVec3::X], 200.0);
    check("no valid point", &cache, &all);
    assert_eq!(snapshot(&cache), before);
    add(&mut cache, &mut all, 6, &[], 1.0);
    check("no planes", &cache, &all);
    assert_eq!(snapshot(&cache), before);
}

/// An empty cache, a first addition without any valid point, and the
/// first points appearing afterwards.
#[test]
fn an_empty_cache_stays_empty_until_a_valid_point_exists() {
    let mut cache = Phase1Cache::new();
    let mut all = Vec::new();
    add(&mut cache, &mut all, 4, &[DVec3::X, DVec3::NEG_X], 1.0);
    check("parallel pair", &cache, &all);
    assert!(cache.candidates.is_empty());
    add(&mut cache, &mut all, 2, &[DVec3::Y], 1.0);
    check("still no point", &cache, &all);
    assert!(cache.candidates.is_empty());
    add(&mut cache, &mut all, 3, &[DVec3::Z], 1.0);
    check("first corners", &cache, &all);
    assert_eq!(cache.candidates.len(), 2);
}

/// Incremental insertion whose final batch is partial or full. Fails
/// when `add_tier` drops the last partial batch.
#[test]
fn every_insertion_tail_reaches_the_cache() {
    for count in [3_u32, 4, 5, 6, 7, 8, 11] {
        let mut cache = Phase1Cache::new();
        let mut all = Vec::new();
        for plane in ladder(count) {
            add(
                &mut cache,
                &mut all,
                plane.owner,
                &[DVec3::from_array(plane.normal)],
                plane.offset,
            );
            check("ladder", &cache, &all);
        }
        let last = usize::try_from(count).expect("small");
        let corner = [(last - 3, 0), (last - 2, 0), (last - 1, 0)];
        assert_eq!(verdict(&cache, corner), [None], "{count} planes");
    }
}

const fn cached(x: f64, violated: Option<usize>, key: usize) -> CachedCandidate {
    CachedCandidate {
        v: DVec3::new(x, 0.0, 0.0),
        violated,
        key: [(key, 0), (key, 1), (key, 2)],
    }
}

fn listed(list: &[CachedCandidate]) -> Vec<(usize, Option<usize>)> {
    list.iter().map(|c| (c.key[0].0, c.violated)).collect()
}

/// Revalidation at the residual limit. Fails when the
/// limit is not exclusive, a repeated violation by the recorded owner removes the point,
/// or a second owner's violation keeps it.
#[test]
fn revalidation_marks_keeps_and_removes_by_owner() {
    let planes: Vec<PlaneRec> = (0..2)
        .map(|instance| PlaneRec {
            n: DVec3::X,
            m: 0.0,
            owner: 7,
            instance,
        })
        .collect();
    for (r, beyond) in [(RESIDUAL, false), (RESIDUAL.next_up(), true)] {
        let mut list = vec![
            cached(r, None, 0),
            cached(r, Some(3), 1),
            cached(r, Some(7), 2),
            cached(-1.0, Some(3), 3),
            cached(-1.0, None, 4),
        ];
        revalidate(&mut list, &planes, 7);
        let want: &[(usize, Option<usize>)] = if beyond {
            &[(0, Some(7)), (2, Some(7)), (3, Some(3)), (4, None)]
        } else {
            &[
                (0, None),
                (1, Some(3)),
                (2, Some(7)),
                (3, Some(3)),
                (4, None),
            ]
        };
        assert_eq!(listed(&list), want, "residual {r:e}");
    }
    let mut list = vec![cached(5.0, Some(3), 0)];
    revalidate(&mut list, &[], 7);
    assert_eq!(listed(&list), [(0, Some(3))]);
}

/// Both merge tails and both empty sides. Fails when a remaining tail is
/// lost or the two lists are concatenated.
#[test]
fn merging_keeps_both_tails_in_key_order() {
    let run = |first: &[usize], second: &[usize]| {
        let make = |keys: &[usize]| {
            keys.iter()
                .map(|&key| cached(0.0, None, key))
                .collect::<Vec<_>>()
        };
        merge_sorted(make(first), make(second))
            .iter()
            .map(|c| c.key[0].0)
            .collect::<Vec<_>>()
    };
    assert_eq!(run(&[1, 3, 5, 6], &[2]), [1, 2, 3, 5, 6]);
    assert_eq!(run(&[1], &[0, 2, 4]), [0, 1, 2, 4]);
    assert_eq!(run(&[], &[1, 2]), [1, 2]);
    assert_eq!(run(&[1, 2], &[]), [1, 2]);
    assert_eq!(run(&[], &[]), [] as [usize; 0]);
}
