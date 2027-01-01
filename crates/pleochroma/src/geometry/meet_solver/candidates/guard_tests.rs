//! Guard, feasibility and tail tests of the full enumeration's batch flush.
//!
//! The first group feeds private batches to the flush boundary; the last tests go through
//! the enumeration with valid plane lists.

use super::{
    test_support::{
        GUARD_SURVIVORS, OraclePlane, RESIDUAL, assert_vertex, bound_points, guard_probe, ladder,
        oracle_vertices, push_point, residual_bank, residual_batch, residual_survivors,
        solve_planes, tail_bank, tail_batch, tail_point,
    },
    *,
};
use crate::simd::{PlanesSoA64, TRIPLE_LANES, TripleBatch, TripleSolution};

/// Owner triple of lane `lane`, distinct for every lane.
const fn owners_of(lane: usize) -> [usize; 3] {
    [10 * lane, 10 * lane + 1, 10 * lane + 2]
}

fn flush(batch: &TripleBatch, bank: &PlanesSoA64) -> Vec<CandidateVertex> {
    let owner_meta: [[usize; 3]; TRIPLE_LANES] = std::array::from_fn(owners_of);
    let mut out = Vec::new();
    flush_candidate_batch(batch, bank, &owner_meta, &mut out);
    out
}

/// Fails when a determinant of exactly 1e-6 is
/// rejected, one below it is kept, a NaN triple passes, or lane identities are swapped.
#[test]
fn the_determinant_and_finiteness_guards_keep_only_their_accepted_lanes() {
    use LaneRejection::{Determinant, NotFinite};
    let batch = guard_probe();
    let solved = crate::simd::solve_triple_batch(&batch);
    let rejections: Vec<Option<LaneRejection>> = (0..batch.len)
        .map(|lane| lane_vertex(&solved, lane).err())
        .collect();
    assert_eq!(
        rejections,
        [
            None,
            Some(Determinant),
            None,
            Some(Determinant),
            Some(Determinant),
            Some(NotFinite),
            None,
            Some(Determinant),
        ]
    );
    let out = flush(&batch, &PlanesSoA64::default());
    assert_eq!(out.len(), GUARD_SURVIVORS.len());
    for (vertex, (lane, point)) in out.iter().zip(GUARD_SURVIVORS) {
        assert_eq!(vertex.owners, owners_of(lane));
        assert_eq!(vertex.violated, None);
        assert!(
            (vertex.v - DVec3::from_array(point)).length() < 1e-12,
            "lane {lane}: {:?}",
            vertex.v
        );
    }
}

/// A NaN determinant and a non-finite point overlap in the output, so
/// the reported branch shows each guard works alone. Fails when a guard is removed.
#[test]
fn each_guard_reports_its_own_branch() {
    let mut solved = TripleSolution {
        det: [1.0; TRIPLE_LANES],
        vx: [0.5; TRIPLE_LANES],
        vy: [0.5; TRIPLE_LANES],
        vz: [0.5; TRIPLE_LANES],
    };
    solved.det[0] = f64::NAN;
    solved.vx[1] = f64::NAN;
    solved.vy[2] = f64::INFINITY;
    solved.vz[3] = -65.0_f64.next_up();
    assert_eq!(lane_vertex(&solved, 0), Err(LaneRejection::Determinant));
    assert_eq!(lane_vertex(&solved, 1), Err(LaneRejection::NotFinite));
    assert_eq!(lane_vertex(&solved, 2), Err(LaneRejection::NotFinite));
    assert_eq!(lane_vertex(&solved, 3), Err(LaneRejection::OutOfBounds));
    assert_eq!(lane_vertex(&solved, 4), Ok(DVec3::splat(0.5)));
}

/// Fails when a finite coordinate beyond 65 is admitted or one at 65 is
/// rejected, on either sign of any axis. No half-space can reject these points.
#[test]
fn the_bounding_guard_admits_65_and_rejects_the_next_float() {
    let points = bound_points();
    assert_eq!(points.len(), 12);
    let mut kept = Vec::new();
    for chunk in points.chunks(TRIPLE_LANES) {
        let mut batch = TripleBatch::default();
        for &point in chunk {
            push_point(&mut batch, point);
        }
        kept.extend(flush(&batch, &PlanesSoA64::default()).iter().map(|c| c.v));
    }
    let inside: Vec<DVec3> = points.iter().copied().step_by(2).collect();
    assert_eq!(kept, inside);
}

/// Full and every partial batch. Fails when a lane
/// past the length is drained, the order changes, or identity or violator move.
#[test]
fn every_tail_length_keeps_ascending_order_identity_and_violator() {
    let bank = tail_bank();
    let mut cases = 0;
    for len in 1..=TRIPLE_LANES {
        for rejected in [None, Some(0), Some(len - 1)] {
            let out = flush(&tail_batch(len, rejected), &bank);
            let lanes: Vec<usize> = (0..len).filter(|&lane| rejected != Some(lane)).collect();
            assert_eq!(out.len(), lanes.len(), "len {len}, rejected {rejected:?}");
            for (vertex, &lane) in out.iter().zip(&lanes) {
                assert_eq!(vertex.owners, owners_of(lane));
                assert_eq!(vertex.v, tail_point(lane));
                assert_eq!(vertex.violated, (lane >= 3).then_some(99), "lane {lane}");
            }
            cases += 1;
        }
    }
    assert_eq!(cases, 24);
}

