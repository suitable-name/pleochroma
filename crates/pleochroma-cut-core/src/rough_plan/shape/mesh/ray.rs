//! Ray queries on a mesh's own surface, for locating inclusions from photos.
//!
//! The query walks the BVH the planner already built. Triangles that belong to inclusions
//! are skipped: a camera ray, and the ray inside the stone, leave the rough through its own
//! surface, whatever lies inside.

use std::cell::Cell;

use glam::DVec3;

use super::{
    RoughMesh,
    geometry::{ray_box_interval, ray_triangle_distance},
};

/// Where a ray first meets the rough's own surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// The distance along the ray, in units of the direction vector's length.
    pub t: f64,
    /// The triangle that was hit.
    pub triangle: u32,
    /// The outward unit normal of that triangle.
    pub normal: DVec3,
}

/// Whether the ray `origin + t dir` meets the box at some `t` in `[0, limit]`; `inv` is
/// `1 / dir`.
fn ray_enters_box(origin: DVec3, inv: DVec3, min: DVec3, max: DVec3, limit: f64) -> bool {
    let (t_enter, t_exit) = ray_box_interval(origin, inv, min, max);
    t_exit >= t_enter.max(0.0) && t_enter <= limit
}

impl RoughMesh {
    /// The first place the ray `origin + t dir` with `t > t_min` meets the rough's own
    /// surface (inclusions are skipped), or `None` when it never does.
    ///
    /// `t_min` must not be negative: the ray starts at `origin`, and the box test of the walk
    /// does not look behind it. `dir` need not be a unit vector, but `t` is then in units of its
    /// length. A hit exactly on an edge is reported once, for the first of its triangles the walk meets. Deterministic:
    /// the BVH is walked in a fixed order and ties keep the first triangle found.
    #[must_use]
    pub fn first_hit(&self, origin: DVec3, dir: DVec3, t_min: f64) -> Option<RayHit> {
        let outer = self
            .inclusion_shells
            .first()
            .map_or(self.tris.len(), |&first| first as usize);
        let inv = DVec3::ONE / dir;
        let best = Cell::new(f64::INFINITY);
        let found: Cell<Option<u32>> = Cell::new(None);
        self.walk(
            |node| ray_enters_box(origin, inv, node.min, node.max, best.get()),
            |t| {
                let hit = ((t as usize) < outer)
                    .then(|| ray_triangle_distance(origin, dir, self.corners(t)))
                    .flatten();
                if let Some(dist) = hit.filter(|&dist| dist > t_min && dist < best.get()) {
                    best.set(dist);
                    found.set(Some(t));
                }
                true
            },
        );
        found.get().map(|triangle| RayHit {
            t: best.get(),
            triangle,
            normal: self.planes[triangle as usize].0,
        })
    }

    /// Where the ray `origin + t dir` first enters the material of this mesh cut by `planes`
    /// (outward halfspaces `n . p <= d`, the mesh's own outline and the cuts), and the outward
    /// normal there.
    ///
    /// `convex` is where the ray first enters the convex solid of `planes` (`t` and the
    /// normal of the plane it enters through), `None` when it misses it. When the mesh is
    /// solid just past that point the answer is `convex`; when it is not (a notch the convex
    /// solid fills) the ray goes on to the first surface of the mesh it enters that the cuts
    /// leave in place. `None` when the ray never meets the material.
    #[must_use]
    pub fn first_entry_within(
        &self,
        planes: &[(DVec3, f64)],
        origin: DVec3,
        dir: DVec3,
        convex: Option<(f64, DVec3)>,
    ) -> Option<(f64, DVec3)> {
        let (enter, normal) = convex?;
        let step = self.ray_eps() / dir.length().max(f64::MIN_POSITIVE);
        let start = enter.max(0.0);
        if self.contains_point(origin + dir * (start + step)) {
            return Some((enter, normal));
        }
        let mut from = start;
        // Every surface of the mesh the ray crosses is looked at once: a ray cannot cross more
        // of them than the mesh has triangles.
        for _ in 0..self.tris.len().min(4096) {
            let hit = self.first_hit(origin, dir, from)?;
            let at = origin + dir * hit.t;
            let entering = hit.normal.dot(dir) < 0.0;
            let kept = planes
                .iter()
                .all(|&(n, d)| n.dot(at) <= d + self.eps().max(1e-9));
            if entering && kept {
                return Some((hit.t, hit.normal));
            }
            from = hit.t;
        }
        None
    }
}

#[cfg(test)]
mod tests;
