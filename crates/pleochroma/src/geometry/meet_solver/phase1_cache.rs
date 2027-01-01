//! [`solve`](super::solve)'s incremental candidate-vertex cache for phase 1's constructive pass.
//!
//! As tiers settle one at a time, the candidate-vertex set is updated incrementally instead of
//! re-enumerated from scratch. The soundness and ordering argument lives here, since only phase 1
//! can use the cache.

// ====================================================================
// Phase 1 incremental candidate-vertex cache
// ====================================================================
//
// Without this cache, each settle attempt would re-enumerate every triple of the
// settled planes (cubic in plane count). This is sound because a phase-1 tier's mast
// never changes once settled. The candidate set for "blanks + every settled tier's
// planes" therefore only grows: a candidate already feasible or single-violator stays
// that way and only needs checking against what is new. Phase 3 cannot reuse this,
// since its sweeps change every mast on each sweep.
//
// # Ordering
//
// A full enumeration scans plane triples in ascending lexicographic order
// of their `(tier, instance)` keys (blanks never appear in a triple). This
// cache reproduces that order: candidates are tagged with their key triple
// and kept sorted by it; a newly settled tier can have a lower tier index
// than tiers already cached (a named tier can settle out of file order), so
// each new triple's planes are sorted by key before solving
// ([`push_triple`]) and merged into the sorted list by key
// ([`merge_sorted`]).
//
// # Feasibility scan order is safe to append
//
// New candidates are classified against [`Phase1Cache::soa`], which is
// appended to in settle order rather than kept in tier order. That can only
// change *which* of several violating owners a scan meets first, never the
// Dead-vs-`Ok(owner)` outcome (`Dead` and single-owner `Ok` are both facts
// about the *set* of violated planes, not the scan order) -- so an
// append-ordered scan gives bit-identical results to a tier-ordered one.
//
// # Why dead stays dead
//
// A tier only ever adds planes (masts are fixed once settled), and adding
// planes only adds constraints, never removes them -- so a candidate
// already infeasible stays infeasible forever. Dead candidates are never
// stored, and a survivor only needs re-checking against what's new
// ([`revalidate`]), not the whole arrangement.

use super::{BLANK_HALF_EXTENT, EPS_FEAS, SolveControl, SolveError, candidates::lane_vertex};
use glam::DVec3;

/// One real plane with its canonical `(tier, instance)` identity, used only
/// by [`Phase1Cache`].
struct PlaneRec {
    n: DVec3,
    m: f64,
    owner: usize,
    instance: usize,
}

/// One phase-1 cached candidate vertex, tagged with the `(tier, instance)`
/// key triple of the three planes that formed it (see the module comment on
/// why this key, not just plane owners, keeps the cache in enumeration order).
pub(super) struct CachedCandidate {
    pub(super) v: DVec3,
    pub(super) violated: Option<usize>,
    key: [(usize, usize); 3],
}

/// Incremental candidate-vertex store for phase 1's constructive pass only.
/// See the module comment above for the soundness and ordering argument.
pub(super) struct Phase1Cache {
    /// Every currently-settled tier's real planes, plus the six bounding
    /// blanks, in the order each was added (settle order, *not* tier
    /// order -- safe for feasibility classification only, see above).
    soa: crate::simd::PlanesSoA64,
    /// Every currently-settled tier's real planes (settle order), mirroring
    /// `soa`'s real-plane entries -- kept separately (rather than read back
    /// out of `soa`) so triple generation has each plane's `(tier,
    /// instance)` key and un-scaled `DVec3` normal on hand.
    real_planes: Vec<PlaneRec>,
    /// Every surviving (feasible or single-tier-violator) candidate vertex
    /// of the current arrangement, in canonical `(tier, instance)`-triple
    /// order -- exactly the order a full `enumerate_candidate_vertices`
    /// call would produce.
    pub(super) candidates: Vec<CachedCandidate>,
}

