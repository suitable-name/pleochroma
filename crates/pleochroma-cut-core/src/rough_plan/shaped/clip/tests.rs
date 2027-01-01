use super::*;
use crate::rough_plan::tests::{Lcg, random_designs};

/// Every feasible pair in (design, assignment) order, stably sorted by descending
/// bound: the list a size shortlist is a prefix of.
fn all_pairs(norms: &[Norm], dims: [f64; 3], min_width: f64) -> Vec<(f64, usize, usize)> {
    let mut all = Vec::new();
    for (design, norm) in norms.iter().enumerate() {
        for orient in 0..ASSIGNMENTS.len() {
            let value = stone_value(norm, orient, dims, min_width);
            if value > f64::NEG_INFINITY {
                all.push((value, design, orient));
            }
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all
}

#[test]
fn the_size_shortlist_is_the_prefix_of_the_stable_sort_of_all_pairs() {
    let mut rng = Lcg(5);
    let mut designs = random_designs(&mut rng, 10);
    // Repeated designs tie on every bound, across design indices.
    let repeats: Vec<_> = designs[..4].to_vec();
    designs.extend(repeats);
    let norms: Vec<Norm> = designs.iter().map(Norm::of).collect();
    for case in 0..40 {
        let dims = [
            rng.range(0.5, 8.0),
            rng.range(0.5, 8.0),
            rng.range(0.5, 8.0),
        ];
        let min_width = if case % 2 == 0 { 0.3 } else { 2.0 };
        let expected = all_pairs(&norms, dims, min_width);
        let mut slots = [Pair::EMPTY; CLIP_SHORTLIST_MAX];
        let len = best_pairs(&mut slots, &norms, dims, min_width);
        assert_eq!(len, expected.len().min(CLIP_SHORTLIST_MAX), "case {case}");
        for (slot, &(bound, design, orient)) in slots[..len].iter().zip(&expected) {
            assert_eq!(slot.bound.to_bits(), bound.to_bits(), "case {case}");
            assert_eq!(slot.design as usize, design, "case {case}");
            assert_eq!(usize::from(slot.orient), orient, "case {case}");
        }
    }
}

#[test]
fn a_partial_piece_tries_past_the_fifth_pair_only_while_nothing_has_fit() {
    // In a 4 mm cube (minimum width 1 mm): the slim design scales to 4 / 10 = 0.4 mm
    // and fails; the good design reaches 4 mm, i.e. 4^3 = 64; the small one has the
    // same shape with a thousandth of the volume factor: 0.064.
    let norms = [
        Norm {
            l: 10.0,
            h: 1.0,
            f: 1.0,
            factors: [1.0; 6],
        },
        Norm {
            l: 1.0,
            h: 1.0,
            f: 1.0,
            factors: [1.0; 6],
        },
        Norm {
            l: 1.0,
            h: 1.0,
            f: 0.001,
            factors: [1.0; 6],
        },
    ];
    let pair = |bound: f64, design: u32| Pair {
        bound,
        design,
        orient: 0,
    };
    let region = ClipRegion {
        min: [0.0; 3],
        max: [4.0; 3],
        planes: &[],
        violated: &[],
    };
    let mut solver = PartialSolver::new();
    let mut solve =
        |pairs: &[Pair]| solve_partial_piece(&region, &norms, 1.0, &mut solver, pairs, None);

    // Six failures come first: the search goes on to the seventh pair.
    let mut pairs: Vec<Pair> = (0..6).map(|i| pair(100.0 - f64::from(i), 0)).collect();
    pairs.push(pair(50.0, 1));
    let (value, design, orient) = solve(&pairs);
    assert!((value - 64.0).abs() < 1e-9, "value {value}");
    assert_eq!((design, orient), (1, 0));

    // A fit at once stops the search at the fifth pair: the good one at the sixth
    // place is never tried.
    let mut pairs = vec![pair(100.0, 2)];
    pairs.extend((0..4).map(|i| pair(99.0 - f64::from(i), 0)));
    pairs.push(pair(90.0, 1));
    let (value, design, _) = solve(&pairs);
    assert!((value - 0.064).abs() < 1e-9, "value {value}");
    assert_eq!(design, 2);

    // A pair whose bound is at most the best value found is never tried, and
    // neither is any after it.
    let (value, design, _) = solve(&[pair(100.0, 2), pair(0.01, 1)]);
    assert!((value - 0.064).abs() < 1e-9, "value {value}");
    assert_eq!(design, 2);

    // Nothing fits: no value.
    let (value, _, _) = solve(&[pair(100.0, 0)]);
    assert_eq!(value, f64::NEG_INFINITY);
    let (value, _, _) = solve(&[]);
    assert_eq!(value, f64::NEG_INFINITY);
}

/// A convex piece whose floor is the tableau scale keeps its stone in the table.
#[test]
fn a_convex_piece_at_the_tableau_scale_is_valued_like_the_layout_builder_fits_it() {
    let norm = Norm {
        l: 1.0,
        h: 1.0,
        f: 1.0,
        factors: [1.0; 6],
    };
    let extents = caliper_extents(&norm, 0);
    let mut rng = Lcg(21);
    let mut solver = PartialSolver::new();
    let mut checked = 0;
    for _ in 0..30 {
        let n = DVec3::new(
            rng.range(0.2, 1.0),
            rng.range(0.2, 1.0),
            rng.range(0.2, 1.0),
        )
        .normalize();
        let planes = [(n, rng.range(2.0, 6.0))];
        let region = ClipRegion {
            min: [0.0; 3],
            max: [4.0; 3],
            planes: &planes,
            violated: &[0],
        };
        let Some((k, _)) = solver.solve_with(&region, extents, None) else {
            continue;
        };
        // The minimum width is the tableau scale itself: the builder keeps this stone,
        // so the table must too.
        let pair = Pair {
            bound: 1.0e9,
            design: 0,
            orient: 0,
        };
        let (value, _, _) = solve_partial_piece(&region, &[norm], k, &mut solver, &[pair], None);
        assert!(
            value > f64::NEG_INFINITY,
            "k {k}: the table drops the piece"
        );
        assert!((value - norm.value_at(k, 0)).abs() <= 1e-6 * (1.0 + k));
        checked += 1;
    }
    assert!(checked > 10);
}

/// The job of one a-range ranks only the sizes of its own plane (G^2 of the G^3 sizes),
/// and what it holds for them is what the shortlist of the whole grid holds.
#[test]
fn the_shortlist_of_an_a_range_job_holds_only_its_own_plane_and_the_same_pairs() {
    let fx = crate::rough_plan::shaped::tests_dp::cylinder_fixture([4, 3, 5]);
    let cells = fx.grid.cells;
    let params = fx.params(0..cells[0], None);
    let norms: Vec<Norm> = fx.front.iter().map(Norm::of).collect();
    let full = SizeShortlist::build(&params, &norms, None);
    assert_eq!(full.counts.len(), cells[0] * cells[1] * cells[2]);
    for plane in 1..=cells[0] {
        let part = SizeShortlist::build(&params, &norms, Some(plane));
        assert_eq!(part.counts.len(), cells[1] * cells[2], "plane {plane}");
        assert_eq!(
            part.pairs.len(),
            cells[1] * cells[2] * CLIP_SHORTLIST_MAX,
            "plane {plane}"
        );
        for gy in 1..=cells[1] {
            for gz in 1..=cells[2] {
                let (own, all) = (
                    part.pairs_of([plane, gy, gz]),
                    full.pairs_of([plane, gy, gz]),
                );
                assert_eq!(own.len(), all.len(), "size {plane} {gy} {gz}");
                for (a, b) in own.iter().zip(all) {
                    assert_eq!(a.bound.to_bits(), b.bound.to_bits());
                    assert_eq!((a.design, a.orient), (b.design, b.orient));
                }
            }
        }
    }
}

/// A dual scale next to the floor is decided by the tableau solver, a clear one is not.
#[test]
fn a_dual_scale_next_to_the_floor_is_left_to_the_tableau_solver() {
    let floor = 3.0;
    // Just below the floor (inside the slack): the tableau scale at the floor decides, so the
    // piece keeps its stone like the layout builder keeps it.
    let below = floor * 0.5f64.mul_add(-MESH_SCREEN_SLACK, 1.0);
    let decided = near_floor_decided(below, floor, || Some((floor, [0.0; 3])));
    assert_eq!(decided.map(f64::to_bits), Some(floor.to_bits()));
    // The tableau solver finds no stone there: none is valued.
    assert_eq!(near_floor_decided(below, floor, || None), None);
    // Clear of the floor the dual scale stands and the tableau solver is not asked.
    let clear = floor * (1.0 + 1.0e-3);
    let kept = near_floor_decided(clear, floor, || panic!("the tableau solver is not needed"));
    assert_eq!(kept.map(f64::to_bits), Some(clear.to_bits()));
}

#[test]
fn the_poll_count_is_the_entries_over_the_poll_interval_rounded_up() {
    assert_eq!(grid_poll_events(0), 0);
    assert_eq!(grid_poll_events(1), 1);
    assert_eq!(grid_poll_events(GRID_POLL_PIECES), 1);
    assert_eq!(grid_poll_events(GRID_POLL_PIECES + 1), 2);
    assert_eq!(grid_poll_events(5 * GRID_POLL_PIECES), 5);
}
