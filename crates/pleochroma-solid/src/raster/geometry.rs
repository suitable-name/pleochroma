//! The rasterizer's projection and polygon geometry: the camera projection and its near-plane
//! clip, the inverse-depth plane fit, the screen centroid and the per-ring normal tables.
//! The camera and depth model is documented in the parent module.

use super::{NEAR_CLIP, NEAR_EPS};
use crate::stroke::narrow;
use glam::{DVec3, Vec3};
use pleochroma::{geometry::stone_metrics::SolidMesh, optics::raytracer::Camera};

#[cfg(test)]
thread_local! {
    /// How many normal tables this thread built: the probe of the tests that show a frame
    /// reads the table kept with the mesh.
    pub(super) static NORMAL_TABLES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One flat normal per facet (`normals[i]` belongs to facet `facet_id[i]`, the first
/// vertex of a facet wins) -- the planar path's normal source, see [`ring_normal`].
pub fn facet_normal_table(mesh: &SolidMesh) -> Vec<Option<DVec3>> {
    #[cfg(test)]
    NORMAL_TABLES.with(|count| count.set(count.get() + 1));
    let facet_count = mesh.rings.iter().map(|(id, _)| id + 1).max().unwrap_or(0);
    let mut facet_normal: Vec<Option<DVec3>> = vec![None; facet_count];
    for (&id, &normal) in mesh.facet_id.iter().zip(&mesh.normals) {
        if let Some(slot) = facet_normal.get_mut(id)
            && slot.is_none()
        {
            *slot = Some(normal);
        }
    }
    facet_normal
}

/// The outward normal of ring `ring_index` of `mesh`.
///
/// A concave mesh stores one per ring in `piece_normals`: a facet has several rings
/// with different normals once tools cut it, and a tool piece is curved, so the
/// per-facet table is wrong there. The planar path (`piece_normals == None`) reads
/// the per-facet table exactly as it always did.
pub fn ring_normal(
    mesh: &SolidMesh,
    facet_normal: &[Option<DVec3>],
    ring_index: usize,
    facet_id: usize,
) -> Option<DVec3> {
    mesh.piece_normals.as_ref().map_or_else(
        || facet_normal.get(facet_id).copied().flatten(),
        |pieces| pieces.get(ring_index).copied(),
    )
}

/// `(area, centroid_x, centroid_y)` of a projected convex polygon, by the shoelace
/// formula (absolute area; a degenerate sliver falls back to its vertex mean).
///
/// The sums run over coordinates relative to the first corner, so a tiny polygon far from the
/// origin keeps its area and its centroid (absolute coordinates lose them to the rounding of
/// the products).
pub fn screen_centroid(pts: &[(f32, f32, f32)]) -> (f32, f32, f32) {
    let Some(&(origin_x, origin_y, _)) = pts.first() else {
        return (0.0, 0.0, 0.0);
    };
    let (mut doubled_area, mut cx, mut cy) = (0.0_f32, 0.0_f32, 0.0_f32);
    for (i, &(x0, y0, _)) in pts.iter().enumerate() {
        let (x1, y1, _) = pts[(i + 1) % pts.len()];
        let (x0, y0, x1, y1) = (x0 - origin_x, y0 - origin_y, x1 - origin_x, y1 - origin_y);
        let cross = x0.mul_add(y1, -(x1 * y0));
        doubled_area += cross;
        cx = (x0 + x1).mul_add(cross, cx);
        cy = (y0 + y1).mul_add(cross, cy);
    }
    if doubled_area.abs() < 1e-6 {
        let n = pts.len().max(1) as f32;
        let (sx, sy) = pts
            .iter()
            .fold((0.0, 0.0), |(ax, ay), &(x, y, _)| (ax + x, ay + y));
        return (0.0, sx / n, sy / n);
    }
    (
        doubled_area.abs() * 0.5,
        origin_x + cx / (3.0 * doubled_area),
        origin_y + cy / (3.0 * doubled_area),
    )
}

/// Collapses the per-piece label spots of a concave stone to one per facet.
///
/// A facet with one drawn piece keeps its own spot. A facet cut into several pieces is
/// labelled at the area-weighted centroid of its largest *drawn* (so visible) piece, which is
/// where a label has the best chance of sitting on the facet itself; `draw_facet_labels`
/// still requires the pick buffer to agree there. `centroids[i]` is `(area, x, y)` for
/// `spots[i]`, so the two slices must be parallel. Output is ordered by facet id, so it is
/// deterministic.
///
/// Writes into caller-kept buffers, so a frame allocates nothing: `pieces` is scratch (one
/// `(facet_id, piece_count, best_piece)` per facet, kept sorted by facet id) and `out`
/// receives the collapsed spots, both cleared first.
pub fn largest_piece_label_spots_into(
    spots: &[(u32, f32, f32, f32, f32)],
    centroids: &[(f32, f32, f32)],
    pieces: &mut Vec<(u32, usize, usize)>,
    out: &mut Vec<(u32, f32, f32, f32, f32)>,
) {
    pieces.clear();
    out.clear();
    for (i, &(facet_id, ..)) in spots.iter().enumerate() {
        match pieces.binary_search_by_key(&facet_id, |&(id, _, _)| id) {
            Ok(at) => {
                if let Some((_, count, best)) = pieces.get_mut(at) {
                    *count += 1;
                    if centroids[i].0 > centroids[*best].0 {
                        *best = i;
                    }
                }
            }
            Err(at) => pieces.insert(at, (facet_id, 1, i)),
        }
    }
    out.extend(pieces.iter().map(|&(facet_id, count, best)| {
        let (_, mid_x, mid_y, w, h) = spots[best];
        if count == 1 {
            (facet_id, mid_x, mid_y, w, h)
        } else {
            (facet_id, centroids[best].1, centroids[best].2, w, h)
        }
    }));
}

/// Screen-space `(min_x, max_x, min_y, max_y)` bounds of a facet's projected ring, used
/// for label spots.
pub fn screen_bounds(pts: &[(f32, f32, f32)]) -> (f32, f32, f32, f32) {
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
    );
    for &(x, y, _) in pts {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (min_x, max_x, min_y, max_y)
}

/// The point in view space: `(right, up, forward)` components of `point - camera.origin`.
/// `z` is the view-space depth `a` of the module documentation.
pub(super) fn view_space(camera: &Camera, point: DVec3) -> Vec3 {
    let delta = point.as_vec3() - camera.origin;
    Vec3::new(
        delta.dot(camera.right),
        delta.dot(camera.up),
        delta.dot(camera.forward),
    )
}

/// The screen position and depth of a view-space point (`z > 0`): `(screen_x, screen_y, a)`.
pub(super) fn project_view(
    camera: &Camera,
    view: Vec3,
    width: f32,
    height: f32,
) -> (f32, f32, f32) {
    let depth = view.z;
    let u_ratio = view.x / depth;
    let v_ratio = view.y / depth;
    let aspect = width / height;
    let screen_x = width * (0.5 + u_ratio / (2.0 * aspect * camera.fov_tan));
    let screen_y = height * (0.5 - v_ratio / (2.0 * camera.fov_tan));
    (screen_x, screen_y, depth)
}

/// The algebraic inverse of `Camera::generate_ray`.
///
/// See the module doc comment for the derivation. Returns `None` when `point` is behind (or
/// within [`NEAR_EPS`] of) the camera plane. `width` and `height` are the frame size in pixels.
#[must_use]
pub fn project(camera: &Camera, point: DVec3, width: f32, height: f32) -> Option<(f32, f32, f32)> {
    let view = view_space(camera, point);
    if view.z <= NEAR_EPS {
        return None;
    }
    Some(project_view(camera, view, width, height))
}

/// Projects a 3D world-space point onto the screen using `camera`.
///
/// Returns `(screen_x, screen_y, depth)` where `depth` is view-space depth
/// (distance along the camera's view axis), or `None` when `point` is behind
/// (or within [`NEAR_EPS`] of) the camera plane, or if `width == 0` or `height == 0`.
#[must_use]
pub fn project_point(
    camera: &Camera,
    point: glam::Vec3,
    width: u32,
    height: u32,
) -> Option<(f32, f32, f32)> {
    if width == 0 || height == 0 {
        return None;
    }
    project(camera, point.as_dvec3(), width as f32, height as f32)
}

/// Clips the convex view-space polygon `view` against the near plane `z = NEAR_CLIP`
/// (Sutherland-Hodgman) into `out`.
///
/// `drawn[i]` says whether the edge leaving corner `i` is a facet boundary that gets
/// stroked. The result pairs each kept corner with the same flag for the edge leaving it;
/// the edge a clip creates (along the near plane) is flagged `false`, because it is not a
/// facet edge. The polygon stays convex, and `1 / z` stays affine in screen space, so the
/// inverse-depth plane fit is unchanged. A polygon wholly behind the plane leaves `out`
/// empty.
pub(super) fn clip_near(view: &[Vec3], drawn: &[bool], out: &mut Vec<(Vec3, bool)>) {
    out.clear();
    let n = view.len();
    let crossing = |from: Vec3, to: Vec3| {
        let t = (NEAR_CLIP - from.z) / (to.z - from.z);
        let mut point = from + (to - from) * t;
        point.z = NEAR_CLIP;
        point
    };
    for i in 0..n {
        let (from, to) = (view[i], view[(i + 1) % n]);
        let flag = drawn.get(i).copied().unwrap_or(true);
        match (from.z >= NEAR_CLIP, to.z >= NEAR_CLIP) {
            (true, true) => out.push((from, flag)),
            (true, false) => {
                out.push((from, flag));
                out.push((crossing(from, to), false));
            }
            (false, true) => out.push((crossing(from, to), flag)),
            (false, false) => {}
        }
    }
}

/// The affine `1 / a` plane `(grad_x, grad_y, plane_c)` fitted through the vertex
/// triple with the largest screen area, or `None` for fewer than three vertices or a
/// degenerate (zero-area) polygon.
pub(super) fn fit_inverse_depth_plane(verts: &[(f32, f32, f32)]) -> Option<(f32, f32, f32)> {
    fit_affine_plane(verts, f64::recip)
}

/// The affine plane `(grad_x, grad_y, plane_c)` of `value(third coordinate)` over the screen
/// position, fitted through the vertex triple with the largest screen area: `1 / a` for the
/// perspective raster (`value` is the reciprocal), the depth itself for the diagram's
/// orthographic panels (`value` is the identity). `None` for fewer than three vertices or a
/// polygon with no area. One fit for both fills.
pub fn fit_affine_plane(
    verts: &[(f32, f32, f32)],
    value: fn(f64) -> f64,
) -> Option<(f32, f32, f32)> {
    let n = verts.len();
    if n < 3 {
        return None;
    }
    let (x0, y0, a0) = verts[0];
    let mut best = (1usize, 2usize);
    let mut best_area = 0.0f32;
    for i in 1..n - 1 {
        let (xi, yi, _) = verts[i];
        let (xj, yj, _) = verts[i + 1];
        let area = edge_fn(x0, y0, xi, yi, xj, yj);
        if area.abs() > best_area.abs() {
            best_area = area;
            best = (i, i + 1);
        }
    }
    if best_area.abs() < 1e-8 {
        return None; // Degenerate (zero-area) polygon: nothing to fill.
    }
    let (x1, y1, a1) = verts[best.0];
    let (x2, y2, a2) = verts[best.1];
    // The fit is done in `f64`. A facet the near plane cut has a corner at depth `NEAR_CLIP`
    // that projects far from the image: its terms are ~1e8 and cancel to ~1e3, which `f32`
    // rounds to an error of the size of the relative depth slack of the edge test.
    let wide = |value: f32| f64::from(value);
    let (x0, y0, a0) = (wide(x0), wide(y0), wide(a0));
    let (x1, y1, a1) = (wide(x1), wide(y1), wide(a1));
    let (x2, y2, a2) = (wide(x2), wide(y2), wide(a2));
    let area = (x1 - x0).mul_add(y2 - y0, -((y1 - y0) * (x2 - x0)));
    let inv_area = 1.0 / area;
    let (inv_a0, inv_a1, inv_a2) = (value(a0), value(a1), value(a2));
    // Barycentric weights are affine in screen position; gradients follow from
    // `edge_fn`'s definition.
    let grad_x =
        (y1 - y2).mul_add(inv_a0, (y2 - y0).mul_add(inv_a1, (y0 - y1) * inv_a2)) * inv_area;
    let grad_y =
        (x2 - x1).mul_add(inv_a0, (x0 - x2).mul_add(inv_a1, (x1 - x0) * inv_a2)) * inv_area;
    let plane_c = inv_a0 - grad_x.mul_add(x0, grad_y * y0);
    Some((narrow(grad_x), narrow(grad_y), narrow(plane_c)))
}

/// The span `(x_left, x_right)` the convex polygon `verts` covers on the scanline at height
/// `sy`, tested half-open on `y`; `None` when the line misses it.
pub fn row_span(verts: &[(f32, f32, f32)], sy: f32) -> Option<(f32, f32)> {
    let n = verts.len();
    let (mut x_left, mut x_right) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut crossings = 0u32;
    for (i, &(from_x, from_y, _)) in verts.iter().enumerate() {
        let (to_x, to_y, _) = verts[(i + 1) % n];
        if (from_y <= sy) == (to_y <= sy) {
            continue; // Edge does not straddle this row (half-open).
        }
        let t = (sy - from_y) / (to_y - from_y);
        let x = t.mul_add(to_x - from_x, from_x);
        x_left = x_left.min(x);
        x_right = x_right.max(x);
        crossings += 1;
    }
    (crossings >= 2).then_some((x_left, x_right))
}

/// Twice the signed area of triangle `(ax,ay)-(bx,by)-(px,py)`: positive when `p`
/// is left of the directed edge `a -> b`. Used to pick the best-conditioned vertex
/// triple for the depth plane and derive its screen-space gradients.
pub fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (by - ay).mul_add(-(px - ax), (bx - ax) * (py - ay))
}