impl Phase1Cache {
    #[cfg(test)]
    pub(super) fn candidate_bytes(&self) -> super::work_probe::ArenaBytes {
        super::work_probe::ArenaBytes::vec(&self.candidates)
            + super::work_probe::ArenaBytes::vec(&self.real_planes)
    }

    pub(super) fn new() -> Self {
        let mut soa = crate::simd::PlanesSoA64::with_capacity(6);
        for n in [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ] {
            soa.push(n, BLANK_HALF_EXTENT, crate::simd::BLANK_OWNER);
        }
        Self {
            soa,
            real_planes: Vec::new(),
            candidates: Vec::new(),
        }
    }

    /// Folds one newly settled tier's planes into the cache: revalidates
    /// existing survivors against only the new planes, enumerates only the
    /// new triples (those with at least one plane from `owner`), and merges
    /// the result into `candidates` at its canonical position -- equivalent
    /// to a full re-enumeration, minus the work already-settled tiers did.
    ///
    /// `control` is polled once per new plane in each of the three triple categories (the
    /// longest unit between polls is one `O(P^2)` scan). On a cancel this returns
    /// [`SolveError::Cancelled`] and leaves the cache half-updated, so the caller must
    /// drop it.
    pub(super) fn add_tier(
        &mut self,
        owner: usize,
        normals_j: &[DVec3],
        mast: f64,
        control: &SolveControl<'_>,
    ) -> Result<(), SolveError> {
        let new_planes: Vec<PlaneRec> = normals_j
            .iter()
            .enumerate()
            .map(|(instance, &n)| PlaneRec {
                n,
                m: mast,
                owner,
                instance,
            })
            .collect();

        revalidate(&mut self.candidates, &new_planes, owner);

        for p in &new_planes {
            self.soa
                .push(p.n, p.m, u32::try_from(owner).expect("tier index fits u32"));
        }

        // The three categories below (all-new, two-new-one-old, one-new-two-old)
        // partition every triple touching `new_planes` without overlap or
        // omission, adding exactly what a full re-enumeration would add.
        let mut new_candidates: Vec<CachedCandidate> = Vec::new();
        let mut batch = crate::simd::TripleBatch::default();
        let mut key_meta = [[(0usize, 0usize); 3]; crate::simd::TRIPLE_LANES];
        let k = new_planes.len();

        for ja in 0..k {
            if control.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            for jb in (ja + 1)..k {
                for jc in (jb + 1)..k {
                    push_triple(
                        &mut batch,
                        &mut key_meta,
                        &new_planes[ja],
                        &new_planes[jb],
                        &new_planes[jc],
                        &self.soa,
                        &mut new_candidates,
                    );
                }
            }
        }
        for ja in 0..k {
            if control.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            for jb in (ja + 1)..k {
                for o in &self.real_planes {
                    push_triple(
                        &mut batch,
                        &mut key_meta,
                        &new_planes[ja],
                        &new_planes[jb],
                        o,
                        &self.soa,
                        &mut new_candidates,
                    );
                }
            }
        }
        let old_len = self.real_planes.len();
        for new_plane in &new_planes {
            if control.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            for ia in 0..old_len {
                for ib in (ia + 1)..old_len {
                    push_triple(
                        &mut batch,
                        &mut key_meta,
                        new_plane,
                        &self.real_planes[ia],
                        &self.real_planes[ib],
                        &self.soa,
                        &mut new_candidates,
                    );
                }
            }
        }
        if batch.len > 0 {
            flush_keyed(&batch, &self.soa, &key_meta, &mut new_candidates);
        }

        new_candidates.sort_unstable_by_key(|cc| cc.key);
        self.candidates = merge_sorted(std::mem::take(&mut self.candidates), new_candidates);
        self.real_planes.extend(new_planes);
        #[cfg(test)]
        super::work_probe::constructive_arena(self.candidate_bytes());
        Ok(())
    }
}

