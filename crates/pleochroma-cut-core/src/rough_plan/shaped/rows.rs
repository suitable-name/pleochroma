//! The LP of one stone clipped by planes, and the buffers it reuses.
//!
//! Every place that fits a box-model stone into a clipped piece (the piece
//! table, the layout builder, the refinement and the uniform pass) builds the
//! same rows: the piece's six box faces plus one row per violated cut plane.
//! [`PartialSolver`] builds them into a reusable buffer, so a solve allocates
//! nothing after the first call (the mesh solve's wall list, built by the mesh, aside).
//!
//! A rough with a non-convex mesh adds one more kind of row, per blocking triangle, in
//! [`PartialSolver::solve_in_mesh`]: the cutting-plane loop described there.

use glam::DVec3;

use crate::rough_plan::{
    fit::FitMesh,
    lp::{LpScratch, ScaleRow, max_scale_dual_with_scratch, max_scale_with_scratch},
    piece::{ASSIGNMENTS, Norm, min_width_floor},
};

/// Most times [`PartialSolver::solve_in_mesh`] adds the planes of the triangles that block
/// the solution so far and solves again, before it gives up.
///
/// The loop clears a smooth cap's contacts in a few rounds (every wall the centre is on the
/// material side of goes in together); 12 is a safety cap.
pub const MESH_ROUNDS: usize = 12;

/// The caliper extents of a stone of `norm`, in units of its width, along the
/// three rough axes under assignment `orient`.
///
/// Design dimension `j` (width, length, height) runs along rough axis
/// `ASSIGNMENTS[orient][j]`, so the extent along axis `a` is the dimension whose
/// `j` maps to `a`. (For the three assignments that are not their own inverse
/// this differs from indexing the dimensions by the assignment.)
#[must_use]
pub(super) fn caliper_extents(norm: &Norm, orient: usize) -> [f64; 3] {
    let dims = norm.dims();
    let mut extents = [0.0; 3];
    for (dim, &axis) in dims.iter().zip(&ASSIGNMENTS[orient]) {
        extents[axis] = *dim;
    }
    extents
}

/// The region a stone must stay inside: a piece's stone box, clipped by the
/// planes of `planes` named in `violated`.
#[derive(Debug, Clone, Copy)]
pub struct ClipRegion<'a> {
    /// Minimum corner of the stone box, in mm.
    pub min: [f64; 3],
    /// Maximum corner of the stone box, in mm.
    pub max: [f64; 3],
    /// The cut planes `(n, m)` with `n . p <= m`.
    pub planes: &'a [(DVec3, f64)],
    /// Indices into `planes` of the planes the stone box crosses.
    pub violated: &'a [usize],
}

/// Reusable row buffer and simplex workspace for partial-piece solves.
#[derive(Debug, Default)]
pub struct PartialSolver {
    rows: Vec<ScaleRow>,
    /// `rows` with the offsets shifted to the frame of the current centre.
    shifted: Vec<ScaleRow>,
    scratch: LpScratch,
    /// The mesh triangles that block the current stone, reused by every mesh solve.
    blockers: Vec<u32>,
    /// How far the current stone passes the plane of each triangle of `blockers`, in the same
    /// order, measured once per round.
    violations: Vec<f64>,
    /// The wall planes the mesh solve has added so far.
    known: Vec<(DVec3, f64)>,
    /// The planes the current round adds, reused by every round.
    added: Vec<(DVec3, f64)>,
}

impl PartialSolver {
    /// An empty solver.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The largest scale `k` and the stone centre `t` for a stone of caliper
    /// `extents` (at unit scale) inside `region`; `None` when the region is
    /// empty.
    pub fn solve(&mut self, region: &ClipRegion<'_>, extents: [f64; 3]) -> Option<(f64, [f64; 3])> {
        self.fill_rows(region, extents);
        max_scale_with_scratch(&self.rows, &mut self.scratch)
    }