/// Valid plane lists whose triple count leaves every tail length and a
/// full last batch. Fails when the final partial batch is dropped.
#[test]
fn full_and_tail_batches_reach_the_enumeration_output() {
    let mut tails = Vec::new();
    for count in [3_u32, 4, 5, 6, 7, 8, 11, 13, 15] {
        let planes: Vec<OraclePlane> = ladder(count);
        let triples = usize::try_from(count * (count - 1) * (count - 2) / 6).expect("small");
        tails.push(triples % TRIPLE_LANES);
        let want = oracle_vertices(&planes);
        assert!(
            want.iter().any(|vertex| vertex.ordinal == triples - 1),
            "{count} planes: the last triple must form a vertex"
        );
        let got = enumerate_candidate_vertices_cancellable(&solve_planes(&planes), 6, None)
            .expect("no control");
        assert_eq!(got.len(), want.len(), "{count} planes");
        for (vertex, expected) in got.iter().zip(&want) {
            assert_vertex("ladder", vertex.v, vertex.violated, expected);
            assert_eq!(vertex.owners, expected.key.map(|(owner, _)| owner));
        }
    }
    tails.sort_unstable();
    tails.dedup();
    assert_eq!(tails, [0, 1, 2, 3, 4, 5, 6, 7]);
}

/// Fails when repeated planes of one owner count as
/// two violators, a blank violation is allowed, the limit is not exclusive, or the clean
/// lane inherits an earlier lane's mask.
#[test]
fn the_residual_boundary_decides_survival_by_owner() {
    let mut cases = 0;
    for rotation in [0, 8] {
        let bank = residual_bank(rotation);
        for (r, beyond) in [
            (RESIDUAL.next_down(), false),
            (RESIDUAL, false),
            (RESIDUAL.next_up(), true),
        ] {
            let out = flush(&residual_batch(r), &bank);
            let got: Vec<([usize; 3], Option<usize>)> =
                out.iter().map(|c| (c.owners, c.violated)).collect();
            let want: Vec<([usize; 3], Option<usize>)> = residual_survivors(beyond)
                .iter()
                .map(|&(lane, violated)| (owners_of(lane), violated))
                .collect();
            assert_eq!(got, want, "rotation {rotation}, residual {r:e}");
            // A second batch of one clean lane starts from no violation.
            let mut clean = TripleBatch::default();
            push_point(&mut clean, DVec3::splat(-1.0));
            let again = flush(&clean, &bank);
            assert_eq!(again.len(), 1);
            assert_eq!(again[0].violated, None);
            cases += 1;
        }
    }
    assert_eq!(cases, 6);
}

/// `x <= offset`, `y <= 0` or `z <= 0` for one owner.
const fn axis_plane(owner: usize, normal: DVec3, offset: f64) -> SolvePlane {
    SolvePlane {
        n: normal,
        m: offset,
        owner,
    }
}

/// The violators of the vertices formed by the planes of `owners`, empty when dead.
fn verdict(out: &[CandidateVertex], owners: [usize; 3]) -> Vec<Option<usize>> {
    out.iter()
        .filter(|c| c.owners == owners)
        .map(|c| c.violated)
        .collect()
}

/// The same limit through the enumeration. The corner `(r, 0, 0)` lies
/// `r` beyond `x <= 0`. Fails when owner 0's second plane kills it or owner 4's does not.
#[test]
fn the_enumeration_keeps_one_owner_twice_and_drops_a_second_owner() {
    for (r, beyond) in [(RESIDUAL, false), (RESIDUAL.next_up(), true)] {
        let mut planes = blank_planes();
        planes.extend([
            axis_plane(0, DVec3::X, 0.0),
            axis_plane(3, DVec3::X, r),
            axis_plane(1, DVec3::Y, 0.0),
            axis_plane(2, DVec3::Z, 0.0),
            axis_plane(0, DVec3::X, 0.0),
        ]);
        let out = enumerate_candidate_vertices_cancellable(&planes, 6, None).expect("no control");
        let expected = if beyond { Some(0) } else { None };
        assert_eq!(verdict(&out, [3, 1, 2]), [expected], "residual {r:e}");
        assert_eq!(verdict(&out, [0, 1, 2]), [None], "the clean corner");

        planes.push(axis_plane(4, DVec3::X, 0.0));
        let out = enumerate_candidate_vertices_cancellable(&planes, 6, None).expect("no control");
        let expected: &[Option<usize>] = if beyond { &[] } else { &[None] };
        assert_eq!(verdict(&out, [3, 1, 2]), expected, "residual {r:e}");
        assert_eq!(verdict(&out, [0, 1, 2]), [None], "the clean corner");
    }
}
