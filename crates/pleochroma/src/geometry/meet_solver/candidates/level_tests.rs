//! Level grouping and instance support against exhaustive signed distances.

use super::*;
use std::cell::Cell;

const TOL: f64 = 1e-5;
const SUPPORT: f64 = 4e-5;

/// Levels by repeatedly taking the largest remaining value and removing everything within
/// the tolerance of it.
fn oracle_levels(values: &[f64]) -> Vec<f64> {
    let mut rest = values.to_vec();
    let mut heads = Vec::new();
    while let Some(head) = rest.iter().copied().reduce(f64::max) {
        heads.push(head);
        rest.retain(|&value| head - value > TOL);
    }
    heads
}

/// The levels every stream reaches within the support tolerance, or all of them.
fn oracle_support(levels: &[f64], streams: &[Vec<f64>]) -> Vec<f64> {
    let kept: Vec<f64> = levels
        .iter()
        .copied()
        .filter(|head| {
            streams
                .iter()
                .all(|stream| stream.iter().any(|value| (value - head).abs() <= SUPPORT))
        })
        .collect();
    if kept.is_empty() {
        levels.to_vec()
    } else {
        kept
    }
}

fn grouped(values: &[f64]) -> Vec<f64> {
    group_levels(values.to_vec())
}

/// Fails when a value is compared with the previous
/// sample instead of the level's head, or the tolerance is not inclusive.
#[test]
fn levels_are_grouped_against_the_descending_head() {
    let chain = [0.0, 0.75 * TOL, 1.5 * TOL];
    assert_eq!(grouped(&chain), [1.5 * TOL, 0.0]);
    let cases: [(&[f64], &[f64]); 6] = [
        (&[0.0, TOL], &[TOL]),
        (&[0.0, TOL.next_down()], &[TOL.next_down()]),
        (&[0.0, TOL.next_up()], &[TOL.next_up(), 0.0]),
        (&[-TOL, 0.0], &[0.0]),
        (&[-TOL.next_up(), 0.0], &[0.0, -TOL.next_up()]),
        (&[], &[]),
    ];
    for (values, want) in cases {
        assert_eq!(grouped(values), want, "{values:?}");
        assert_eq!(oracle_levels(values), want, "oracle, {values:?}");
    }
    let mut buffer = chain.to_vec();
    assert_eq!(group_levels_in(&mut buffer), oracle_levels(&chain));
}

fn vertices(points: &[DVec3]) -> Vec<CandidateVertex> {
    points
        .iter()
        .map(|&v| CandidateVertex {
            v,
            violated: None,
            owners: [0, 1, 2],
        })
        .collect()
}

fn filtered(levels: &[f64], normals: &[DVec3], points: &[DVec3]) -> Vec<f64> {
    let owned = vertices(points);
    let usable: Vec<&CandidateVertex> = owned.iter().collect();
    filter_levels_by_instance_support(levels.to_vec(), normals, &usable)
}

/// Empty levels, one normal, partial overlap across instances, signed
/// values and near misses at 4e-5. Fails when projections are taken absolute or the
/// instances are united instead of intersected.
#[test]
fn instance_support_is_signed_inclusive_and_an_intersection() {
    let two = [DVec3::Z, DVec3::X];
    let three = [DVec3::Z, DVec3::X, DVec3::Y];
    let corners = [DVec3::new(3.0, 2.0, 0.0), DVec3::new(2.0, 1.0, 0.0)];
    assert_eq!(filtered(&[], &three, &corners), [] as [f64; 0]);
    assert_eq!(filtered(&[7.0, 6.0], &[DVec3::Z], &corners), [7.0, 6.0]);
    // X reaches {3, 2}, Y reaches {2, 1}.
    assert_eq!(filtered(&[3.0, 2.0, 1.0, 0.0], &three, &corners), [2.0]);
    assert_eq!(filtered(&[1.0, -1.0], &two, &[DVec3::NEG_X]), [-1.0]);
    for (value, hit) in [
        (SUPPORT, true),
        (-SUPPORT, true),
        (SUPPORT.next_up(), false),
        (-SUPPORT.next_up(), false),
    ] {
        let points = [DVec3::new(5.0, 0.0, 0.0), DVec3::new(value, 0.0, 0.0)];
        let want: &[f64] = if hit { &[5.0, 0.0] } else { &[5.0] };
        assert_eq!(filtered(&[5.0, 0.0], &two, &points), want, "{value:e}");
    }
}

/// Runs the stream core and records how many streams were created and values read.
fn run_streams(levels: &[f64], streams: &[Vec<f64>]) -> (Vec<f64>, usize, usize) {
    let created = Cell::new(0);
    let read = Cell::new(0);
    let (made, pulled) = (&created, &read);
    let result = filter_levels_by_value_streams(
        levels.to_vec(),
        SUPPORT,
        streams.iter().map(|stream| {
            made.set(made.get() + 1);
            stream
                .iter()
                .copied()
                .inspect(move |_| pulled.set(pulled.get() + 1))
        }),
    );
    (result, created.get(), read.get())
}

/// Disjoint instances give back the ordered list and
/// no later stream is read. Fails on union, on an empty result, or on further reads.
#[test]
fn a_lost_intersection_returns_the_ordered_levels_and_reads_no_further() {
    let levels = [3.0, 2.0, 1.0, 0.0];
    let streams = [vec![3.0], vec![2.0], vec![1.0; 100], vec![1.0; 100]];
    let (result, created, read) = run_streams(&levels, &streams);
    assert_eq!(result, levels);
    assert_eq!(created, 2);
    assert_eq!(read, 2);

    // A level common to all five streams survives each of them.
    let streams: Vec<Vec<f64>> = (0..5).map(|k| vec![f64::from(k) + 10.0, 2.0]).collect();
    let (result, created, read) = run_streams(&levels, &streams);
    assert_eq!(result, [2.0]);
    assert_eq!(created, 5);
    assert_eq!(read, 10);

    // Flags set before a scan are cleared by it.
    let mut hit = [true; 4];
    assert_eq!(
        mark_levels_hit_by_values(&levels, SUPPORT, [50.0, -50.0], &mut hit),
        2
    );
    assert_eq!(hit, [false; 4]);
}

/// Every pair of subsets of a value pool around the levels, against the
/// signed-distance oracle.
#[test]
fn every_pair_of_small_streams_matches_the_exhaustive_oracle() {
    let levels = [2.0, 1.0, 0.0, -1.0];
    let pool = [2.0, 1.0 + 2e-5, -2e-5, -1.0 - 3e-5, 1.0 + 5e-5];
    let subset = |mask: u32| -> Vec<f64> {
        pool.iter()
            .enumerate()
            .filter(|&(bit, _)| mask & (1 << bit) != 0)
            .map(|(_, &value)| value)
            .collect()
    };
    let (mut pairs, mut pruned, mut fallbacks) = (0, 0, 0);
    for first in 0..32 {
        for second in 0..32 {
            let streams = [subset(first), subset(second)];
            let want = oracle_support(&levels, &streams);
            let (result, ..) = run_streams(&levels, &streams);
            assert_eq!(result, want, "{streams:?}");
            pairs += 1;
            if want.len() < levels.len() {
                pruned += 1;
            } else {
                fallbacks += 1;
            }
        }
    }
    assert_eq!(pairs, 1024);
    assert!(pruned > 0 && fallbacks > 0);
}
