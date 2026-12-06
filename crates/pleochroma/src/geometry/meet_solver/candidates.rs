//! The deterministic candidate-vertex primitive: facet-plane normal
//! construction, the bounding blank, and enumerating every well-conditioned
//! plane triple into feasible candidate vertices, plus grouping their `n . v`
//! values into "levels". Everything here is plain nested loops over a fixed
//! plane order (no hashing, no convex-hull library) -- the property the whole
//! solver's determinism rests on -- and is batched through `crate::simd` for
//! speed without changing that order (see [`enumerate_candidate_vertices_cancellable`]'s
//! doc comment).
//!
//! Deliberately not done: caching triple inverses or candidate evaluations across
//! phase-3 sweeps, and threading the enumeration. The feasibility scan dominates a
//! sweep, and nearly every tier moves on each sweep, so caches cost more than they
//! save. Parallelism across independent designs is more likely to pay than per-triple
//! fan-out.

use super::{
    BLANK_HALF_EXTENT, EPS_FEAS, LEVEL_TOL, MIN_TRIPLE_DET, MeetTierInput, SolveControl,
    blocks::tier_sides,
};
use glam::DVec3;

/// One plane of the working arrangement.
#[derive(Clone, Copy)]
pub(super) struct SolvePlane {
    pub(super) n: DVec3,
    pub(super) m: f64,
    /// Owning tier index, or `usize::MAX` for a bounding-blank plane.
    pub(super) owner: usize,
}

/// One candidate vertex of the working arrangement: position, the single tier whose
/// planes it violates (`None` = feasible against everything), and the owners of the
/// three planes that formed it.
pub(super) struct CandidateVertex {
    pub(super) v: DVec3,
    pub(super) violated: Option<usize>,
    pub(super) owners: [usize; 3],
}

/// Unit facet-plane normals for one tier's index instances, in `f64`. Azimuths follow
/// [`super::super::cuts::StandardGemCuts::from_asc_schedule`]
/// (`phi = 2*pi*index/gear_teeth_abs`) without its reference-angle offset, which rotates
/// every tier alike and leaves masts unchanged. Crown normals tilt toward `+y`, pavilion
/// toward `-y`.
pub(super) fn tier_normals(
    gear_teeth_abs: u32,
    angle_deg: f64,
    indices: &[f64],
    is_crown: bool,
) -> Vec<DVec3> {
    let theta = angle_deg.abs().to_radians();
    let (sin_t, cos_t) = (theta.sin(), theta.cos());
    let y = if is_crown { cos_t } else { -cos_t };
    let gear = f64::from(gear_teeth_abs.max(1));

    if indices.is_empty() {
        return vec![DVec3::new(0.0, y, sin_t)];
    }
    indices
        .iter()
        .map(|&idx| {
            let phi = 2.0 * std::f64::consts::PI * idx / gear;
            DVec3::new(sin_t * phi.cos(), y, sin_t * phi.sin())
        })
        .collect()
}

/// Every tier's per-instance unit facet-plane normals.
///
/// Exactly the construction [`solve_meet_points`](super::solve_meet_points) uses
/// internally (same gear/azimuth/crown conventions, same sign-of-zero side
/// rule), made public so external measurement code (e.g.
/// [`super::super::stone_metrics`]) can rebuild the same plane arrangement from
/// any mast vector, real or solved.
#[must_use]
pub fn tier_instance_normals(gear_teeth_abs: u32, tiers: &[MeetTierInput]) -> Vec<Vec<DVec3>> {
    let sides = tier_sides(tiers);
    tiers
        .iter()
        .zip(&sides)
        .map(|(t, &crown)| tier_normals(gear_teeth_abs, t.angle_deg, &t.indices, crown))
        .collect()
}