    /// The largest scale `k` alone for a stone of caliper `extents` (at unit scale) inside
    /// `region`; `None` when the region is empty.
    ///
    /// For callers that need the scale and not the position: the rows of
    /// [`solve`](Self::solve) are solved through the dual, which is much cheaper for a
    /// region with many planes. The scale equals `solve`'s up to rounding.
    pub fn max_k(&mut self, region: &ClipRegion<'_>, extents: [f64; 3]) -> Option<f64> {
        self.fill_rows(region, extents);
        max_scale_dual_with_scratch(&self.rows, &mut self.scratch).map(|(k, _)| k)
    }

    /// Replaces `self.rows` with the rows of `region`: the six box rows, then one row per
    /// violated plane.
    fn fill_rows(&mut self, region: &ClipRegion<'_>, extents: [f64; 3]) {
        self.rows.clear();
        for i in 0..3 {
            let mut n_pos = [0.0; 3];
            n_pos[i] = 1.0;
            self.rows.push(ScaleRow {
                normal: n_pos,
                support: extents[i] * 0.5,
                offset: region.max[i],
            });
            let mut n_neg = [0.0; 3];
            n_neg[i] = -1.0;
            self.rows.push(ScaleRow {
                normal: n_neg,
                support: extents[i] * 0.5,
                offset: -region.min[i],
            });
        }
        for &v_idx in region.violated {
            let (n, m) = region.planes[v_idx];
            let support = n.x.abs().mul_add(
                extents[0] * 0.5,
                n.y.abs()
                    .mul_add(extents[1] * 0.5, n.z.abs() * extents[2] * 0.5),
            );
            self.rows.push(ScaleRow {
                normal: [n.x, n.y, n.z],
                support,
                offset: m,
            });
        }
    }

    /// [`solve`](Self::solve) when `mesh` is `None`, else
    /// [`solve_in_mesh`](Self::solve_in_mesh).
    pub fn solve_with(
        &mut self,
        region: &ClipRegion<'_>,
        extents: [f64; 3],
        mesh: Option<FitMesh<'_>>,
    ) -> Option<(f64, [f64; 3])> {
        match mesh {
            Some(mesh) => self.solve_in_mesh(region, extents, mesh),
            None => self.solve(region, extents),
        }
    }

    /// [`solve_with`](Self::solve_with), kept only when the stone has a positive scale that
    /// reaches the minimum-width floor of `min_width` (see [`min_width_floor`]).
    ///
    /// The one place the layout builder, the refinement and the uniform pass decide whether a
    /// clipped piece holds a stone, so they cannot disagree about a stone at the floor.
    pub fn solve_floored(
        &mut self,
        region: &ClipRegion<'_>,
        extents: [f64; 3],
        mesh: Option<FitMesh<'_>>,
        min_width: f64,
    ) -> Option<(f64, [f64; 3])> {
        self.solve_with(region, extents, mesh)
            .filter(|&(k, _)| k > 0.0 && k >= min_width_floor(min_width))
    }

    /// [`solve`](Self::solve) for a stone that must also stay in the material of `mesh`,
    /// `mesh.inset_mm` clear of its surface; `None` when no such stone is found.
    ///
    /// The mesh is not convex, so it is not one LP. The LP of the region is solved; if the
    /// stone box it gives meets triangles of the mesh, the plane of the blocking triangle
    /// the box passes least far (its outward side kept, `inset_mm` clear) is added as a
    /// row and the LP is solved again, at most [`MESH_ROUNDS`] times. One wall per round,
    /// plus every plane the stone's centre is on the material side of: the walls of a notch
    /// face each other, so all of them together would leave no stone. Rows only shrink the
    /// feasible set, so every stone returned has been checked against the mesh (no triangle
    /// meets its box and its centre is in the material). The answer is valid, if
    /// conservative near a notch, because a blocking triangle's plane also forbids the air
    /// side far beyond the triangle.
    pub fn solve_in_mesh(
        &mut self,
        region: &ClipRegion<'_>,
        extents: [f64; 3],
        mesh: FitMesh<'_>,
    ) -> Option<(f64, [f64; 3])> {
        self.solve_in_mesh_rounds(region, extents, mesh, MESH_ROUNDS)
    }

