//! The final incidence is the largest set of references at one feasible corner, within
//! a strict tolerance.

use std::{cell::Cell, collections::BTreeMap};

use super::*;
use crate::geometry::meet_solver::{MeetConstraint, MeetTierInput, work_probe::measure};

// The instance normals of a one-instance tier.
const X: &[DVec3] = &[DVec3::X];
const Y: &[DVec3] = &[DVec3::Y];
const Z: &[DVec3] = &[DVec3::Z];
const NEG_X: &[DVec3] = &[DVec3::NEG_X];
const NEG_Y: &[DVec3] = &[DVec3::NEG_Y];
const NEG_Z: &[DVec3] = &[DVec3::NEG_Z];

/// One anchored tier of a fixture: its exact instance normals and its mast.
type Row<'a> = (&'a [DVec3], f64);

/// An anchored tier without names.
fn anchored(angle_deg: f64, indices: Vec<f64>, mast: f64) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![],
        pick: None,
    }
}

/// The incident sets of the all-anchored rows when tier 0 names `refs`.
fn incidence_of(rows: &[Row<'_>], refs: &[usize]) -> Vec<Vec<usize>> {
    let tiers: Vec<MeetTierInput> = rows
        .iter()
        .map(|&(normals, mast)| {
            anchored(90.0, [0.0, 1.0, 2.0, 3.0][..normals.len()].to_vec(), mast)
        })
        .collect();
    let mut ctx = SolveContext::new(4, &tiers);
    assert_eq!(ctx.scale_norm.to_bits(), 1.0_f64.to_bits());
    for (slot, &(normals, _)) in ctx.normals.iter_mut().zip(rows) {
        *slot = normals.to_vec();
    }
    ctx.resolved_named[0] = refs.to_vec();
    let control = SolveControl::default();
    let result = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &control)
        .expect("not cancelled");
    ctx.final_named_incidence(&result, &control)
        .expect("not cancelled")
}

/// The set of tier 0; every other tier names nothing and must have none.
fn subject(rows: &[Row<'_>], refs: &[usize]) -> Vec<usize> {
    let mut all = incidence_of(rows, refs);
    assert_eq!(all.len(), rows.len());
    let first = all.remove(0);
    assert!(all.iter().all(Vec::is_empty), "{all:?}");
    first
}

/// The box under the table `y <= 1`, in the order table, `first`, back wall, `+Z`, `second`,
/// floor.
fn boxed(first: &'static [DVec3], second: &'static [DVec3]) -> Vec<Row<'static>> {
    vec![
        (Y, 1.0),
        (first, 1.0),
        (NEG_Z, 1.0),
        (Z, 1.0),
        (second, 1.0),
        (NEG_Y, 1.0),
    ]
}

/// Fails when the sets of different corners are joined (`[1, 3, 4]`), when a smaller
/// set found earlier is kept (`[1]`), or when a tie goes to the later corner.
#[test]
fn the_largest_set_of_one_corner_wins_and_ties_keep_the_first() {
    // Corners of the table in candidate order: (1,1,-1) has {1}, (1,1,1) has {1,3},
    // (-1,1,-1) has {4}, (-1,1,1) has {3,4}.
    assert_eq!(subject(&boxed(X, NEG_X), &[1, 3, 4]), [1, 3]);
    // The same box with the side walls exchanged: the first corner of size two is now the
    // one at x = -1.
    assert_eq!(subject(&boxed(NEG_X, X), &[1, 3, 4]), [1, 3]);
    // A full match.
    assert_eq!(subject(&boxed(X, NEG_X), &[1, 3]), [1, 3]);
}

/// Fails when a corner that another tier cuts off still counts.
#[test]
fn a_cut_off_corner_is_not_incident() {
    let diagonal = [DVec3::ONE.normalize()];
    let mut rows = boxed(X, NEG_X);
    assert_eq!(subject(&rows, &[1, 3, 4]), [1, 3]);
    // `x + y + z <= 2` removes the corner (1, 1, 1) and keeps the other three.
    rows.push((&diagonal, 2.0 / 3.0_f64.sqrt()));
    assert_eq!(subject(&rows, &[1, 3, 4]), [3, 4]);
}

/// A reference plane `x <= r` beside the wall `x <= 0`: its distance from the corners of
/// that wall is exactly `r`.
fn beside_a_wall(r: f64) -> Vec<usize> {
    let rows: [Row<'_>; 7] = [
        (Y, 1.0),
        (X, 0.0),
        (Z, 1.0),
        (X, r),
        (NEG_X, 1.0),
        (NEG_Z, 1.0),
        (NEG_Y, 1.0),
    ];
    subject(&rows, &[3])
}

