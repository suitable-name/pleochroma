//! `f32` structure-of-arrays plane arena and slab-method ray/polyhedron intersection.
//!
//! It provides [`PlanesSoA32`] and [`slab_scan`], the spectral raytracer's
//! `intersect_polyhedron_soa` inner loop, with its scalar reference and
//! AVX2/AVX-512 kernels.

use glam::Vec3;

// See `feasibility.rs`'s identical split for why `SimdLevel` (named only inside this
// file's `#[cfg(target_arch = "x86_64")]` match arms) and `simd_level` (called
// unconditionally by the scalar-fallback `match` itself) need different visibility.
#[cfg(target_arch = "x86_64")]
use super::SimdLevel;
use super::simd_level;
use crate::optics::raytracer::intersect::SLAB_PARALLEL_EPS;

/// Structure-of-arrays mirror of a `GpuFacetPlane` list for the slab kernel,
/// built once per traced ray and scanned once per bounce.
///
/// One backing allocation holds four consecutive `count`-long sections
/// (`nx | ny | nz | d`) -- a traced sample rebuilds this arena, so build cost
/// is one allocation, not four.
pub struct PlanesSoA32 {
    buf: Vec<f32>,
    count: usize,
}

impl PlanesSoA32 {
    /// Builds the arena from `(normal, d)` plane data.
    #[must_use]
    pub fn from_planes(planes: &[([f32; 3], f32)]) -> Self {
        Self::from_normals_d(planes.iter().copied(), planes.len())
    }

    /// Builds the arena from an iterator of `(normal, d)` pairs whose length
    /// is `count` (extra items are ignored, missing items stay zero).
    ///
    /// # Panics
    ///
    /// Panics when `count` does not fit in an `i32`.
    #[must_use]
    pub fn from_normals_d(iter: impl Iterator<Item = ([f32; 3], f32)>, count: usize) -> Self {
        // The scan kernels index planes with `i32` (`SlabScan` reports `-1` for "none").
        assert!(i32::try_from(count).is_ok(), "plane count fits in i32");
        let mut buf = vec![0f32; count * 4];
        for (i, (n, d)) in iter.take(count).enumerate() {
            buf[i] = n[0];
            buf[count + i] = n[1];
            buf[2 * count + i] = n[2];
            buf[3 * count + i] = d;
        }
        Self { buf, count }
    }

    fn nx(&self) -> &[f32] {
        &self.buf[..self.count]
    }

    fn ny(&self) -> &[f32] {
        &self.buf[self.count..2 * self.count]
    }

    fn nz(&self) -> &[f32] {
        &self.buf[2 * self.count..3 * self.count]
    }

    fn dvals(&self) -> &[f32] {
        &self.buf[3 * self.count..]
    }

    /// Whether this arena contains the exact source plane components, including signed zeros.
    pub(crate) fn matches_planes(&self, planes: &[crate::geometry::GpuFacetPlane]) -> bool {
        self.count == planes.len()
            && planes.iter().enumerate().all(|(index, plane)| {
                let stored = [
                    self.nx()[index],
                    self.ny()[index],
                    self.nz()[index],
                    self.dvals()[index],
                ];
                let source = [plane.normal[0], plane.normal[1], plane.normal[2], plane.d];
                stored.map(f32::to_bits) == source.map(f32::to_bits)
            })
    }

    /// Number of stored entries.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Whether no entries are stored.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The `i`-th plane's normal, bit-identical to the `AoS` original.
    #[must_use]
    pub fn normal(&self, i: usize) -> Vec3 {
        Vec3::new(self.nx()[i], self.ny()[i], self.nz()[i])
    }

    /// The original signed offset in the plane equation.
    pub(crate) fn offset(&self, i: usize) -> f32 {
        self.dvals()[i]
    }
}

/// Result of the slab scan over every plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SlabScan {
    /// The ray travels (near-)parallel to some plane with its origin outside
    /// that half-space: the polyhedron intersection is empty.
    Outside,
    /// Running slab state after scanning every plane. Indices are `-1` when
    /// never updated (mirroring the scalar `Option`s being `None`).
    Slab {
        t_near: f32,
        near_idx: i32,
        t_far: f32,
        far_idx: i32,
    },
}

