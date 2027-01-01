//! Guard, feasibility and tail probes of the incremental cache's batch flush.

use super::{CachedCandidate, flush_keyed};
use crate::{
    geometry::meet_solver::candidates::test_support::{
        GUARD_SURVIVORS, RESIDUAL, bound_points, guard_probe, push_point, residual_bank,
        residual_batch, residual_survivors, tail_bank, tail_batch, tail_point,
    },
    simd::{PlanesSoA64, TRIPLE_LANES, TripleBatch},
};
use glam::DVec3;

/// Key of lane `lane`, distinct for every lane.
const fn key_of(lane: usize) -> [(usize, usize); 3] {
    [(lane, 0), (lane, 1), (lane, 2)]
}

fn flush(batch: &TripleBatch, bank: &PlanesSoA64) -> Vec<CachedCandidate> {
    let key_meta: [[(usize, usize); 3]; TRIPLE_LANES] = std::array::from_fn(key_of);
    let mut out = Vec::new();
    flush_keyed(batch, bank, &key_meta, &mut out);
    out
}

/// Fails when the incremental flush rejects a determinant of 1e-6,
/// keeps a smaller or NaN one, or swaps two lane keys.
#[test]
fn the_keyed_flush_keeps_only_the_accepted_determinant_lanes() {
    let out = flush(&guard_probe(), &PlanesSoA64::default());
    assert_eq!(out.len(), GUARD_SURVIVORS.len());
    for (vertex, (lane, point)) in out.iter().zip(GUARD_SURVIVORS) {
        assert_eq!(vertex.key, key_of(lane));
        assert_eq!(vertex.violated, None);
        assert!(
            (vertex.v - DVec3::from_array(point)).length() < 1e-12,
            "lane {lane}: {:?}",
            vertex.v
        );
    }
}

/// Fails when the incremental flush admits a coordinate beyond 65.
#[test]
fn the_keyed_flush_admits_65_and_rejects_the_next_float() {
    let points = bound_points();
    let mut kept = Vec::new();
    for chunk in points.chunks(TRIPLE_LANES) {
        let mut batch = TripleBatch::default();
        for &point in chunk {
            push_point(&mut batch, point);
        }
        kept.extend(flush(&batch, &PlanesSoA64::default()).iter().map(|c| c.v));
    }
    let inside: Vec<DVec3> = points.iter().copied().step_by(2).collect();
    assert_eq!(inside.len(), 6);
    assert_eq!(kept, inside);
}

/// Full and every partial keyed batch. Fails when a lane past the
/// length is drained, the order changes, or keys or violator move between lanes.
#[test]
fn every_keyed_tail_length_keeps_order_key_and_violator() {
    let bank = tail_bank();
    let mut cases = 0;
    for len in 1..=TRIPLE_LANES {
        for rejected in [None, Some(0), Some(len - 1)] {
            let out = flush(&tail_batch(len, rejected), &bank);
            let lanes: Vec<usize> = (0..len).filter(|&lane| rejected != Some(lane)).collect();
            assert_eq!(out.len(), lanes.len(), "len {len}, rejected {rejected:?}");
            for (vertex, &lane) in out.iter().zip(&lanes) {
                assert_eq!(vertex.key, key_of(lane));
                assert_eq!(vertex.v, tail_point(lane));
                assert_eq!(vertex.violated, (lane >= 3).then_some(99), "lane {lane}");
            }
            cases += 1;
        }
    }
    assert_eq!(cases, 24);
}

/// Fails when the incremental flush treats one owner's repeated
/// violation as dead, allows a blank violation or reuses a previous lane's mask.
#[test]
fn the_keyed_residual_boundary_decides_survival_by_owner() {
    let mut cases = 0;
    for rotation in [0, 8] {
        let bank = residual_bank(rotation);
        for (r, beyond) in [
            (RESIDUAL.next_down(), false),
            (RESIDUAL, false),
            (RESIDUAL.next_up(), true),
        ] {
            let got: Vec<_> = flush(&residual_batch(r), &bank)
                .iter()
                .map(|c| (c.key, c.violated))
                .collect();
            let want: Vec<_> = residual_survivors(beyond)
                .iter()
                .map(|&(lane, violated)| (key_of(lane), violated))
                .collect();
            assert_eq!(got, want, "rotation {rotation}, residual {r:e}");
            cases += 1;
        }
    }
    assert_eq!(cases, 6);
}