/// Fails when a distance equal to the tolerance 1e-4 counts as incident.
#[test]
fn the_incidence_tolerance_is_strict() {
    assert_eq!(beside_a_wall(1e-4_f64.next_down()), [3]);
    assert_eq!(beside_a_wall(1e-4), [] as [usize; 0]);
    assert_eq!(beside_a_wall(1e-4_f64.next_up()), [] as [usize; 0]);
}

/// Fails when only the first instance of a reference is tested.
#[test]
fn a_reference_counts_through_any_of_its_instances() {
    let rows = |second: &'static [DVec3]| -> Vec<Row<'static>> {
        vec![(Y, 1.0), (second, 1.0), (Z, 1.0), (NEG_Z, 1.0), (X, 1.0)]
    };
    // `-Y` lies on no corner of the table; the `+X` instance does.
    assert_eq!(subject(&rows(&[DVec3::NEG_Y, DVec3::X]), &[1]), [1]);
    assert_eq!(
        subject(&rows(&[DVec3::NEG_Y, DVec3::NEG_Y]), &[1]),
        [] as [usize; 0]
    );
}

/// The girdle of 32 walls, the table and the culet, all anchored, table as the subject:
/// more than 256 candidates.
fn polled_scan(refs: &[usize]) -> (Vec<Vec<usize>>, usize, usize) {
    let tiers = vec![
        anchored(90.0, (0..32).map(f64::from).collect(), 1.0),
        anchored(0.0, vec![], 0.6),
        anchored(-0.0, vec![], 0.6),
    ];
    let mut ctx = SolveContext::new(32, &tiers);
    ctx.resolved_named[1] = refs.to_vec();
    let result = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &SolveControl::default())
        .expect("not cancelled");
    let planes = ctx.sweep_planes(&result.mast);
    let candidates = enumerate_candidate_vertices_cancellable(&planes, 6, None)
        .expect("not cancelled")
        .len();
    let polls = Cell::new(0);
    let count = || {
        polls.set(polls.get() + 1);
        false
    };
    let incident = ctx
        .final_named_incidence(&result, &SolveControl::with_stop(&count))
        .expect("never stopped");
    (incident, polls.get(), candidates)
}

/// Fails when the scan goes on after every reference was found (it would poll again at
/// each 256 candidates).
#[test]
fn the_scan_ends_at_the_full_set() {
    // 34 real planes: the enumeration polls once per first and once per middle plane.
    let enumeration = 34 * 35 / 2;
    let (full, polls, candidates) = polled_scan(&[0]);
    assert!(candidates > 256, "{candidates}");
    assert_eq!(full[1], [0]);
    assert_eq!(polls, enumeration + 1);
    // Table and culet never share a corner, so the whole list is scanned.
    let (partial, polls, candidates) = polled_scan(&[0, 2]);
    assert_eq!(partial[1], [0]);
    assert_eq!(polls, enumeration + candidates.div_ceil(256));
}

/// Fails when one of the guards is dropped (a filled list, or an enumeration) or
/// returns a list of another length.
#[test]
fn every_guard_returns_one_empty_list_per_tier_without_a_scan() {
    let tiers = vec![
        anchored(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0),
        anchored(0.0, vec![], 0.6),
        anchored(-0.0, vec![], 0.6),
    ];
    let mut ctx = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let solved = |ctx: &SolveContext<'_>| {
        ctx.run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &control)
            .expect("not cancelled")
    };
    let check = |ctx: &SolveContext<'_>, result: &PipelineResult, label: &str| {
        let (lists, work) = measure(|| {
            ctx.final_named_incidence(result, &control)
                .expect("not cancelled")
        });
        assert_eq!(lists.len(), 3, "{label}");
        (lists, work.rebuilt_triples)
    };
    let guarded = |ctx: &SolveContext<'_>, result: &PipelineResult, label: &str| {
        let (lists, triples) = check(ctx, result, label);
        assert!(lists.iter().all(Vec::is_empty), "{label}: {lists:?}");
        assert_eq!(triples, 0, "{label}");
    };

    let unnamed = solved(&ctx);
    guarded(&ctx, &unnamed, "no references");

    ctx.resolved_named[1] = vec![0];
    let (lists, triples) = check(&ctx, &solved(&ctx), "control");
    assert_eq!(lists[1], [0]);
    assert!(triples > 0);

    let mut result = solved(&ctx);
    result.invalid_anchor_scale = true;
    guarded(&ctx, &result, "invalid scale");
    let mut result = solved(&ctx);
    result.origin[2] = Origin::Unset;
    guarded(&ctx, &result, "unset tier");
    let mut result = solved(&ctx);
    result.anchors[2] = Some(f64::INFINITY);
    guarded(&ctx, &result, "unrepresentable mast");
}