/// The scalar per-plane decision replay, shared verbatim by every dispatch
/// level: the vector paths precompute `denom`/`side`/`t` lanes and feed them
/// through this exact sequence in ascending plane order.
struct SlabState {
    t_near: f32,
    near_idx: i32,
    t_far: f32,
    far_idx: i32,
}

impl SlabState {
    const fn new() -> Self {
        Self {
            t_near: -1e30,
            near_idx: -1,
            t_far: 1e30,
            far_idx: -1,
        }
    }

    /// Returns `false` on the parallel-outside early exit.
    #[inline]
    fn step(&mut self, idx: i32, denom: f32, side: f32, t: f32) -> bool {
        if denom.abs() > SLAB_PARALLEL_EPS {
            if denom < 0.0 {
                if t > self.t_near {
                    self.t_near = t;
                    self.near_idx = idx;
                }
            } else if t < self.t_far {
                self.t_far = t;
                self.far_idx = idx;
            }
        } else if side > 0.0 {
            return false;
        }
        true
    }

    const fn finish(self) -> SlabScan {
        SlabScan::Slab {
            t_near: self.t_near,
            near_idx: self.near_idx,
            t_far: self.t_far,
            far_idx: self.far_idx,
        }
    }
}

fn slab_scan_scalar(planes: &PlanesSoA32, origin: Vec3, dir: Vec3) -> SlabScan {
    let mut st = SlabState::new();
    // The plane count fits in `i32` (checked when the arena is built), so the
    // counter that pairs with the index never overflows.
    for (i, idx) in (0..planes.len()).zip(0i32..) {
        let normal = planes.normal(i);
        let denom = normal.dot(dir);
        let side = planes.dvals()[i] + normal.dot(origin);
        let t = (-side) / denom;
        if !st.step(idx, denom, side, t) {
            return SlabScan::Outside;
        }
    }
    st.finish()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn hmax_ps256(v: std::arch::x86_64::__m256) -> f32 {
    use std::arch::x86_64::{
        _mm_cvtss_f32, _mm_max_ps, _mm_movehl_ps, _mm_shuffle_ps, _mm256_castps256_ps128,
        _mm256_extractf128_ps,
    };
    let lo = _mm256_castps256_ps128(v);
    let hi = _mm256_extractf128_ps::<1>(v);
    let m = _mm_max_ps(lo, hi);
    let m = _mm_max_ps(m, _mm_movehl_ps(m, m));
    let m = _mm_max_ps(m, _mm_shuffle_ps::<0b01>(m, m));
    _mm_cvtss_f32(m)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn hmin_ps256(v: std::arch::x86_64::__m256) -> f32 {
    use std::arch::x86_64::{
        _mm_cvtss_f32, _mm_min_ps, _mm_movehl_ps, _mm_shuffle_ps, _mm256_castps256_ps128,
        _mm256_extractf128_ps,
    };
    let lo = _mm256_castps256_ps128(v);
    let hi = _mm256_extractf128_ps::<1>(v);
    let m = _mm_min_ps(lo, hi);
    let m = _mm_min_ps(m, _mm_movehl_ps(m, m));
    let m = _mm_min_ps(m, _mm_shuffle_ps::<0b01>(m, m));
    _mm_cvtss_f32(m)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn slab_scan_avx2(planes: &PlanesSoA32, origin: Vec3, dir: Vec3) -> SlabScan {
    use std::arch::x86_64::{
        _CMP_GT_OQ, _CMP_LT_OQ, _CMP_NGT_UQ, _CMP_UNORD_Q, _mm256_add_ps, _mm256_and_ps,
        _mm256_andnot_ps, _mm256_blendv_ps, _mm256_cmp_ps, _mm256_div_ps, _mm256_loadu_ps,
        _mm256_movemask_ps, _mm256_mul_ps, _mm256_set1_ps, _mm256_setzero_ps, _mm256_storeu_ps,
        _mm256_xor_ps,
    };
    let n = planes.len();
    let dx = _mm256_set1_ps(dir.x);
    let dy = _mm256_set1_ps(dir.y);
    let dz = _mm256_set1_ps(dir.z);
    let ox = _mm256_set1_ps(origin.x);
    let oy = _mm256_set1_ps(origin.y);
    let oz = _mm256_set1_ps(origin.z);
    let thr = _mm256_set1_ps(SLAB_PARALLEL_EPS);
    let sign_mask = _mm256_set1_ps(-0.0);
    let neg_inf = _mm256_set1_ps(f32::NEG_INFINITY);
    let pos_inf = _mm256_set1_ps(f32::INFINITY);
    let mut st = SlabState::new();
    let mut denom_l = [0f32; 8];
    let mut side_l = [0f32; 8];
    let mut t_l = [0f32; 8];
    let mut i = 0usize;
    // `i` as `i32`: the plane count fits in `i32` (checked when the arena is built).
    let mut base = 0i32;
    // The plane columns: the three normal components, then the offsets.
    let columns = [planes.nx(), planes.ny(), planes.nz(), planes.dvals()];
    while i + 8 <= n {
        // SAFETY: i + 8 <= len for every section; loads/stores stay in bounds.
        let interesting = unsafe {
            let nx = _mm256_loadu_ps(columns[0].as_ptr().add(i));
            let ny = _mm256_loadu_ps(columns[1].as_ptr().add(i));
            let nz = _mm256_loadu_ps(columns[2].as_ptr().add(i));
            let d = _mm256_loadu_ps(columns[3].as_ptr().add(i));
            let denom = _mm256_add_ps(
                _mm256_add_ps(_mm256_mul_ps(nx, dx), _mm256_mul_ps(ny, dy)),
                _mm256_mul_ps(nz, dz),
            );
            let dot_o = _mm256_add_ps(
                _mm256_add_ps(_mm256_mul_ps(nx, ox), _mm256_mul_ps(ny, oy)),
                _mm256_mul_ps(nz, oz),
            );
            let side = _mm256_add_ps(d, dot_o);
            // `-side` as a sign-bit flip, like the scalar `-side`: `0 - side` would turn a
            // `+0` side into `+0` where the scalar (and the WGSL twin) give `-0`.
            let t = _mm256_div_ps(_mm256_xor_ps(side, sign_mask), denom);
            // Fast-path classification: a block only needs the exact scalar
            // replay when some lane could change the slab state. Skipped
            // blocks change nothing, so bit-identity is untouched.
            let abs_denom = _mm256_andnot_ps(sign_mask, denom);
            let valid = _mm256_cmp_ps::<_CMP_GT_OQ>(abs_denom, thr);
            // Unordered-true, so a NaN lane is invalid exactly as in the scalar `step`.
            let invalid = _mm256_cmp_ps::<_CMP_NGT_UQ>(abs_denom, thr);
            let par_bad = _mm256_and_ps(
                invalid,
                _mm256_cmp_ps::<_CMP_GT_OQ>(side, _mm256_setzero_ps()),
            );
            if _mm256_movemask_ps(par_bad) != 0 {
                // A near-parallel plane with the origin outside its half-space
                // empties the intersection regardless of scan position.
                return SlabScan::Outside;
            }
            let entering = _mm256_and_ps(
                valid,
                _mm256_cmp_ps::<_CMP_LT_OQ>(denom, _mm256_setzero_ps()),
            );
            let exiting = _mm256_andnot_ps(entering, valid);
            let ent_max = hmax_ps256(_mm256_blendv_ps(neg_inf, t, entering));
            let ex_min = hmin_ps256(_mm256_blendv_ps(pos_inf, t, exiting));
            // A lane whose `t` is NaN (a non-finite origin: `0 * inf`) makes the vector max and
            // min depend on operand order, so such a block always goes to the scalar replay,
            // which is the definition of the result. Every lane of a full block is a real
            // plane, so no padding lane can count as unordered.
            let any_unordered = _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_UNORD_Q>(t, t)) != 0;
            let interesting = any_unordered || ent_max > st.t_near || ex_min < st.t_far;
            if interesting {
                _mm256_storeu_ps(denom_l.as_mut_ptr(), denom);
                _mm256_storeu_ps(side_l.as_mut_ptr(), side);
                _mm256_storeu_ps(t_l.as_mut_ptr(), t);
            }
            interesting
        };
        if interesting {
            for (idx, ((&denom, &side), &t)) in
                (base..).zip(denom_l.iter().zip(side_l.iter()).zip(t_l.iter()))
            {
                if !st.step(idx, denom, side, t) {
                    return SlabScan::Outside;
                }
            }
        }
        i += 8;
        base += 8;
    }
    for (i, idx) in (i..n).zip(base..) {
        let normal = planes.normal(i);
        let denom = normal.dot(dir);
        let side = planes.dvals()[i] + normal.dot(origin);
        let t = (-side) / denom;
        if !st.step(idx, denom, side, t) {
            return SlabScan::Outside;
        }
    }
    st.finish()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
fn slab_scan_avx512(planes: &PlanesSoA32, origin: Vec3, dir: Vec3) -> SlabScan {
    use std::arch::x86_64::{
        _CMP_GT_OQ, _CMP_LT_OQ, _CMP_NGT_UQ, _CMP_UNORD_Q, _mm512_add_ps, _mm512_and_si512,
        _mm512_castps_si512, _mm512_castsi512_ps, _mm512_cmp_ps_mask, _mm512_div_ps,
        _mm512_loadu_ps, _mm512_mask_blend_ps, _mm512_mul_ps, _mm512_reduce_max_ps,
        _mm512_reduce_min_ps, _mm512_set1_epi32, _mm512_set1_ps, _mm512_setzero_ps,
        _mm512_storeu_ps, _mm512_xor_si512,
    };
    let n = planes.len();
    let dx = _mm512_set1_ps(dir.x);
    let dy = _mm512_set1_ps(dir.y);
    let dz = _mm512_set1_ps(dir.z);
    let ox = _mm512_set1_ps(origin.x);
    let oy = _mm512_set1_ps(origin.y);
    let oz = _mm512_set1_ps(origin.z);
    let thr = _mm512_set1_ps(SLAB_PARALLEL_EPS);
    let abs_mask = _mm512_set1_epi32(0x7FFF_FFFF);
    let sign_bit = _mm512_set1_epi32(i32::MIN);
    let neg_inf = _mm512_set1_ps(f32::NEG_INFINITY);
    let pos_inf = _mm512_set1_ps(f32::INFINITY);
    let mut st = SlabState::new();
    let mut denom_l = [0f32; 16];
    let mut side_l = [0f32; 16];
    let mut t_l = [0f32; 16];
    let mut i = 0usize;
    // `i` as `i32`: the plane count fits in `i32` (checked when the arena is built).
    let mut base = 0i32;
    // The plane columns: the three normal components, then the offsets.
    let columns = [planes.nx(), planes.ny(), planes.nz(), planes.dvals()];
    while i + 16 <= n {
        // SAFETY: i + 16 <= len for every section; loads/stores stay in bounds.
        let interesting = unsafe {
            let nx = _mm512_loadu_ps(columns[0].as_ptr().add(i));
            let ny = _mm512_loadu_ps(columns[1].as_ptr().add(i));
            let nz = _mm512_loadu_ps(columns[2].as_ptr().add(i));
            let d = _mm512_loadu_ps(columns[3].as_ptr().add(i));
            let denom = _mm512_add_ps(
                _mm512_add_ps(_mm512_mul_ps(nx, dx), _mm512_mul_ps(ny, dy)),
                _mm512_mul_ps(nz, dz),
            );
            let dot_o = _mm512_add_ps(
                _mm512_add_ps(_mm512_mul_ps(nx, ox), _mm512_mul_ps(ny, oy)),
                _mm512_mul_ps(nz, oz),
            );
            let side = _mm512_add_ps(d, dot_o);
            // `-side` as a sign-bit flip (AVX-512F only; `_mm512_xor_ps` needs DQ), see AVX2.
            let neg_side =
                _mm512_castsi512_ps(_mm512_xor_si512(_mm512_castps_si512(side), sign_bit));
            let t = _mm512_div_ps(neg_side, denom);
            // Fast-path classification, mirroring the AVX2 body (see there).
            let abs_denom =
                _mm512_castsi512_ps(_mm512_and_si512(_mm512_castps_si512(denom), abs_mask));
            let valid = _mm512_cmp_ps_mask::<_CMP_GT_OQ>(abs_denom, thr);
            let invalid = _mm512_cmp_ps_mask::<_CMP_NGT_UQ>(abs_denom, thr);
            let side_pos = _mm512_cmp_ps_mask::<_CMP_GT_OQ>(side, _mm512_setzero_ps());
            if invalid & side_pos != 0 {
                return SlabScan::Outside;
            }
            let entering = valid & _mm512_cmp_ps_mask::<_CMP_LT_OQ>(denom, _mm512_setzero_ps());
            let exiting = valid & !entering;
            let ent_max = _mm512_reduce_max_ps(_mm512_mask_blend_ps(entering, neg_inf, t));
            let ex_min = _mm512_reduce_min_ps(_mm512_mask_blend_ps(exiting, pos_inf, t));
            // A NaN `t` lane sends the block to the scalar replay, see the AVX2 body.
            let any_unordered = _mm512_cmp_ps_mask::<_CMP_UNORD_Q>(t, t) != 0;
            let interesting = any_unordered || ent_max > st.t_near || ex_min < st.t_far;
            if interesting {
                _mm512_storeu_ps(denom_l.as_mut_ptr(), denom);
                _mm512_storeu_ps(side_l.as_mut_ptr(), side);
                _mm512_storeu_ps(t_l.as_mut_ptr(), t);
            }
            interesting
        };
        if interesting {
            for (idx, ((&denom, &side), &t)) in
                (base..).zip(denom_l.iter().zip(side_l.iter()).zip(t_l.iter()))
            {
                if !st.step(idx, denom, side, t) {
                    return SlabScan::Outside;
                }
            }
        }
        i += 16;
        base += 16;
    }
    for (i, idx) in (i..n).zip(base..) {
        let normal = planes.normal(i);
        let denom = normal.dot(dir);
        let side = planes.dvals()[i] + normal.dot(origin);
        let t = (-side) / denom;
        if !st.step(idx, denom, side, t) {
            return SlabScan::Outside;
        }
    }
    st.finish()
}

/// Slab-method scan of a ray against every plane in ascending index order --
/// the raytracer's `intersect_polyhedron` inner loop.
///
/// The vector paths compute `denom`/`side`/`t` lanes with the exact scalar operation order and
/// replay the per-plane decisions sequentially, so the result is bit-identical to the scalar
/// loop at every dispatch level. A block whose `t` lanes cannot change the state is skipped; a
/// block with a NaN lane is always replayed.
#[must_use]
pub fn slab_scan(planes: &PlanesSoA32, origin: Vec3, dir: Vec3) -> SlabScan {
    match simd_level() {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: dispatch reached only after runtime feature detection.
        SimdLevel::Avx512 => unsafe { slab_scan_avx512(planes, origin, dir) },
        #[cfg(target_arch = "x86_64")]
        // SAFETY: dispatch reached only after runtime feature detection.
        SimdLevel::Avx2 => unsafe { slab_scan_avx2(planes, origin, dir) },
        _ => slab_scan_scalar(planes, origin, dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plane count is checked once, when the arena is built; the scan
    /// loops carry no checked index conversion. The bound assert runs before any
    /// allocation, so an over-large count is rejected without building an arena.
    #[test]
    #[should_panic(expected = "plane count fits in i32")]
    fn plane_count_bound_is_checked_once_when_the_arena_is_built() {
        let _ = PlanesSoA32::from_normals_d(std::iter::empty(), i32::MAX as usize + 1);
    }

    /// The slab scan must agree bit-for-bit with the scalar replay at every
    /// available dispatch level, including the parallel-outside early exit
    /// and first-strict-improver tie semantics.
    #[test]
    fn slab_scan_matches_scalar_bitwise() {
        let mut state = 7u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (((state >> 32) as f32) / (u32::MAX as f32)).mul_add(2.0, -1.0)
        };
        let mut octants = [0; 8];
        for count in [1usize, 5, 8, 9, 16, 17, 40, 100] {
            for round in 0..20 {
                // A random unit direction per round: a fixed axis would leave the x/z
                // dot-product terms of the denom/side/t lanes unexercised.
                let dir = {
                    let d = Vec3::new(next(), next(), next());
                    d / d.length().max(1e-3)
                };
                let octant = usize::from(dir.x > 0.0)
                    | (usize::from(dir.y > 0.0) << 1)
                    | (usize::from(dir.z > 0.0) << 2);
                octants[octant] += 1;
                let mut raw: Vec<([f32; 3], f32)> = Vec::new();
                for i in 0..count {
                    // Every ninth plane is exactly parallel to this round's `dir`
                    // (dot(dir, n) == 0), exercising the parallel-reject branch.
                    let n = if i % 9 == 3 {
                        let fallback = if dir.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
                        let perp = dir.cross(fallback).normalize();
                        [perp.x, perp.y, perp.z]
                    } else {
                        [next(), next(), next()]
                    };
                    let len = f32::mul_add(n[2], n[2], f32::mul_add(n[1], n[1], n[0] * n[0]))
                        .sqrt()
                        .max(1e-3);
                    raw.push(([n[0] / len, n[1] / len, n[2] / len], next()));
                }
                // Every other 16-plane round repeats the first block in the second, so the
                // second block's `ent_max`/`ex_min` equal the running state exactly (the
                // fast path's strict `>` / `<` equality edge).
                if count == 16 && round % 2 == 1 {
                    raw.copy_within(0..8, 8);
                }
                let soa = PlanesSoA32::from_planes(&raw);
                let origin = Vec3::new(next() * 3.0, next() * 3.0, next() * 3.0);
                let want = slab_scan_scalar(&soa, origin, dir);
                let got = slab_scan(&soa, origin, dir);
                assert_eq!(bits_of(got), bits_of(want));
                #[cfg(target_arch = "x86_64")]
                {
                    if std::arch::is_x86_feature_detected!("avx2") {
                        // SAFETY: guarded by runtime detection above.
                        unsafe {
                            assert_eq!(bits_of(slab_scan_avx2(&soa, origin, dir)), bits_of(want));
                        };
                    }
                    if std::arch::is_x86_feature_detected!("avx512f") {
                        // SAFETY: guarded by runtime detection above.
                        unsafe {
                            assert_eq!(bits_of(slab_scan_avx512(&soa, origin, dir)), bits_of(want));
                        };
                    }
                }
            }
        }
        assert_eq!(octants.iter().sum::<usize>(), 160);
        assert!(octants.iter().all(|&count| count > 0), "{octants:?}");
    }

    #[test]
    fn signed_slabs_match_analytic_cube_entries_and_exits() {
        let raw = [
            (Vec3::X.to_array(), -1.0),
            (Vec3::NEG_X.to_array(), -1.0),
            (Vec3::Y.to_array(), -1.0),
            (Vec3::NEG_Y.to_array(), -1.0),
            (Vec3::Z.to_array(), -1.0),
            (Vec3::NEG_Z.to_array(), -1.0),
        ];
        // First six planes define the cube; the replicas exercise equal hits in vector
        // blocks and the final lane is a near-parallel duplicate of the +Z side.
        let mut planes = raw.repeat(2);
        planes.push((Vec3::Z.to_array(), -1.0));
        let soa = PlanesSoA32::from_planes(&planes);
        let mut comparisons = 0;
        for signs in 0..8 {
            let sign = |axis| if signs & (1 << axis) == 0 { -1.0 } else { 1.0 };
            let dir = Vec3::new(sign(0), sign(1) * 0.5, sign(2) * 0.25);
            let near_idx = i32::from(dir.x > 0.0);
            let far_idx = 1 - near_idx;
            for (origin, near, far) in [(Vec3::ZERO, -1.0, 1.0), (-2.0 * dir, 1.0, 3.0)] {
                let (got, widths) = check_every_level(&soa, origin, dir);
                let expected = SlabScan::Slab {
                    t_near: near,
                    near_idx,
                    t_far: far,
                    far_idx,
                };
                assert_eq!(bits_of(got), bits_of(expected));
                let swapped = SlabScan::Slab {
                    t_near: near,
                    near_idx: far_idx,
                    t_far: far,
                    far_idx: near_idx,
                };
                assert_ne!(bits_of(got), bits_of(swapped));
                comparisons += widths;
            }
        }
        let near_parallel = Vec3::new(1.0, 0.0, SLAB_PARALLEL_EPS * 0.5);
        let (outside, widths) = check_every_level(&soa, Vec3::Z * 2.0, near_parallel);
        assert_eq!(outside, SlabScan::Outside);
        assert_eq!(comparisons, 16 * widths);
    }

    /// A NaN direction sends every plane to the parallel branch: an origin outside a
    /// plane is `Outside` at every dispatch level, as in the scalar step.
    #[test]
    fn nan_direction_matches_scalar() {
        for count in [1usize, 8, 9, 16, 17, 40] {
            let raw: Vec<([f32; 3], f32)> = (0..count).map(|_| ([1.0, 0.0, 0.0], -1.0)).collect();
            let soa = PlanesSoA32::from_planes(&raw);
            let origin = Vec3::new(3.0, 0.0, 0.0);
            let dir = Vec3::new(f32::NAN, f32::NAN, f32::NAN);
            let want = slab_scan_scalar(&soa, origin, dir);
            assert_eq!(want, SlabScan::Outside);
            assert_eq!(slab_scan(&soa, origin, dir), want);
            #[cfg(target_arch = "x86_64")]
            {
                if std::arch::is_x86_feature_detected!("avx2") {
                    // SAFETY: guarded by runtime detection above.
                    unsafe {
                        assert_eq!(slab_scan_avx2(&soa, origin, dir), want);
                    };
                }
                if std::arch::is_x86_feature_detected!("avx512f") {
                    // SAFETY: guarded by runtime detection above.
                    unsafe {
                        assert_eq!(slab_scan_avx512(&soa, origin, dir), want);
                    };
                }
            }
        }
    }

    /// Every dispatch level (the entry, and AVX2 / AVX-512 where the CPU has them) against the
    /// scalar scan, bit for bit; returns the scalar result and how many vector levels ran.
    fn check_every_level(soa: &PlanesSoA32, origin: Vec3, dir: Vec3) -> (SlabScan, usize) {
        let want = slab_scan_scalar(soa, origin, dir);
        let mut levels = 0;
        assert_eq!(bits_of(slab_scan(soa, origin, dir)), bits_of(want));
        #[cfg(target_arch = "x86_64")]
        {
            if std::arch::is_x86_feature_detected!("avx2") {
                // SAFETY: guarded by runtime detection above.
                unsafe {
                    assert_eq!(bits_of(slab_scan_avx2(soa, origin, dir)), bits_of(want));
                };
                levels += 1;
            }
            if std::arch::is_x86_feature_detected!("avx512f") {
                // SAFETY: guarded by runtime detection above.
                unsafe {
                    assert_eq!(bits_of(slab_scan_avx512(soa, origin, dir)), bits_of(want));
                };
                levels += 1;
            }
        }
        (want, levels)
    }

    /// A ray origin with a non-finite component makes some lanes of a block NaN
    /// (`0 * inf`) while others are finite or infinite; the vector kernels must still equal the
    /// scalar scan bit for bit at every dispatch level, with the NaN lane in every position of
    /// a block and for plane sets that end in a tail for either vector width.
    #[test]
    fn a_non_finite_origin_matches_scalar_at_every_dispatch_level() {
        let normals: [[f32; 3]; 8] = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.6, 0.8, 0.0],
            [0.0, 0.6, 0.8],
            [-1.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.577, 0.577, 0.577],
        ];
        let dir = Vec3::new(0.3, -0.9, 0.3).normalize();
        let initial = SlabState::new().finish();
        let mut vector_runs = 0;
        for count in [8usize, 9, 16, 17, 24, 40] {
            for rotation in 0..8 {
                let raw: Vec<([f32; 3], f32)> = (0..count)
                    .map(|i| (normals[(i + rotation) % 8], 1.0))
                    .collect();
                let soa = PlanesSoA32::from_planes(&raw);
                // a) the NaN lanes (normal x of zero) share a block with infinite ones.
                let origin = Vec3::new(f32::INFINITY, 0.0, 0.0);
                let first_block: Vec<f32> = (0..8)
                    .map(|i| {
                        let normal = soa.normal(i);
                        (-(soa.dvals()[i] + normal.dot(origin))) / normal.dot(dir)
                    })
                    .collect();
                assert!(first_block.iter().any(|t| t.is_nan()), "a NaN lane");
                assert!(first_block.iter().any(|t| !t.is_nan()), "a non-NaN lane");
                let (want, levels) = check_every_level(&soa, origin, dir);
                vector_runs += levels;
                assert_ne!(
                    bits_of(want),
                    bits_of(initial),
                    "the block must change the scalar state, so skipping it would show"
                );
                if rotation != 0 {
                    continue;
                }
                let rays = [
                    (Vec3::new(f32::NEG_INFINITY, 2.0, 0.0), dir),
                    (Vec3::new(f32::NAN, 0.0, 0.0), dir),
                    (Vec3::new(0.0, f32::INFINITY, f32::NAN), dir),
                    (
                        Vec3::new(0.5, 0.25, -0.5),
                        Vec3::new(f32::INFINITY, -0.9, 0.3),
                    ),
                    (
                        Vec3::new(f32::INFINITY, 0.0, 0.0),
                        Vec3::new(0.0, -1.0, 0.0),
                    ),
                    (Vec3::new(0.5, 0.25, -0.5), dir),
                ];
                for (origin, ray_dir) in rays {
                    vector_runs += check_every_level(&soa, origin, ray_dir).1;
                }
            }
        }
        println!("vector levels compared: {vector_runs}");
    }

    /// An origin exactly on a plane (`side == +0`) gives `t = -0 / denom`: the sign of that
    /// zero must match the scalar `-side` at every dispatch level.
    #[test]
    fn slab_scan_zero_side_matches_scalar_bitwise() {
        for count in [1usize, 8, 9, 16, 17] {
            let raw: Vec<([f32; 3], f32)> = (0..count).map(|_| ([1.0, 0.0, 0.0], -3.0)).collect();
            let soa = PlanesSoA32::from_planes(&raw);
            let origin = Vec3::new(3.0, 0.0, 0.0);
            for dir_x in [0.5f32, -0.5] {
                let dir = Vec3::new(dir_x, 0.25, -0.25);
                let want = slab_scan_scalar(&soa, origin, dir);
                assert_eq!(bits_of(slab_scan(&soa, origin, dir)), bits_of(want));
                #[cfg(target_arch = "x86_64")]
                {
                    if std::arch::is_x86_feature_detected!("avx2") {
                        // SAFETY: guarded by runtime detection above.
                        unsafe {
                            assert_eq!(bits_of(slab_scan_avx2(&soa, origin, dir)), bits_of(want));
                        };
                    }
                    if std::arch::is_x86_feature_detected!("avx512f") {
                        // SAFETY: guarded by runtime detection above.
                        unsafe {
                            assert_eq!(bits_of(slab_scan_avx512(&soa, origin, dir)), bits_of(want));
                        };
                    }
                }
            }
        }
    }

    fn bits_of(scan: SlabScan) -> (u32, i32, u32, i32, bool) {
        match scan {
            SlabScan::Outside => (0, 0, 0, 0, true),
            SlabScan::Slab {
                t_near,
                near_idx,
                t_far,
                far_idx,
            } => (t_near.to_bits(), near_idx, t_far.to_bits(), far_idx, false),
        }
    }
}