/// Drops any cached candidate that `new_planes` (all owned by `owner`, a
/// tier that just settled) newly violates and that was already recorded as
/// violating some other tier -- and records `owner` as the sole violator of
/// any candidate that had none yet. Never produces `Dead` from this
/// single-owner scan (blank violations and multi-owner violations are the
/// only ways `classify_feasibility` returns `Dead`, and neither can occur
/// scanning one tier's planes in isolation), so the classification only
/// ever needs the two-way `None`/`Some(owner)` split.
fn revalidate(existing: &mut Vec<CachedCandidate>, new_planes: &[PlaneRec], owner: usize) {
    if new_planes.is_empty() {
        return;
    }
    let mut mini = crate::simd::PlanesSoA64::with_capacity(new_planes.len());
    for p in new_planes {
        mini.push(p.n, p.m, u32::try_from(owner).expect("tier index fits u32"));
    }
    existing.retain_mut(
        |cc| match crate::simd::classify_feasibility(&mini, cc.v, EPS_FEAS) {
            crate::simd::Feasibility::Dead => {
                debug_assert!(
                    false,
                    "single-owner mini-scan against one tier's planes cannot classify Dead"
                );
                false
            }
            crate::simd::Feasibility::Ok(None) => true,
            crate::simd::Feasibility::Ok(Some(_)) => match cc.violated {
                None => {
                    cc.violated = Some(owner);
                    true
                }
                Some(prior) => prior == owner,
            },
        },
    );
}

/// Sorts three planes by their canonical `(tier, instance)` key (matching
/// the `a < b < c` order a full plane-index scan would assign them) and
/// pushes the triple into `batch`, flushing a full batch through
/// [`flush_keyed`] exactly as a full candidate-vertex enumeration's loop
/// does.
fn push_triple(
    batch: &mut crate::simd::TripleBatch,
    key_meta: &mut [[(usize, usize); 3]; crate::simd::TRIPLE_LANES],
    p0: &PlaneRec,
    p1: &PlaneRec,
    p2: &PlaneRec,
    soa: &crate::simd::PlanesSoA64,
    out: &mut Vec<CachedCandidate>,
) {
    let mut trio = [p0, p1, p2];
    trio.sort_by_key(|p| (p.owner, p.instance));
    let [a, b, c] = trio;
    key_meta[batch.len] = [
        (a.owner, a.instance),
        (b.owner, b.instance),
        (c.owner, c.instance),
    ];
    if batch.push((a.n, a.m), (b.n, b.m), (c.n, c.m)) {
        flush_keyed(batch, soa, key_meta, out);
        *batch = crate::simd::TripleBatch::default();
    }
}

/// Like `flush_candidate_batch` in `candidates`, but for the incremental cache: the same
/// determinant, bounding-box and feasibility tests, checked against the full current
/// `soa` (so a new triple is checked against every settled tier). Each survivor is
/// tagged with its canonical key instead of its plane owners.
fn flush_keyed(
    batch: &crate::simd::TripleBatch,
    soa: &crate::simd::PlanesSoA64,
    key_meta: &[[(usize, usize); 3]; crate::simd::TRIPLE_LANES],
    out: &mut Vec<CachedCandidate>,
) {
    #[cfg(test)]
    super::work_probe::constructive_triples(batch.len);
    let sol = crate::simd::solve_triple_batch(batch);
    for (lane, key) in key_meta.iter().enumerate().take(batch.len) {
        let Ok(v) = lane_vertex(&sol, lane) else {
            continue;
        };
        match crate::simd::classify_feasibility(soa, v, EPS_FEAS) {
            crate::simd::Feasibility::Dead => {}
            crate::simd::Feasibility::Ok(violated) => {
                out.push(CachedCandidate {
                    v,
                    violated: violated.map(|o| o as usize),
                    key: *key,
                });
            }
        }
    }
}