    /// [`solve_in_mesh`](Self::solve_in_mesh) with `rounds` cutting-plane rounds as the safety
    /// cap: a solve whose stone still meets blocking triangles after the last round gives `None`.
    fn solve_in_mesh_rounds(
        &mut self,
        region: &ClipRegion<'_>,
        extents: [f64; 3],
        mesh: FitMesh<'_>,
        rounds: usize,
    ) -> Option<(f64, [f64; 3])> {
        let mut solution = self.solve(region, extents)?;
        self.known.clear();
        for round in 0..=rounds {
            let (k, t) = solution;
            if k <= 0.0 {
                return None;
            }
            let half = extents.map(|e| 0.5 * k * e);
            let min = [0, 1, 2].map(|i| t[i] - half[i]);
            let max = [0, 1, 2].map(|i| t[i] + half[i]);
            let (reach, centre) = (
                |n: DVec3| n.abs().dot(DVec3::from(extents) * (0.5 * k)),
                DVec3::from(t),
            );
            let violation = |n: DVec3, d: f64| n.dot(centre) + reach(n) - (d - mesh.inset_mm);
            mesh.mesh
                .box_blockers(min, max, mesh.inset_mm, &mut self.blockers);
            mesh.mesh
                .drop_cleared_scored(&mut self.blockers, &mut self.violations, violation);
            if self.blockers.is_empty() {
                return mesh.mesh.contains_point(DVec3::from(t)).then_some(solution);
            }
            if round == rounds {
                break;
            }
            mesh.mesh.blocker_rows_scored(
                &self.blockers,
                &self.violations,
                &self.known,
                |n, d| n.dot(centre) <= d - mesh.inset_mm,
                &mut self.added,
            );
            if self.added.is_empty() {
                return None;
            }
            for &(n, d) in &self.added {
                self.known.push((n, d));
                self.rows.push(ScaleRow {
                    normal: [n.x, n.y, n.z],
                    support: n.abs().dot(DVec3::from(extents) * 0.5),
                    offset: d - mesh.inset_mm,
                });
            }
            solution = self.solve_about(centre)?;
        }
        // The last round still met blocking triangles: the safety cap is reached.
        None
    }

    /// Solves the LP of `self.rows` in the frame of `centre`: every offset becomes
    /// `offset - n . centre` and the centre is added back to the stone position.
    ///
    /// Every row the centre satisfies gets a non-negative offset, so the simplex needs no
    /// artificial variables for it (see `lp.rs`). The post-check in `lp.rs` accepts a
    /// residual of `1e-9 (1 + |offset|)` per row, applied to the shifted offsets.
    fn solve_about(&mut self, centre: DVec3) -> Option<(f64, [f64; 3])> {
        self.shifted.clear();
        let c = [centre.x, centre.y, centre.z];
        self.shifted.extend(self.rows.iter().map(|row| {
            let shift =
                row.normal[2].mul_add(c[2], row.normal[1].mul_add(c[1], row.normal[0] * c[0]));
            ScaleRow {
                normal: row.normal,
                support: row.support,
                offset: row.offset - shift,
            }
        }));
        let (k, t) = max_scale_with_scratch(&self.shifted, &mut self.scratch)?;
        Some((k, [t[0] + c[0], t[1] + c[1], t[2] + c[2]]))
    }
}

#[cfg(test)]
mod tests {
    use super::{super::ctx::ShapedCtx, *};
    use crate::rough_plan::{
        RoughModel,
        shape::mesh_fixture::{C_SHAPE_OBJ, import_obj},
        tests::{Lcg, random_designs, settings_with},
    };

    /// The start of every buffer of `solver`, in a fixed order.
    fn buffer_starts(solver: &PartialSolver) -> [usize; 6] {
        [
            solver.rows.as_ptr() as usize,
            solver.shifted.as_ptr() as usize,
            solver.blockers.as_ptr() as usize,
            solver.violations.as_ptr() as usize,
            solver.known.as_ptr() as usize,
            solver.added.as_ptr() as usize,
        ]
    }

