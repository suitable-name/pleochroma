//! Tests of the instance-support level filter: the unsorted early-stopping scan
//! against a scalar reference (including non-finite values), the stream
//! core's read-once behavior, and the wrapper's equality with that core.

use super::{super::LEVEL_TOL, tests::lcg, *};

/// Per-level scalar reference, for the
/// unsorted-scan version above.
fn filter_levels_by_instance_support_scalar(
    levels: &[f64],
    normals_i: &[DVec3],
    usable: &[&CandidateVertex],
) -> Vec<f64> {
    if normals_i.len() < 2 || levels.is_empty() {
        return levels.to_vec();
    }
    let tol = 4.0 * LEVEL_TOL;
    let supported: Vec<f64> = levels
        .iter()
        .copied()
        .filter(|&head| {
            normals_i[1..].iter().all(|&normal| {
                usable.iter().any(|candidate| {
                    let value = normal.dot(candidate.v);
                    if value.is_finite() && head.is_finite() {
                        (value - head).abs() <= tol
                    } else {
                        value.total_cmp(&(head - tol)).is_ge()
                            && value.total_cmp(&(head + tol)).is_le()
                    }
                })
            })
        })
        .collect();
    if supported.is_empty() {
        levels.to_vec()
    } else {
        supported
    }
}

/// The support scan returns the scalar reference's levels bit for bit, including
/// non-finite and signed-zero values, and levels placed exactly on the tolerance edge.
#[test]
fn filter_levels_by_instance_support_matches_scalar_reference_with_non_finite_values() {
    let mut state = 21u64;
    let tol = 4.0 * LEVEL_TOL;
    for _case in 0..200 {
        let normals_i = vec![DVec3::X, DVec3::X, DVec3::Y, DVec3::Z];
        let owned_verts: Vec<CandidateVertex> = (0..24)
            .map(|k| {
                let v = match k % 8 {
                    0 => DVec3::new(f64::NAN, f64::NAN, f64::NAN),
                    1 => DVec3::new(-f64::NAN, 0.0, 0.0),
                    2 => DVec3::new(f64::INFINITY, -0.0, 0.0),
                    3 => DVec3::new(0.0, -0.0, -0.0),
                    // Exactly one tolerance above a level of the grid below.
                    4 => DVec3::new(0.0, 0.5 + tol, 0.5 - tol),
                    _ => DVec3::new(lcg(&mut state), lcg(&mut state), lcg(&mut state)) * 2.0,
                };
                CandidateVertex {
                    v,
                    violated: None,
                    owners: [0, 1, 2],
                }
            })
            .collect();
        let usable: Vec<&CandidateVertex> = owned_verts.iter().collect();
        let levels: Vec<f64> = {
            let mut v: Vec<f64> = (0..8).map(|_| lcg(&mut state) * 2.0).collect();
            v.push(0.5);
            v.sort_by(|x, y| y.partial_cmp(x).unwrap());
            v
        };
        let want = filter_levels_by_instance_support_scalar(&levels, &normals_i, &usable);
        let got = filter_levels_by_instance_support(levels, &normals_i, &usable);
        assert_eq!(want.len(), got.len());
        for (w, g) in want.iter().zip(&got) {
            assert_eq!(w.to_bits(), g.to_bits());
        }
    }
}