/// Merges two candidate lists already sorted by `key` into one sorted list,
/// reproducing the order a full enumeration over their combined arrangement
/// would produce (see the module comment on ordering above). Plain
/// sorted-`Vec` merge -- no hashing, matching every other decision path in
/// this module.
fn merge_sorted(a: Vec<CachedCandidate>, b: Vec<CachedCandidate>) -> Vec<CachedCandidate> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    #[cfg(test)]
    {
        use super::work_probe::{ArenaBytes, constructive_arena};
        constructive_arena(ArenaBytes::vec(&a) + ArenaBytes::vec(&b) + ArenaBytes::vec(&out));
    }
    let mut a = a.into_iter();
    let mut b = b.into_iter();
    let mut next_a = a.next();
    let mut next_b = b.next();
    loop {
        match (next_a.take(), next_b.take()) {
            (Some(x), Some(y)) => {
                if x.key <= y.key {
                    next_b = Some(y);
                    out.push(x);
                    next_a = a.next();
                } else {
                    next_a = Some(x);
                    out.push(y);
                    next_b = b.next();
                }
            }
            (Some(x), None) => {
                out.push(x);
                out.extend(a);
                break;
            }
            (None, Some(y)) => {
                out.push(y);
                out.extend(b);
                break;
            }
            (None, None) => break,
        }
    }
    out
}

#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod insertion_tests;

#[cfg(test)]
mod tests {
    use super::{CachedCandidate, Phase1Cache};
    use crate::geometry::meet_solver::{
        MeetConstraint, MeetTierInput, SolveControl, SolveError,
        candidates::{
            CandidateVertex, SolvePlane, blank_planes, enumerate_candidate_vertices_cancellable,
        },
        try_tier_instance_normals,
    };
    use glam::DVec3;
    use std::cell::Cell;

    /// One synthetic tier: `count` facets spaced 12 index teeth apart on a
    /// 96-tooth wheel, starting at `first_index` (no indices for `count == 0`).
    fn tier(angle_deg: f64, first_index: f64, count: u32) -> MeetTierInput {
        MeetTierInput {
            angle_deg,
            indices: (0..count)
                .map(|k| f64::from(k).mul_add(12.0, first_index))
                .collect(),
            constraint: MeetConstraint::MeetExisting,
            names: Vec::new(),
            pick: None,
        }
    }

    /// Eight tiers of a closed, round-brilliant-like stone with a mast each.
    fn synthetic_schedule() -> Vec<(MeetTierInput, f64)> {
        vec![
            (tier(90.0, 0.0, 8), 1.0),
            (tier(0.0, 0.0, 0), 0.55),
            (tier(40.0, 6.0, 8), 0.96),
            (tier(25.0, 0.0, 8), 0.86),
            (tier(-41.0, 0.0, 8), 1.0),
            (tier(-38.0, 6.0, 8), 0.97),
            (tier(70.0, 6.0, 8), 0.99),
            (tier(-60.0, 6.0, 8), 0.98),
        ]
    }

    /// A full enumeration over the blanks plus every settled tier's planes in
    /// tier order -- the arrangement the cache claims to mirror.
    fn fresh_enumeration(
        normals: &[Vec<DVec3>],
        masts: &[f64],
        settled: &[bool],
    ) -> Vec<CandidateVertex> {
        let mut planes = blank_planes();
        let first_real = planes.len();
        for (owner, ((tier_normals, &m), &is_settled)) in
            normals.iter().zip(masts).zip(settled).enumerate()
        {
            if is_settled {
                planes.extend(tier_normals.iter().map(|&n| SolvePlane { n, m, owner }));
            }
        }
        enumerate_candidate_vertices_cancellable(&planes, first_real, None)
            .expect("no cancel flag was passed")
    }