    /// The `None` after the round loop of `solve_in_mesh` is reachable (the last round
    /// `break`s into it when blockers remain) and is the safety cap's refusal: on the C shape the
    /// whole-cube stone meets the notch, so with no round to cut it a solve gives no stone; with
    /// `MESH_ROUNDS` it gives the stone of `solve_in_mesh`, and that stone is verified (no
    /// triangle meets its box and its centre is in the material).
    #[test]
    fn a_mesh_solve_returns_only_a_verified_stone_or_none() {
        let settings = settings_with(3, 0.3, 0.2, 1.0);
        let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
        let ctx = ShapedCtx::new(&model, &settings).expect("the rough has a context");
        let mesh = ctx.fit_mesh().expect("the C shape has a mesh");
        let designs = random_designs(&mut Lcg(5), 1);
        let extents = caliper_extents(&Norm::of(&designs[0]), 0);
        let max = [0, 1, 2].map(|i| ctx.bbox_min[i] + ctx.bbox_extents[i]);
        let region = ClipRegion {
            min: ctx.bbox_min,
            max,
            planes: &ctx.non_box,
            violated: &[],
        };
        let mut solver = PartialSolver::new();
        assert_eq!(
            solver.solve_in_mesh_rounds(&region, extents, mesh, 0),
            None,
            "no round left to cut the notch away: the safety cap refuses"
        );
        let mut solver = PartialSolver::new();
        let found = solver.solve_in_mesh_rounds(&region, extents, mesh, MESH_ROUNDS);
        assert_eq!(
            found,
            PartialSolver::new().solve_in_mesh(&region, extents, mesh),
            "solve_in_mesh is the solve with MESH_ROUNDS rounds"
        );
        let (k, t) = found.expect("the C shape holds a stone within the rounds");
        assert!(k > 0.0, "a returned stone has a positive scale");
        let half = extents.map(|e| 0.5 * k * e);
        let min = [0, 1, 2].map(|i| t[i] - half[i]);
        let max = [0, 1, 2].map(|i| t[i] + half[i]);
        mesh.mesh
            .box_blockers(min, max, mesh.inset_mm, &mut solver.blockers);
        assert!(solver.blockers.is_empty(), "a triangle meets the stone");
        assert!(mesh.mesh.contains_point(DVec3::from(t)));
    }

    /// A mesh solve keeps its row, blocker, violation and wall buffers in the solver. A
    /// second identical solve allocates none of them again: every buffer that holds memory after
    /// the first solve is at the same address after the second.
    #[test]
    fn a_second_mesh_solve_reuses_every_buffer_of_the_solver() {
        let settings = settings_with(3, 0.3, 0.2, 1.0);
        let model = RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new());
        let ctx = ShapedCtx::new(&model, &settings).expect("the rough has a context");
        let mesh = ctx.fit_mesh().expect("the C shape has a mesh");
        let designs = random_designs(&mut Lcg(5), 1);
        let extents = caliper_extents(&Norm::of(&designs[0]), 0);
        let max = [0, 1, 2].map(|i| ctx.bbox_min[i] + ctx.bbox_extents[i]);
        let region = ClipRegion {
            min: ctx.bbox_min,
            max,
            planes: &ctx.non_box,
            violated: &[],
        };

        let mut solver = PartialSolver::new();
        let first = solver.solve_in_mesh(&region, extents, mesh);
        assert!(
            solver.blockers.capacity() > 0,
            "the whole-cube stone meets the notch, so the first solve must have listed blockers"
        );
        let starts = buffer_starts(&solver);
        let held = [
            solver.rows.capacity(),
            solver.shifted.capacity(),
            solver.blockers.capacity(),
            solver.violations.capacity(),
            solver.known.capacity(),
            solver.added.capacity(),
        ];
        let second = solver.solve_in_mesh(&region, extents, mesh);
        assert_eq!(first, second, "the same solve gives the same answer");
        let after = buffer_starts(&solver);
        for (index, capacity) in held.iter().enumerate() {
            if *capacity > 0 {
                assert_eq!(
                    starts[index], after[index],
                    "buffer {index} was reallocated"
                );
            }
        }
    }
}
