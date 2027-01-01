//! Which zone holds a point: [`ZoneKernel::zone_index_at`] and its f32 twin.
//!
//! The segment kernels answer "how long is this segment in each zone"; this answers the same
//! question for a single point, with the same semantics (see the module notes in `kernels.rs`):
//!
//! * sharp boundaries: every shape includes its boundary, including the inside walls of
//!   annular shapes. The last containing zone owns the point, else the base;
//! * soft boundaries: the zone with the largest blended weight, the weights being the ones the
//!   segment kernel integrates (`w_j * prod_{k > j} (1 - w_k)`, the base getting
//!   `prod (1 - w_k)`), which sum to 1;
//! * a mesh shell includes each boundary contact and the interior determined by
//!   the parity of ray crossings (f64 only, sharp only).
//!
//! The point is given in the OUTER frame, exactly as the kernels take segment points. The
//! index is the length-array index: 0 is the base, then the shaped zones in order.

use super::{MAX_ZONES, ZoneKernel, ZoneKernelF32};
use glam::{DVec3, Vec3};

/// The soft-boundary pick for one float type: the argmax of the blended zone weights.
/// `depths[j]` is the signed depth into shaped zone `j`. A tie goes to the later zone, like
/// the sharp rule (a point on a boundary is inside).
macro_rules! soft_pick {
    ($name:ident, $f:ty) => {
        fn $name(depths: &[$f], softness: $f) -> usize {
            let inv_width = 1.0 / softness;
            let mut weights: [$f; MAX_ZONES] = [0.0; MAX_ZONES];
            for (w, &sd) in weights.iter_mut().zip(depths) {
                let x = sd.mul_add(inv_width, 0.5).clamp(0.0, 1.0);
                let two: $f = 2.0;
                *w = x * x * two.mul_add(-x, 3.0);
            }
            let mut blended: [$f; MAX_ZONES + 1] = [0.0; MAX_ZONES + 1];
            let mut rest: $f = 1.0;
            for j in (0..depths.len()).rev() {
                blended[j + 1] = weights[j] * rest;
                rest *= (1.0 - weights[j]).max(0.0);
            }
            blended[0] = rest;
            let mut best = 0;
            for (i, &b) in blended.iter().enumerate().take(depths.len() + 1) {
                if b >= blended[best] {
                    best = i;
                }
            }
            best
        }
    };
}

soft_pick!(soft_pick_f64, f64);
soft_pick!(soft_pick_f32, f32);

impl ZoneKernel {
    /// The zone holding the outer-frame point `p`: index 0 is the base zone, then the shaped
    /// zones in order (the length-array index of [`ZoneKernel::lengths`]).
    ///
    /// Sharp boundaries: the last zone whose shape contains `p`, else 0. Soft boundaries: the
    /// zone with the largest blended weight. A mesh shell contains `p` by the crossing parity
    /// of a ray from `p` to infinity. A point exactly on a boundary counts as inside.
    #[must_use]
    pub fn zone_index_at(&self, p: DVec3) -> usize {
        let n = self.zone_count();
        let softness = self.softness();
        if softness > 0.0 {
            let mut depths = [f64::MIN; MAX_ZONES];
            for (j, depth) in depths.iter_mut().enumerate().take(n) {
                *depth = self.depth_at(j, p);
            }
            return soft_pick_f64(&depths[..n], softness);
        }
        let mut index = 0;
        for j in 0..n {
            let inside = self
                .mesh_contains(j, p)
                .unwrap_or_else(|| self.depth_at(j, p) >= 0.0);
            if inside {
                index = j + 1;
            }
        }
        index
    }
}

impl ZoneKernelF32 {
    /// As [`ZoneKernel::zone_index_at`], in `f32` (no mesh shells).
    #[must_use]
    pub fn zone_index_at(&self, p: Vec3) -> usize {
        let n = self.zone_count();
        let softness = self.softness();
        if softness > 0.0 {
            let mut depths = [f32::MIN; MAX_ZONES];
            for (j, depth) in depths.iter_mut().enumerate().take(n) {
                *depth = self.depth_at(j, p);
            }
            return soft_pick_f32(&depths[..n], softness);
        }
        let mut index = 0;
        for j in 0..n {
            if self.depth_at(j, p) >= 0.0 {
                index = j + 1;
            }
        }
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optics::zoning::{ZoneFrame, ZoneShape, test_support::build};

    fn annulus() -> ZoneShape {
        ZoneShape::CoaxialCylinder {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            r_in: 1.0,
            r_out: 2.0,
        }
    }

    #[test]
    fn exact_annulus_boundaries_and_precedence_agree_with_partitioned_lengths() {
        let slab = ZoneShape::Slab {
            normal: DVec3::Z,
            offset_min: 0.0,
            offset_max: 0.5,
        };
        let zoning = build(vec![annulus(), slab], ZoneFrame::IDENTITY, 0.0);
        let kernel = ZoneKernel::new(&zoning);
        let kernel32 = ZoneKernelF32::new(&zoning).expect("analytic zones");
        for (x, owner) in [
            (1.0f32.next_down(), 0),
            (1.0, 1),
            (1.0f32.next_up(), 1),
            (2.0f32.next_down(), 1),
            (2.0, 1),
            (2.0f32.next_up(), 0),
        ] {
            for (z, expected) in [(-0.75, owner), (0.0, 2), (0.25, 2), (0.5, 2), (0.75, owner)] {
                let p = Vec3::new(x, 0.0, z);
                assert_eq!(kernel.zone_index_at(p.as_dvec3()), expected);
                assert_eq!(kernel32.zone_index_at(p), expected);
            }
            let a = Vec3::new(x, 0.0, -1.0);
            let b = Vec3::new(x, 0.0, 1.0);
            let mut expected = [0.0f32; MAX_ZONES + 1];
            expected[2] = 0.5;
            expected[owner] = 1.5;
            for (from, to) in [(a, b), (b, a)] {
                assert_eq!(
                    kernel.lengths(from.as_dvec3(), to.as_dvec3()),
                    expected.map(f64::from)
                );
                assert_eq!(kernel32.lengths(from, to), expected);
            }
        }
    }

    #[test]
    fn isolated_tangent_has_zero_measure_but_boundary_runs_have_soft_half_weight() {
        let sharp = build(vec![annulus()], ZoneFrame::IDENTITY, 0.0);
        let soft = build(vec![annulus()], ZoneFrame::IDENTITY, 0.001);
        let tangent = (Vec3::new(-1.0, 2.0, 0.0), Vec3::new(1.0, 2.0, 0.0));
        let run = (Vec3::new(1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 1.0));
        let kernel = ZoneKernel::new(&sharp);
        assert_eq!(kernel.zone_index_at(DVec3::new(0.0, 2.0, 0.0)), 1);
        assert_eq!(
            kernel.lengths(tangent.0.as_dvec3(), tangent.1.as_dvec3())[1],
            0.0
        );
        let k32 = ZoneKernelF32::new(&sharp).expect("analytic zones");
        assert_eq!(k32.lengths(tangent.0, tangent.1)[1], 0.0);
        let k32_soft = ZoneKernelF32::new(&soft).expect("analytic zones");
        let f64_lengths = ZoneKernel::new(&soft).lengths(run.0.as_dvec3(), run.1.as_dvec3());
        let f32_lengths = k32_soft.lengths(run.0, run.1);
        for k in 0..2 {
            assert!((f64_lengths[k] - 1.0).abs() < 1e-12);
            assert!((f32_lengths[k] - 1.0).abs() < 1e-6);
        }
    }
}