    /// The `revalidate` scan runs one tier's planes under a single owner, which can never
    /// classify a point `Dead` (its `debug_assert!` relies on that).
    #[test]
    fn a_single_owner_scan_never_classifies_a_point_dead() {
        let schedule = synthetic_schedule();
        let tiers: Vec<MeetTierInput> = schedule.iter().map(|(t, _)| t.clone()).collect();
        let normals = try_tier_instance_normals(96, &tiers).expect("valid tier inputs");
        let mut soa = crate::simd::PlanesSoA64::with_capacity(normals[2].len());
        for &n in &normals[2] {
            soa.push(n, schedule[2].1, 7);
        }
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            // 53 high bits, mapped to (-2, 2).
            let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
            unit.mul_add(4.0, -2.0)
        };
        for _ in 0..2000 {
            let v = DVec3::new(next(), next(), next());
            let class = crate::simd::classify_feasibility(&soa, v, super::EPS_FEAS);
            assert!(
                !matches!(class, crate::simd::Feasibility::Dead),
                "point {v:?} classified Dead against one owner's planes"
            );
        }
    }

    fn vertex_bits(v: DVec3) -> [u64; 3] {
        [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
    }

    fn assert_same(step: usize, cached: &[CachedCandidate], fresh: &[CandidateVertex]) {
        assert_eq!(cached.len(), fresh.len(), "step {step}: candidate count");
        for (i, (c, f)) in cached.iter().zip(fresh).enumerate() {
            assert_eq!(
                vertex_bits(c.v),
                vertex_bits(f.v),
                "step {step}, candidate {i}: vertex bits"
            );
            assert_eq!(
                c.violated, f.violated,
                "step {step}, candidate {i}: violator"
            );
            assert_eq!(
                c.key.map(|(tier, _)| tier),
                f.owners,
                "step {step}, candidate {i}: defining tiers"
            );
        }
    }

    /// After every `add_tier` -- in tier order and in an order where later tiers
    /// settle before earlier ones -- the cache's candidates must equal a fresh
    /// enumeration of blanks plus the settled tiers: same vertices bit for bit,
    /// same violators, same order.
    #[test]
    fn cache_equals_a_fresh_enumeration_after_every_settle() {
        let schedule = synthetic_schedule();
        let tiers: Vec<MeetTierInput> = schedule.iter().map(|(t, _)| t.clone()).collect();
        let masts: Vec<f64> = schedule.iter().map(|&(_, m)| m).collect();
        let normals = try_tier_instance_normals(96, &tiers).expect("valid tier inputs");

        for order in [[0, 1, 2, 3, 4, 5, 6, 7], [0, 2, 1, 5, 4, 7, 3, 6]] {
            let mut cache = Phase1Cache::new();
            let mut settled = vec![false; tiers.len()];
            for (step, &tier_index) in order.iter().enumerate() {
                cache
                    .add_tier(
                        tier_index,
                        &normals[tier_index],
                        masts[tier_index],
                        &SolveControl::default(),
                    )
                    .expect("a default control never cancels");
                settled[tier_index] = true;
                let fresh = fresh_enumeration(&normals, &masts, &settled);
                assert_same(step, &cache.candidates, &fresh);
            }
            assert!(
                cache.candidates.iter().any(|c| c.violated.is_none()),
                "the closed synthetic stone must have feasible vertices"
            );
        }
    }

    /// A control built with `with_stop` is polled by `add_tier` and by the full
    /// enumeration, not only a cancel flag.
    #[test]
    fn a_stop_predicate_cancels_add_tier_and_the_enumeration() {
        let schedule = synthetic_schedule();
        let tiers: Vec<MeetTierInput> = schedule.iter().map(|(t, _)| t.clone()).collect();
        let masts: Vec<f64> = schedule.iter().map(|&(_, m)| m).collect();
        let normals = try_tier_instance_normals(96, &tiers).expect("valid tier inputs");
        let polls = Cell::new(0usize);
        let stop = || {
            polls.set(polls.get() + 1);
            true
        };
        let control = SolveControl::with_stop(&stop);

        let mut cache = Phase1Cache::new();
        let added = cache.add_tier(0, &normals[0], masts[0], &control);
        assert_eq!(added, Err(SolveError::Cancelled));
        assert!(polls.get() >= 1);

        let mut planes = blank_planes();
        let first_real = planes.len();
        for (owner, (ns, &m)) in normals.iter().zip(&masts).enumerate() {
            planes.extend(ns.iter().map(|&n| SolvePlane { n, m, owner }));
        }
        assert!(
            enumerate_candidate_vertices_cancellable(&planes, first_real, Some(&control)).is_none()
        );
    }
}