/// The six bounding-blank planes.
pub(super) fn blank_planes() -> Vec<SolvePlane> {
    [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .into_iter()
    .map(|n| SolvePlane {
        n,
        m: BLANK_HALF_EXTENT,
        owner: usize::MAX,
    })
    .collect()
}

/// Drains one full (or final partial) [`crate::simd::TripleBatch`] solve into
/// `out`, in ascending lane order -- the same order the flushed triples were
/// pushed in. Shared by [`enumerate_candidate_vertices_cancellable`]'s batching loop.
fn flush_candidate_batch(
    batch: &crate::simd::TripleBatch,
    soa: &crate::simd::PlanesSoA64,
    owner_meta: &[[usize; 3]; crate::simd::TRIPLE_LANES],
    out: &mut Vec<CandidateVertex>,
) {
    let sol = crate::simd::solve_triple_batch(batch);
    for (lane, owners) in owner_meta.iter().enumerate().take(batch.len) {
        // `is_nan() || .. < MIN_TRIPLE_DET` rather than a plain `.. < MIN_TRIPLE_DET`:
        // a NaN determinant (a non-finite mast or index) fails the plain `<`
        // comparison and would otherwise fall through to a NaN-tainted vertex.
        let det_abs = sol.det[lane].abs();
        if det_abs.is_nan() || det_abs < MIN_TRIPLE_DET {
            continue;
        }
        let v = DVec3::new(sol.vx[lane], sol.vy[lane], sol.vz[lane]);
        if !v.is_finite() {
            continue;
        }
        if v.x.abs() > BLANK_HALF_EXTENT + 1.0
            || v.y.abs() > BLANK_HALF_EXTENT + 1.0
            || v.z.abs() > BLANK_HALF_EXTENT + 1.0
        {
            continue;
        }
        match crate::simd::classify_feasibility(soa, v, EPS_FEAS) {
            crate::simd::Feasibility::Dead => {}
            crate::simd::Feasibility::Ok(violated) => {
                out.push(CandidateVertex {
                    v,
                    violated: violated.map(|o| o as usize),
                    owners: *owners,
                });
            }
        }
    }
}

/// Enumerates every candidate meet vertex of the arrangement: all triples of real
/// planes with `|det| >=` [`MIN_TRIPLE_DET`], solved in `f64`, kept when the point
/// violates the half-spaces of at most one tier (and never the bounding blank).
/// Plain nested loops over a fixed plane order, with no hashing, so the output order
/// is deterministic.
///
/// Batched through `crate::simd`: the plane arena (`PlanesSoA64`) is built once, and
/// each triple is solved by `solve_triple_batch` via [`flush_candidate_batch`]. Each
/// lane is bit-identical to the `glam` `DMat3` solve (see the determinism contract in
/// `src/simd/mod.rs`). Lanes drain in ascending order, so the result matches an
/// unbatched scalar solve.
///
/// `control` is polled ([`super::SolveControl::is_cancelled`], so a cancel flag and a stop
/// predicate alike) once per outer `a` iteration and once per middle `b` iteration, so the
/// longest uninterrupted work is one `O(P)` inner `c` loop. Checking only per `a` would
/// leave a whole `O(P^2)` chunk unobserved. On a cancel this returns `None` and discards
/// the partial scan. `control` is `None` for callers without a [`super::SolveControl`];
/// that costs one `Option::is_some` check per iteration.
pub(super) fn enumerate_candidate_vertices_cancellable(
    planes: &[SolvePlane],
    first_real: usize,
    control: Option<&SolveControl<'_>>,
) -> Option<Vec<CandidateVertex>> {
    let mut soa = crate::simd::PlanesSoA64::with_capacity(planes.len());
    for q in planes {
        let owner = if q.owner == usize::MAX {
            crate::simd::BLANK_OWNER
        } else {
            u32::try_from(q.owner).expect("plane owner index fits u32")
        };
        soa.push(q.n, q.m, owner);
    }

    let p = planes.len();
    let mut out = Vec::new();
    let mut batch = crate::simd::TripleBatch::default();
    let mut owner_meta = [[0usize; 3]; crate::simd::TRIPLE_LANES];
    for a in first_real..p {
        if control.is_some_and(SolveControl::is_cancelled) {
            return None;
        }
        for b in (a + 1)..p {
            // Also checked once per middle-loop `b` iteration, not just once
            // per outer `a`: the `a = first_real` chunk alone is `O(P^2)`
            // (every other plane, twice), and measurement on the real
            // 103-tier fixture (see the module docs) showed that single
            // chunk's own worst-case latency could still exceed a caller's
            // cancel budget in an unoptimized build. Checking per `b` bounds
            // the uninterrupted unit of work to one `O(P)` inner `c` loop.
            if control.is_some_and(SolveControl::is_cancelled) {
                return None;
            }
            for c in (b + 1)..p {
                let (pa, pb, pc) = (planes[a], planes[b], planes[c]);
                owner_meta[batch.len] = [pa.owner, pb.owner, pc.owner];
                if batch.push((pa.n, pa.m), (pb.n, pb.m), (pc.n, pc.m)) {
                    flush_candidate_batch(&batch, &soa, &owner_meta, &mut out);
                    batch = crate::simd::TripleBatch::default();
                }
            }
        }
    }
    if batch.len > 0 {
        flush_candidate_batch(&batch, &soa, &owner_meta, &mut out);
    }
    Some(out)
}

/// Sorts `vals` ascending in [`f64::total_cmp`] order, the same bits that
/// `vals.sort_by(f64::total_cmp)` gives. An unstable sort suffices, because a total
/// order on bit patterns leaves equal elements indistinguishable.
pub(super) fn sort_total_order(vals: &mut [f64]) {
    vals.sort_unstable_by(f64::total_cmp);
}

/// Groups candidate `n . v` values into distinct "levels" (descending; values within
/// [`LEVEL_TOL`] of a level's head belong to it).
///
/// Callers pass only positive finite values (they filter `> 1e-9` first). For those,
/// descending `partial_cmp` order and reversed [`f64::total_cmp`] order coincide, so
/// [`sort_total_order`] gives the same output.
#[cfg(test)]
pub(super) fn group_levels(mut vals: Vec<f64>) -> Vec<f64> {
    group_levels_in(&mut vals)
}

/// `group_levels` on values the caller keeps: `vals` is sorted in place, so a caller that
/// groups many times can refill one buffer instead of handing over a new vector each time.
/// The levels are those of `group_levels` on the same values, bit for bit: a sort in a
/// total order has one result, whatever order the values came in.
pub(super) fn group_levels_in(vals: &mut [f64]) -> Vec<f64> {
    sort_total_order(vals);
    let mut levels: Vec<f64> = Vec::new();
    for &v in vals.iter().rev() {
        match levels.last() {
            Some(&head) if (head - v).abs() <= LEVEL_TOL => {}
            _ => levels.push(v),
        }
    }
    levels
}

/// Keeps only the levels realizable for *every* index instance of the tier. A level
/// (derived from instance 0) survives if each other instance also has a candidate value
/// within tolerance of it. This prunes levels that would place the tier's symmetric
/// copies off any meet vertex. Falls back to the unfiltered list when the filter would
/// empty it.
///
/// `levels` must be descending, as `group_levels_in` returns them. For each other instance
/// the values `n_j . v` are scanned once, unsorted: the levels a value supports form one
/// contiguous run of `levels` (found by two binary searches) and are marked. The test per
/// level is `head - tol <= val <= head + tol` in [`f64::total_cmp`] order, so non-finite
/// values stay consistent with it on every input.
pub(super) fn filter_levels_by_instance_support(
    levels: Vec<f64>,
    normals_i: &[DVec3],
    usable: &[&CandidateVertex],
) -> Vec<f64> {
    if normals_i.len() < 2 || levels.is_empty() {
        return levels;
    }
    let tol = 4.0 * LEVEL_TOL;
    let mut supported = vec![true; levels.len()];
    let mut hit = vec![false; levels.len()];
    for &nj in &normals_i[1..] {
        hit.fill(false);
        let mut marked = 0usize;
        'values: for c in usable {
            let val = nj.dot(c.v);
            // Levels whose lower bound is above `val` come first, then those whose upper
            // bound is still at or above it; the run between the two partitions is hit.
            let first = levels.partition_point(|&head| (head - tol).total_cmp(&val).is_gt());
            let end = levels.partition_point(|&head| (head + tol).total_cmp(&val).is_ge());
            for flag in hit.iter_mut().take(end).skip(first) {
                if !*flag {
                    *flag = true;
                    marked += 1;
                    if marked == levels.len() {
                        break 'values;
                    }
                }
            }
        }
        let mut any_left = false;
        for (keep, &was_hit) in supported.iter_mut().zip(&hit) {
            *keep &= was_hit;
            any_left |= *keep;
        }
        if !any_left {
            return levels;
        }
    }
    levels
        .iter()
        .zip(&supported)
        .filter(|&(_, &keep)| keep)
        .map(|(&head, _)| head)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small deterministic LCG (no external RNG dependency), matching the
    /// convention `simd`'s own tests use.
    fn lcg(state: &mut u64) -> f64 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (((*state >> 33) as f64) / f64::from(u32::MAX)).mul_add(2.0, -1.0)
    }

    /// A realistic-shaped multi-tier normal set (crown, pavilion and girdle
    /// tiers at varied angles/azimuth counts), matching the plane arrangement
    /// `SolveContext` builds from a real schedule.
    fn sample_normals() -> Vec<Vec<DVec3>> {
        vec![
            tier_normals(96, 90.0, &[0.0, 24.0, 48.0, 72.0], true), // girdle
            tier_normals(96, 41.0, &[12.0, 36.0, 60.0, 84.0], true),
            tier_normals(96, 25.0, &[16.0, 32.0, 48.0, 64.0, 80.0], true),
            tier_normals(96, 0.0, &[], true), // table
            tier_normals(96, -41.0, &[12.0, 36.0, 60.0, 84.0], false),
            tier_normals(96, -30.0, &[4.0, 20.0, 44.0, 68.0, 92.0], false),
            tier_normals(96, -90.0, &[], false), // culet
        ]
    }

    /// The full working arrangement (blanks first, then every tier's planes in
    /// tier/instance order) at the given masts -- exactly how phase 3 builds it.
    fn arrangement(normals: &[Vec<DVec3>], mast: &[f64]) -> Vec<SolvePlane> {
        let mut planes = blank_planes();
        for (i, ns) in normals.iter().enumerate() {
            for &nv in ns {
                planes.push(SolvePlane {
                    n: nv,
                    m: mast[i],
                    owner: i,
                });
            }
        }
        planes
    }

    /// Reference linear-scan implementation, kept only to prove the
    /// binary-search version above returns an identical result set.
    fn filter_levels_by_instance_support_linear(
        levels: &[f64],
        normals_i: &[DVec3],
        usable: &[&CandidateVertex],
    ) -> Vec<f64> {
        if normals_i.len() < 2 || levels.is_empty() {
            return levels.to_vec();
        }
        let supported: Vec<f64> = levels
            .iter()
            .copied()
            .filter(|&head| {
                normals_i[1..].iter().all(|&nj| {
                    usable
                        .iter()
                        .any(|c| (nj.dot(c.v) - head).abs() <= 4.0 * LEVEL_TOL)
                })
            })
            .collect();
        if supported.is_empty() {
            levels.to_vec()
        } else {
            supported
        }
    }

    /// `sort_total_order` must produce exactly the sequence `sort_by(f64::total_cmp)`
    /// does, including negative values, `-0.0`/`+0.0`, duplicates, and several lengths.
    #[test]
    fn sort_total_order_matches_std_total_cmp_sort() {
        let mut state = 7u64;
        for &len in &[0usize, 1, 2, 255, 256, 257, 1000, 20_000, 90_000] {
            let mut vals: Vec<f64> = (0..len)
                .map(|k| match k % 7 {
                    0 => lcg(&mut state) * 1e-9,
                    1 => -lcg(&mut state).abs(),
                    2 => 0.0,
                    3 => -0.0,
                    4 => lcg(&mut state) * 300.0,
                    5 => (lcg(&mut state) * 3.0).mul_add(
                        LEVEL_TOL,
                        (lcg(&mut state).abs() * 40.0).floor().mul_add(0.05, 0.1),
                    ),
                    _ => lcg(&mut state).abs() + 0.5,
                })
                .collect();
            let mut want = vals.clone();
            want.sort_by(f64::total_cmp);
            sort_total_order(&mut vals);
            assert_eq!(want.len(), vals.len());
            for (w, g) in want.iter().zip(&vals) {
                assert_eq!(w.to_bits(), g.to_bits(), "len {len}");
            }
        }
    }

    /// `group_levels` must be byte-identical to the comparison-sort version it
    /// replaced, on positive values with many near-duplicates (real level structure).
    #[test]
    fn group_levels_matches_comparison_sort_reference() {
        let mut state = 3u64;
        for _ in 0..20 {
            let vals: Vec<f64> = (0..5000)
                .map(|_| {
                    let base = (lcg(&mut state).abs() * 40.0).floor().mul_add(0.05, 0.1);
                    (lcg(&mut state) * 3.0).mul_add(LEVEL_TOL, base)
                })
                .collect();
            let mut sorted = vals.clone();
            sorted.sort_by(|x, y| y.partial_cmp(x).unwrap_or(std::cmp::Ordering::Equal));
            let mut want: Vec<f64> = Vec::new();
            for v in sorted {
                match want.last() {
                    Some(&head) if (head - v).abs() <= LEVEL_TOL => {}
                    _ => want.push(v),
                }
            }
            let got = group_levels(vals);
            assert_eq!(want.len(), got.len());
            for (w, g) in want.iter().zip(&got) {
                assert_eq!(w.to_bits(), g.to_bits());
            }
        }
    }

    /// Phase 3 refills one buffer for every tier visit. `group_levels_in` on a buffer that is
    /// cleared and refilled must give the levels of `group_levels` on a fresh vector, bit for
    /// bit, whatever the buffer held before and however long it was.
    #[test]
    fn group_levels_in_a_refilled_buffer_matches_a_fresh_vector() {
        let mut state = 11u64;
        let mut buffer: Vec<f64> = Vec::new();
        for len in [5000_usize, 37, 0, 1200, 1, 5000] {
            let vals: Vec<f64> = (0..len)
                .map(|_| {
                    let base = (lcg(&mut state).abs() * 40.0).floor().mul_add(0.05, 0.1);
                    (lcg(&mut state) * 3.0).mul_add(LEVEL_TOL, base)
                })
                .collect();
            buffer.clear();
            buffer.extend(vals.iter().copied());
            let got = group_levels_in(&mut buffer);
            let want = group_levels(vals);
            assert_eq!(got.len(), want.len(), "{len} values");
            for (one, other) in got.iter().zip(&want) {
                assert_eq!(one.to_bits(), other.to_bits(), "{len} values");
            }
        }
    }

    /// The binary-search `filter_levels_by_instance_support` must return
    /// exactly the same levels, in the same order, as the linear-scan
    /// reference above, on seeded synthetic levels/candidates.
    #[test]
    fn filter_levels_by_instance_support_matches_linear_reference() {
        let mut state = 99u64;
        for _case in 0..200 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "abs() of the LCG output times 4 is a small non-negative float; truncation to a bucket count is intended"
            )]
            let n_normals = 1 + (lcg(&mut state).abs() * 4.0) as usize; // 1..=4
            let normals_i: Vec<DVec3> = (0..n_normals)
                .map(|_| DVec3::new(lcg(&mut state), lcg(&mut state), lcg(&mut state)).normalize())
                .collect();
            let owned_verts: Vec<CandidateVertex> = (0..20)
                .map(|_| CandidateVertex {
                    v: DVec3::new(lcg(&mut state), lcg(&mut state), lcg(&mut state)) * 2.0,
                    violated: None,
                    owners: [0, 1, 2],
                })
                .collect();
            let usable: Vec<&CandidateVertex> = owned_verts.iter().collect();
            let levels: Vec<f64> = {
                let mut v: Vec<f64> = (0..8).map(|_| lcg(&mut state) * 2.0).collect();
                v.sort_by(|x, y| y.partial_cmp(x).unwrap());
                v
            };

            let want = filter_levels_by_instance_support_linear(&levels, &normals_i, &usable);
            let got = filter_levels_by_instance_support(levels, &normals_i, &usable);
            assert_eq!(want, got);
        }
    }

    /// Sort-and-binary-search reference with the same `total_cmp` predicate, for the
    /// unsorted-scan version above.
    fn filter_levels_by_instance_support_sorted(
        levels: &[f64],
        normals_i: &[DVec3],
        usable: &[&CandidateVertex],
    ) -> Vec<f64> {
        if normals_i.len() < 2 || levels.is_empty() {
            return levels.to_vec();
        }
        let tol = 4.0 * LEVEL_TOL;
        let sorted_per_instance: Vec<Vec<f64>> = normals_i[1..]
            .iter()
            .map(|&nj| {
                let mut vals: Vec<f64> = usable.iter().map(|c| nj.dot(c.v)).collect();
                sort_total_order(&mut vals);
                vals
            })
            .collect();
        let supported: Vec<f64> = levels
            .iter()
            .copied()
            .filter(|&head| {
                sorted_per_instance.iter().all(|vals| {
                    let lower = head - tol;
                    let idx = vals.partition_point(|v| v.total_cmp(&lower).is_lt());
                    idx < vals.len() && vals[idx].total_cmp(&(head + tol)).is_le()
                })
            })
            .collect();
        if supported.is_empty() {
            levels.to_vec()
        } else {
            supported
        }
    }

    /// The unsorted scan returns the sorted version's levels bit for bit, including
    /// non-finite and signed-zero values, and levels placed exactly on the tolerance edge.
    #[test]
    fn filter_levels_by_instance_support_matches_sorted_reference_with_non_finite_values() {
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
            let want = filter_levels_by_instance_support_sorted(&levels, &normals_i, &usable);
            let got = filter_levels_by_instance_support(levels, &normals_i, &usable);
            assert_eq!(want.len(), got.len());
            for (w, g) in want.iter().zip(&got) {
                assert_eq!(w.to_bits(), g.to_bits());
            }
        }
    }

    /// Same equivalence check, on candidates actually produced by a real
    /// arrangement (rather than synthetic random vertices).
    #[test]
    fn filter_levels_by_instance_support_matches_linear_reference_on_real_arrangement() {
        let normals = sample_normals();
        let mast: Vec<f64> = normals.iter().map(|_| 1.0).collect();
        let cands =
            enumerate_candidate_vertices_cancellable(&arrangement(&normals, &mast), 6, None)
                .expect("no cancel token: never cancels");
        for (i, normals_i) in normals.iter().enumerate() {
            let usable: Vec<&CandidateVertex> = cands
                .iter()
                .filter(|c| {
                    !c.owners.contains(&i) && (c.violated.is_none() || c.violated == Some(i))
                })
                .collect();
            let n0 = normals_i[0];
            let levels = group_levels(
                usable
                    .iter()
                    .map(|c| n0.dot(c.v))
                    .filter(|v| *v > 1e-9)
                    .collect(),
            );
            let want = filter_levels_by_instance_support_linear(&levels, normals_i, &usable);
            let got = filter_levels_by_instance_support(levels, normals_i, &usable);
            assert_eq!(want, got, "tier {i}");
        }
    }

    /// The batched enumeration must produce exactly the candidates (same bits,
    /// same order, same owners/violations) an unbatched `glam` reference solve
    /// of every real-plane triple produces, across several mast vectors.
    #[test]
    fn batched_enumeration_matches_glam_reference_bitwise() {
        let normals = sample_normals();
        let mut state = 11u64;
        for round in 0..4 {
            let mast: Vec<f64> = (0..normals.len())
                .map(|_| 0.6f64.mul_add(lcg(&mut state).abs(), 0.4))
                .collect();
            let planes = arrangement(&normals, &mast);
            let mut soa = crate::simd::PlanesSoA64::with_capacity(planes.len());
            for q in &planes {
                let owner = if q.owner == usize::MAX {
                    crate::simd::BLANK_OWNER
                } else {
                    u32::try_from(q.owner).expect("plane owner index fits u32")
                };
                soa.push(q.n, q.m, owner);
            }

            let mut want: Vec<CandidateVertex> = Vec::new();
            let p = planes.len();
            for a in 6..p {
                for b in (a + 1)..p {
                    for c in (b + 1)..p {
                        let (pa, pb, pc) = (planes[a], planes[b], planes[c]);
                        let m = glam::DMat3::from_cols(pa.n, pb.n, pc.n).transpose();
                        if m.determinant().abs() < MIN_TRIPLE_DET {
                            continue;
                        }
                        let v = m.inverse() * DVec3::new(pa.m, pb.m, pc.m);
                        if v.x.abs() > BLANK_HALF_EXTENT + 1.0
                            || v.y.abs() > BLANK_HALF_EXTENT + 1.0
                            || v.z.abs() > BLANK_HALF_EXTENT + 1.0
                        {
                            continue;
                        }
                        match crate::simd::classify_feasibility(&soa, v, EPS_FEAS) {
                            crate::simd::Feasibility::Dead => {}
                            crate::simd::Feasibility::Ok(violated) => {
                                want.push(CandidateVertex {
                                    v,
                                    violated: violated.map(|o| o as usize),
                                    owners: [pa.owner, pb.owner, pc.owner],
                                });
                            }
                        }
                    }
                }
            }
            let got = enumerate_candidate_vertices_cancellable(&planes, 6, None)
                .expect("no cancel token: never cancels");
            assert_eq!(
                want.len(),
                got.len(),
                "candidate count mismatch, round {round}"
            );
            for (w, g) in want.iter().zip(&got) {
                assert_eq!(w.v.x.to_bits(), g.v.x.to_bits());
                assert_eq!(w.v.y.to_bits(), g.v.y.to_bits());
                assert_eq!(w.v.z.to_bits(), g.v.z.to_bits());
                assert_eq!(w.violated, g.violated);
                assert_eq!(w.owners, g.owners);
            }
        }
    }
}