/// The support scan reads the values of one instance once, in any order, and
/// stops as soon as every level is marked. A sort-then-search version has to read all
/// values before it can answer, so it cannot satisfy the early stop.
#[test]
fn instance_support_scan_stops_once_every_level_is_marked_and_needs_no_sorted_input() {
    let tol = 4.0 * LEVEL_TOL;
    let levels = [3.0, 2.0, 1.0];
    // Unsorted: the three levels are supported by the first three values.
    let mut values = vec![1.0, 3.0, 2.0];
    values.extend((0..1000).map(|k| 10.0 + f64::from(k)));
    let total = values.len();
    let mut hit = [true; 3];
    let mut pulled = 0usize;
    let counted = values.iter().map(|&v| {
        pulled += 1;
        v
    });
    let read = mark_levels_hit_by_values(&levels, tol, counted, &mut hit);
    assert_eq!(hit, [true; 3]);
    assert_eq!(read, 3, "stops at the value that completes the marking");
    assert_eq!(pulled, 3);
    assert!(pulled < total);

    // Order does not matter for the marks; an unsupported level stays unmarked and
    // then every value is read.
    let values = [
        0.5_f64.mul_add(tol, 2.0),
        100.0,
        (-0.5_f64).mul_add(tol, 3.0),
        50.0,
    ];
    let mut hit = [true; 3];
    let read = mark_levels_hit_by_values(&levels, tol, values, &mut hit);
    assert_eq!(read, values.len());
    assert_eq!(hit, [true, true, false]);
    let mut reversed = values;
    reversed.reverse();
    let mut hit_reversed = [false; 3];
    mark_levels_hit_by_values(&levels, tol, reversed, &mut hit_reversed);
    assert_eq!(hit, hit_reversed);
}

/// A stream over `values` that counts itself in `started` when it is created and every
/// value it hands out in `pulls`.
fn counted<'a>(
    values: Vec<f64>,
    pulls: &'a std::cell::Cell<usize>,
    started: &'a std::cell::Cell<usize>,
) -> impl Iterator<Item = f64> + 'a {
    started.set(started.get() + 1);
    values
        .into_iter()
        .inspect(move |_| pulls.set(pulls.get() + 1))
}

/// The composition the production filter runs (`filter_levels_by_value_streams`)
/// reads each instance's values once, unsorted, stops reading a stream once every level is
/// marked, and creates no stream after the first instance that leaves no level. A function
/// that collects or sorts each instance's values first reads all of them (case 1) and
/// creates every stream (case 2); the helper-only test above cannot see that.
#[test]
fn the_instance_support_filter_reads_each_instance_once_and_stops_early() {
    use std::cell::Cell;
    let tol = 0.1;
    let levels = vec![3.0, 2.0, 1.0];
    let run = |streams: Vec<Vec<f64>>| {
        let started = Cell::new(0);
        let pulls: Vec<Cell<usize>> = streams.iter().map(|_| Cell::new(0)).collect();
        let result = filter_levels_by_value_streams(
            levels.clone(),
            tol,
            streams
                .iter()
                .enumerate()
                .map(|(i, values)| counted(values.clone(), &pulls[i], &started)),
        );
        let pulled: Vec<usize> = pulls.iter().map(Cell::get).collect();
        (result, pulled, started.get())
    };

    // Case 1: unsorted streams whose first three values mark every level.
    let mut stream = vec![1.0, 3.0, 2.0];
    stream.extend(std::iter::repeat_n(50.0, 997));
    assert_eq!(stream.len(), 1000);
    let (result, pulled, started) = run(vec![stream.clone(), stream]);
    assert_eq!(result, levels);
    assert_eq!(pulled, [3, 3], "each stream stops at its third value");
    assert_eq!(started, 2);

    // Case 2: the first instance supports nothing, so the walk ends there.
    let (result, pulled, started) = run(vec![
        vec![50.0; 1000],
        vec![1.0, 2.0, 3.0],
        vec![1.0, 2.0, 3.0],
    ]);
    assert_eq!(result, levels, "the unfiltered levels come back");
    assert_eq!(pulled, [1000, 0, 0]);
    assert_eq!(started, 1, "streams 2 and 3 are never created");

    // Case 3: real filtering, values in reverse order, each stream read to its end.
    let (result, pulled, started) = run(vec![vec![1.0, 3.0], vec![2.0, 3.0]]);
    assert_eq!(result, vec![3.0]);
    assert_eq!(pulled, [2, 2]);
    assert_eq!(started, 2);
}
