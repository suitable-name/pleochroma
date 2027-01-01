//! The convex outline of a CARVED design: the corners and caliper extents of the hull of a
//! concave design's carved mesh, for the Rough planner.
//!
//! A concave design is its facet stone minus the curved tools. When a tool removes a vertex
//! that sets the stone's outline (`ToolRemovesHullVertex`), the real outline is smaller than
//! the flat one, and the planner can place the stone tighter. The app measures a design WITH
//! tools from the vertices of its carved mesh, reduced here to their convex hull, so the fit
//! stage walks the few hull corners and never the raw mesh vertices. A design WITHOUT tools
//! never comes through here.
//!
//! The carved mesh's vertices are not exact: the clipping snaps every polygon it touched to a
//! grid of about `1e-9` of the stone's width, while untouched polygons keep their exact
//! corners. The noise is below the hull's tolerance, but the hull's triangles through two points a
//! short distance apart are tilted by far more than the noise. [`carved_hull_faces`] and
//! [`is_corner`] are written for that input.
//!
//! The corners hold the mesh: every vertex lies within 12 hull tolerances of the hull of the
//! returned corners, because the planner's consumers use only the corner list.
//!
//! The reduction is deterministic: a total-order sort, [`carved_hull_faces`] adds points in
//! index order, and the corners come out in the order of the sorted, de-duplicated input.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use pleochroma::geometry::stone_metrics::caliper_frame;

use super::{
    Face, exact, first_tetrahedron,
    grow::{self, FaceStore},
    tolerance_of,
};

/// Hull triangles whose unit normals are within this angle (radians) bound the same plane,
/// and three planes are independent when `|(a x b) . c|` of their normals exceeds it.
///
/// A triangle through two vertices `delta` apart, which the clipping's rounding (about `1e-9`
/// of the stone's width, `w`, the hull's tolerance) puts at different heights, is tilted by
/// about `1e-9 * w / delta`: `1e-6` for vertices a thousandth of the stone apart. This angle
/// absorbs vertices down to `1e-5 w` apart, while no two facets of a design or a tool's
/// tessellation meet at less than `0.006` degrees.
const COPLANAR_ANGLE: f64 = 1e-4;
/// `cos(COPLANAR_ANGLE)`, to second order.
const COPLANAR_COS: f64 = 1.0 - COPLANAR_ANGLE * COPLANAR_ANGLE / 2.0;

/// The horizontal and vertical extents of a stone's outline corners, in the layout of the
/// stored solid extents. The stone's up axis is `y`; the outline is the `x`/`z` plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutlineExtents {
    /// Rotating-caliper width (the smaller horizontal extent).
    pub width_caliper: f64,
    /// Rotating-caliper length.
    pub length_caliper: f64,
    /// The smaller axis-aligned horizontal extent.
    pub width_axis: f64,
    /// The larger axis-aligned horizontal extent.
    pub length_axis: f64,
    /// The vertical extent, table to culet.
    pub height: f64,
}

/// A carved design's convex corners and their extents.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignOutline {
    /// The vertices of the convex hull of the carved mesh.
    pub corners: Vec<DVec3>,
    /// The extents of those corners.
    pub extents: OutlineExtents,
}

/// The vertices of the convex hull of `points`, deduplicated and in sorted order; `None` when
/// a coordinate is not finite or the points have no volume.
///
/// Every returned corner is one of the given points, bit for bit, and every given point lies
/// within 12 hull tolerances of the hull of the returned corners: a point the corner
/// test left out that sticks out further is added as a corner, and when the corners cannot
/// even span a volume the exact hull's vertices are returned.
#[must_use]
pub fn convex_corners(points: &[DVec3]) -> Option<Vec<DVec3>> {
    if points.is_empty() || points.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| {
        a.x.total_cmp(&b.x)
            .then(a.y.total_cmp(&b.y))
            .then(a.z.total_cmp(&b.z))
    });
    let eps = tolerance_of(&pts);
    pts.dedup_by(|a, b| (*a - *b).abs().max_element() <= eps);
    let faces = carved_hull_faces(&pts, eps)?;
    // The hull keeps a vertex that a later point made coplanar with a face (or collinear
    // with an edge) when that point was within `eps` of the vertex's triangles: it is a
    // vertex of the triangulation, not a corner. A corner is where three planes with
    // independent normals meet.
    let mut normals: BTreeMap<usize, Vec<DVec3>> = BTreeMap::new();
    for face in faces.iter().filter(|f| f.n != DVec3::ZERO) {
        for i in face.v {
            normals.entry(i).or_default().push(face.n);
        }
    }
    let mut corners: BTreeSet<usize> = normals
        .into_iter()
        .filter(|(_, around)| is_corner(around))
        .map(|(i, _)| i)
        .collect();
    // The corner test reads the tilted triangles' normals; the consumers use only the corner
    // list, so its own hull is checked against every point and what sticks out is added.
    loop {
        match sticking_out(&pts, &corners, eps) {
            Some(more) if more.is_empty() => break,
            Some(more) => {
                let before = corners.len();
                corners.extend(more);
                if corners.len() == before {
                    corners = exact_vertices(&pts, eps)?;
                    break;
                }
            }
            None => {
                corners = exact_vertices(&pts, eps)?;
                break;
            }
        }
    }
    Some(corners.into_iter().map(|i| pts[i]).collect())
}

/// How many hull tolerances beyond the faces of the hull of the returned corners a point may
/// lie. The hull of its own points holds them within [`exact::SOUND_SLACK`] (see
/// `float_hull_is_sound`); the carved mesh's vertices are snapped to a grid of `1e-9` of the
/// stone's width (`SNAP_GRID` in the app's `stone_metrics/concave.rs`), which adds
/// [`CARVED_NOISE_SLACK`] tolerances.
const HOLD_SLACK: f64 = exact::SOUND_SLACK + CARVED_NOISE_SLACK;
/// The snap noise of a carved mesh, in hull tolerances: the grid step is the tolerance, a
/// vertex moves by at most half of it per axis, so a face height by under two.
///
/// If a tool shrinks the largest extent below 0.87 of the flat stone's, the noise can exceed
/// this; the effect is only extra true hull points listed as corners, which stays sound.
const CARVED_NOISE_SLACK: f64 = 2.0;

/// The indices of the points that stick out of the hull of the `corners` by more than
/// [`HOLD_SLACK`] tolerances: per face of that hull the point farthest above it (the first on
/// a tie). Empty when the corners hold every point; `None` when the corners have no volume.
fn sticking_out(pts: &[DVec3], corners: &BTreeSet<usize>, eps: f64) -> Option<BTreeSet<usize>> {
    let corner_points: Vec<DVec3> = corners.iter().map(|&i| pts[i]).collect();
    let faces = super::hull_faces(&corner_points, eps)?;
    let bound = HOLD_SLACK * eps;
    let mut out = BTreeSet::new();
    for face in faces.iter().filter(|f| f.n != DVec3::ZERO) {
        let mut best: Option<(f64, usize)> = None;
        for (i, &p) in pts.iter().enumerate() {
            let height = face.n.dot(p) - face.d;
            if height > bound && best.is_none_or(|(top, _)| height > top) {
                best = Some((height, i));
            }
        }
        out.extend(best.map(|(_, i)| i));
    }
    Some(out)
}

/// Every vertex of the exact hull of `pts`; `None` when they have no volume.
fn exact_vertices(pts: &[DVec3], eps: f64) -> Option<BTreeSet<usize>> {
    let faces = exact::exact_hull_faces(pts, eps)?;
    Some(faces.iter().flat_map(|f| f.v).collect())
}

/// The triangles of the convex hull of `pts` (sorted and de-duplicated), outward wound;
/// `None` when the points have no volume. Points are added in index order, so the result
/// is deterministic.
///
/// [`hull_faces`](super::hull_faces) with one difference: the faces a point replaces are a
/// connected patch, the faces it is above by more than `eps` grown over neighbouring faces
/// it is within `eps` of. The carved mesh's vertices scatter around the real planes, so a
/// point on a hull plane is above some of that plane's tilted triangles and below others.
/// Replacing only the former leaves a horizon that is not one loop, and the faces built on
/// it point into the hull and are never replaced; they would hand [`is_corner`] planes that
/// bound nothing, and every vertex on a hull edge would count as a corner.
///
/// A triangulated hull of `n` points has at most `2n - 4` faces, and its faces are a closed
/// surface. A list longer than `2n`, or one that is not closed, is the sign of a float
/// visibility test that contradicted itself (the edge between two faces then has two owners and
/// the list grows at every later point): the hull is then built again with exact visibility.
/// The faces of a carved mesh are tilted by the noise of its vertices, so no bound on a point
/// above one of THESE faces exists; [`convex_corners`] checks instead that the corners it
/// returns hold every point.
fn carved_hull_faces(pts: &[DVec3], eps: f64) -> Option<Vec<Face>> {
    let (seed, seed_faces) = first_tetrahedron(pts, eps)?;
    let mut store = FaceStore::new(seed_faces);
    let most_faces = 2 * pts.len();
    for (index, &p) in pts.iter().enumerate() {
        if store.len() > most_faces {
            return exact::exact_hull_faces(pts, eps);
        }
        if seed.contains(&index) {
            continue;
        }
        let height = |face: &Face| face.n.dot(p) - face.d;
        let lit: Vec<usize> = store
            .faces()
            .filter(|&(_, face)| height(face) > eps)
            .map(|(number, _)| number)
            .collect();
        if lit.is_empty() {
            continue;
        }
        // The patch grows from the faces the point is above over each edge to the face across
        // it, when that one is within `eps` of the point; the order it grows in does not matter.
        let mut patch: BTreeSet<usize> = lit.iter().copied().collect();
        let mut queue = lit;
        while let Some(number) = queue.pop() {
            let Some(face) = store.face(number) else {
                continue;
            };
            for (a, b) in face.edges() {
                if let Some(next) = store.owner((b, a))
                    && !patch.contains(&next)
                    && store.face(next).is_some_and(|f| height(f) > -eps)
                {
                    patch.insert(next);
                    queue.push(next);
                }
            }
        }
        // The patch is in creation order: the faces that stay keep theirs, and the cone over
        // the patch's edge follows them.
        let gone: Vec<Face> = patch
            .into_iter()
            .filter_map(|number| store.remove(number))
            .collect();
        for face in grow::cone_over(pts, &gone, index) {
            store.push(face);
        }
        store.compact_if_sparse();
    }
    let live = store.len();
    let faces = store.into_faces();
    if live > most_faces || !exact::is_closed_surface(&faces) {
        return exact::exact_hull_faces(pts, eps);
    }
    Some(faces)
}

/// Whether a hull vertex whose triangles have the outward unit normals `around` is a true
/// corner: the normals bound at least three planes (normals within [`COPLANAR_ANGLE`] of
/// each other are one plane) and three of those planes are independent.
fn is_corner(around: &[DVec3]) -> bool {
    let mut planes: Vec<DVec3> = Vec::new();
    for &n in around {
        if !planes.iter().any(|p| p.dot(n) >= COPLANAR_COS) {
            planes.push(n);
        }
    }
    for (i, &a) in planes.iter().enumerate() {
        for (j, &b) in planes.iter().enumerate().skip(i + 1) {
            let ab = a.cross(b);
            if planes
                .iter()
                .skip(j + 1)
                .any(|&c| ab.dot(c).abs() > COPLANAR_ANGLE)
            {
                return true;
            }
        }
    }
    false
}

/// The caliper and axis extents of `corners`, as the planar measurement stores them.
///
/// Axis extents run over `x`/`z`, the caliper pair comes from the rotating-caliper sweep over
/// the `x`/`z` outline (the axis pair when the outline is degenerate), and the height is the
/// `y` extent. `None` without corners.
#[must_use]
pub fn outline_extents(corners: &[DVec3]) -> Option<OutlineExtents> {
    if corners.is_empty() {
        return None;
    }
    let lo = corners
        .iter()
        .fold(DVec3::splat(f64::INFINITY), |m, &p| m.min(p));
    let hi = corners
        .iter()
        .fold(DVec3::splat(f64::NEG_INFINITY), |m, &p| m.max(p));
    let (dx, dz) = (hi.x - lo.x, hi.z - lo.z);
    let (width_axis, length_axis) = if dx <= dz { (dx, dz) } else { (dz, dx) };
    let outline: Vec<(f64, f64)> = corners.iter().map(|c| (c.x, c.z)).collect();
    let (width_caliper, length_caliper) = caliper_frame(&outline)
        .map_or((width_axis, length_axis), |frame| {
            (frame.width, frame.length)
        });
    Some(OutlineExtents {
        width_caliper,
        length_caliper,
        width_axis,
        length_axis,
        height: hi.y - lo.y,
    })
}

/// The outline of a carved design: the convex hull of its carved mesh and its extents.
///
/// `None` when the vertices have no volume or are not finite, in which case the caller keeps
/// the flat stone's outline.
#[must_use]
pub fn design_outline(mesh_vertices: &[DVec3]) -> Option<DesignOutline> {
    let corners = convex_corners(mesh_vertices)?;
    let extents = outline_extents(&corners)?;
    Some(DesignOutline { corners, extents })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box's eight corners, `x` in `0..4`, `y` in `0..2`, `z` in `0..6`.
    fn box_corners() -> Vec<DVec3> {
        let mut out = Vec::new();
        for x in [0.0, 4.0] {
            for y in [0.0, 2.0] {
                for z in [0.0, 6.0] {
                    out.push(DVec3::new(x, y, z));
                }
            }
        }
        out
    }

    /// The carved hull as it was built with a map of every face's edges made again for each
    /// point that changes the hull. It is the oracle for the face store: the same faces, in the
    /// same order, with the same bits.
    fn rebuilt_map_hull_faces(pts: &[DVec3], eps: f64) -> Option<Vec<Face>> {
        let (seed, mut faces) = first_tetrahedron(pts, eps)?;
        let most_faces = 2 * pts.len();
        for (index, &p) in pts.iter().enumerate() {
            if faces.len() > most_faces {
                return exact::exact_hull_faces(pts, eps);
            }
            if seed.contains(&index) {
                continue;
            }
            let height: Vec<f64> = faces.iter().map(|f| f.n.dot(p) - f.d).collect();
            let mut visible: Vec<bool> = height.iter().map(|&h| h > eps).collect();
            if !visible.contains(&true) {
                continue;
            }
            let owner: BTreeMap<(usize, usize), usize> = faces
                .iter()
                .enumerate()
                .flat_map(|(i, f)| f.edges().into_iter().map(move |edge| (edge, i)))
                .collect();
            let mut queue: Vec<usize> = (0..faces.len()).filter(|&i| visible[i]).collect();
            while let Some(i) = queue.pop() {
                for (a, b) in faces[i].edges() {
                    if let Some(&j) = owner.get(&(b, a))
                        && !visible[j]
                        && height[j] > -eps
                    {
                        visible[j] = true;
                        queue.push(j);
                    }
                }
            }
            let (gone, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut faces)
                .into_iter()
                .zip(visible)
                .partition(|&(_, s)| s);
            let gone: Vec<Face> = gone.into_iter().map(|(f, _)| f).collect();
            faces = rest.into_iter().map(|(f, _)| f).collect();
            faces.extend(grow::cone_over(pts, &gone, index));
        }
        if faces.len() > most_faces || !exact::is_closed_surface(&faces) {
            return exact::exact_hull_faces(pts, eps);
        }
        Some(faces)
    }

    /// What identifies a face list bit for bit: the corner indices, the normal and the offset.
    fn key(faces: &[Face]) -> Vec<([usize; 3], [u64; 3], u64)> {
        faces
            .iter()
            .map(|f| {
                (
                    f.v,
                    [f.n.x.to_bits(), f.n.y.to_bits(), f.n.z.to_bits()],
                    f.d.to_bits(),
                )
            })
            .collect()
    }

    /// `points` sorted and de-duplicated as `convex_corners` does, and the tolerance.
    fn prepared(points: &[DVec3]) -> (Vec<DVec3>, f64) {
        let mut pts = points.to_vec();
        pts.sort_by(|a, b| {
            a.x.total_cmp(&b.x)
                .then(a.y.total_cmp(&b.y))
                .then(a.z.total_cmp(&b.z))
        });
        let eps = tolerance_of(&pts);
        pts.dedup_by(|a, b| (*a - *b).abs().max_element() <= eps);
        (pts, eps)
    }

    fn bits(points: &[DVec3]) -> BTreeSet<[u64; 3]> {
        points
            .iter()
            .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
            .collect()
    }

    #[test]
    fn a_convex_vertex_set_keeps_its_exact_corners_and_drops_interior_and_duplicate_points() {
        let corners = box_corners();
        let mut cloud = corners.clone();
        cloud.extend(corners.iter().copied());
        cloud.push(DVec3::new(2.0, 1.0, 3.0));
        cloud.push(DVec3::new(1.0, 2.0, 3.0));
        cloud.push(DVec3::new(0.7, 0.3, 5.1));
        let kept = convex_corners(&cloud).expect("a box has a hull");
        assert_eq!(kept.len(), 8);
        assert_eq!(
            bits(&kept),
            bits(&corners),
            "the corners are the input's, bit for bit"
        );
        let extents = outline_extents(&kept).expect("extents");
        assert!((extents.width_axis - 4.0).abs() < 1e-12);
        assert!((extents.length_axis - 6.0).abs() < 1e-12);
        assert!((extents.width_caliper - 4.0).abs() < 1e-12);
        assert!((extents.length_caliper - 6.0).abs() < 1e-12);
        assert!((extents.height - 2.0).abs() < 1e-12);
    }

    #[test]
    fn the_same_points_in_any_order_give_the_same_corners() {
        let mut cloud = box_corners();
        cloud.push(DVec3::new(2.0, 1.0, 3.0));
        let forward = convex_corners(&cloud).expect("hull");
        cloud.reverse();
        let backward = convex_corners(&cloud).expect("hull");
        assert_eq!(forward, backward);
        assert_eq!(forward, convex_corners(&cloud).expect("hull"));
    }

    /// The corners of a design outline whose float hull used to double its faces without end:
    /// every carved hull of its sorted prefixes stays under `2n` faces and is a closed surface,
    /// and the corners of the whole come out.
    #[test]
    fn the_carved_hull_of_a_stuck_outline_stays_small_and_closed() {
        let mut pts: Vec<DVec3> = include_str!("testdata/stuck_design_outline.txt")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let xyz: Vec<f64> = line
                    .split_whitespace()
                    .map(|word| word.parse().expect("a number"))
                    .collect();
                DVec3::new(xyz[0], xyz[1], xyz[2])
            })
            .collect();
        let corners = convex_corners(&pts).expect("the outline has volume");
        assert!(!corners.is_empty() && corners.len() <= pts.len());
        pts.sort_by(|a, b| {
            a.x.total_cmp(&b.x)
                .then(a.y.total_cmp(&b.y))
                .then(a.z.total_cmp(&b.z))
        });
        let eps = tolerance_of(&pts);
        pts.dedup_by(|a, b| (*a - *b).abs().max_element() <= eps);
        for k in 4..=pts.len().min(314) {
            let Some(faces) = carved_hull_faces(&pts[..k], eps) else {
                continue;
            };
            assert!(faces.len() <= 2 * k, "{k} points, {} faces", faces.len());
            let edges: BTreeSet<(usize, usize)> = faces.iter().flat_map(Face::edges).collect();
            assert_eq!(edges.len(), 3 * faces.len(), "{k} points: a repeated edge");
            for &(a, b) in &edges {
                assert!(edges.contains(&(b, a)), "{k} points: edge {a}-{b} is open");
            }
            assert_eq!(
                key(&faces),
                key(&rebuilt_map_hull_faces(&pts[..k], eps).expect("the same volume")),
                "{k} points: the face store gives other faces than the rebuilt map"
            );
        }
    }

    /// A box with points a rounding step below its top edges and a dimple: the faces the store
    /// builds are those of the rebuilt-map form, bit for bit, for every prefix of the sorted
    /// points.
    #[test]
    fn the_face_store_builds_the_faces_of_the_rebuilt_map_on_a_noisy_box() {
        let mut cloud = box_corners();
        let y = 2.0 - 2e-9;
        for x in [0.5, 1.0, 2.0, 3.0, 3.9, 3.99, 3.999] {
            cloud.push(DVec3::new(x, y, 0.0));
            cloud.push(DVec3::new(x, y, 6.0));
        }
        for z in [1.0, 3.0, 5.0] {
            cloud.push(DVec3::new(0.0, y, z));
            cloud.push(DVec3::new(4.0, y, z));
        }
        cloud.extend([
            DVec3::new(1.8, 2.0, 2.8),
            DVec3::new(2.2, 2.0, 2.8),
            DVec3::new(2.0, 1.7, 3.0),
        ]);
        let (pts, eps) = prepared(&cloud);
        // Small by construction: about 40 points, so each prefix is a hull of a few dozen faces.
        for k in 4..=pts.len() {
            let stored = carved_hull_faces(&pts[..k], eps);
            let rebuilt = rebuilt_map_hull_faces(&pts[..k], eps);
            assert_eq!(
                stored.as_deref().map(key),
                rebuilt.as_deref().map(key),
                "{k} points"
            );
        }
    }

    #[test]
    fn a_flat_or_non_finite_vertex_set_has_no_outline() {
        let flat = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(0.0, 0.0, 1.0),
            DVec3::new(1.0, 0.0, 1.0),
        ];
        assert!(design_outline(&flat).is_none());
        assert!(design_outline(&[]).is_none());
        let mut bad = box_corners();
        bad.push(DVec3::new(f64::NAN, 0.0, 0.0));
        assert!(design_outline(&bad).is_none());
    }

    /// A pyramid (4 by 6 base, apex 3 high) and the same stone with its apex cut off flat at
    /// height 2.5 by a tool: the carved mesh has a small square where the apex was.
    fn pyramid(apex_cut: bool) -> Vec<DVec3> {
        let mut out = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(4.0, 0.0, 0.0),
            DVec3::new(0.0, 0.0, 6.0),
            DVec3::new(4.0, 0.0, 6.0),
        ];
        if apex_cut {
            for (x, z) in [(1.8, 2.8), (2.2, 2.8), (2.2, 3.2), (1.8, 3.2)] {
                out.push(DVec3::new(x, 2.5, z));
            }
        } else {
            out.push(DVec3::new(2.0, 3.0, 3.0));
        }
        out
    }

    #[test]
    fn a_tool_that_removes_the_vertex_setting_the_height_gives_a_smaller_extent() {
        let flat = design_outline(&pyramid(false)).expect("flat outline");
        let carved = design_outline(&pyramid(true)).expect("carved outline");
        assert_eq!(flat.corners.len(), 5);
        assert_eq!(carved.corners.len(), 8);
        assert!((flat.extents.height - 3.0).abs() < 1e-12);
        assert!((carved.extents.height - 2.5).abs() < 1e-12);
        assert!(carved.extents.height < flat.extents.height);
        // The base still sets the horizontal extents.
        assert!((carved.extents.width_axis - flat.extents.width_axis).abs() < 1e-12);
        assert!((carved.extents.length_caliper - flat.extents.length_caliper).abs() < 1e-12);
    }

    #[test]
    fn a_groove_inside_the_outline_changes_nothing() {
        // Extra vertices strictly inside the hull (the rim of a dimple on the top face and
        // its floor) leave the corners and the extents alone.
        let mut cloud = box_corners();
        cloud.extend([
            DVec3::new(1.8, 2.0, 2.8),
            DVec3::new(2.2, 2.0, 2.8),
            DVec3::new(2.0, 1.7, 3.0),
        ]);
        let with_dimple = design_outline(&cloud).expect("outline");
        let plain = design_outline(&box_corners()).expect("outline");
        assert_eq!(with_dimple.corners, plain.corners);
        assert_eq!(with_dimple.extents, plain.extents);
    }

    /// A box with points a rounding step below its top edges and a dimple, as a carved mesh
    /// gives them.
    fn noisy_box() -> Vec<DVec3> {
        let mut cloud = box_corners();
        let y = 2.0 - 2e-9;
        for x in [
            0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 3.9, 3.98, 3.99, 3.995, 3.999,
        ] {
            cloud.push(DVec3::new(x, y, 0.0));
            cloud.push(DVec3::new(x, y, 6.0));
        }
        for z in [1.0, 2.0, 3.0, 4.0, 5.0] {
            cloud.push(DVec3::new(0.0, y, z));
            cloud.push(DVec3::new(4.0, y, z));
        }
        cloud.extend([
            DVec3::new(1.8, 2.0, 2.8),
            DVec3::new(2.2, 2.0, 2.8),
            DVec3::new(2.0, 1.7, 3.0),
        ]);
        cloud
    }

    /// The apex of a flat roof over the box, a hair above the top face: its facets meet the
    /// top at an angle under [`COPLANAR_ANGLE`].
    const FLAT_APEX: DVec3 = DVec3::new(2.0, 2.0 + 4e-5, 3.0);

    /// A vertex whose facets meet the others flatter than the coplanar angle is still a
    /// corner of the outline: it sticks out of the hull of the other corners by far more than
    /// the hull's tolerance, and the height is the stone's.
    #[test]
    fn a_vertex_whose_facets_meet_flatter_than_the_coplanar_angle_stays_in_the_outline() {
        let mut cloud = box_corners();
        cloud.push(FLAT_APEX);
        let outline = design_outline(&cloud).expect("outline");
        assert_eq!(outline.corners.len(), 9, "{:?}", outline.corners);
        assert!(
            outline.corners.contains(&FLAT_APEX),
            "the apex is a corner, bit for bit"
        );
        assert_eq!(outline.extents.height.to_bits(), (2.0_f64 + 4e-5).to_bits());
    }

    /// Whatever the corner test decides, every point lies within the hold slack of the
    /// hull of the returned corners.
    #[test]
    fn every_point_lies_within_the_slack_of_the_hull_of_the_corners() {
        let stuck: Vec<DVec3> = include_str!("testdata/stuck_design_outline.txt")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let xyz: Vec<f64> = line
                    .split_whitespace()
                    .map(|word| word.parse().expect("a number"))
                    .collect();
                DVec3::new(xyz[0], xyz[1], xyz[2])
            })
            .collect();
        let mut apex = box_corners();
        apex.push(FLAT_APEX);
        for (what, cloud) in [("stuck", stuck), ("noisy box", noisy_box()), ("apex", apex)] {
            let (pts, eps) = prepared(&cloud);
            let corners = convex_corners(&cloud).expect("a hull");
            let faces = super::super::hull_faces(&corners, eps).expect("the corners have volume");
            for face in &faces {
                for &p in &pts {
                    let height = face.n.dot(p) - face.d;
                    assert!(height <= HOLD_SLACK * eps, "{what}: a point {height} above");
                }
            }
        }
    }

    /// `sticking_out` names the one point a hull of the other corners leaves out, none
    /// when the corners hold all, and `None` when they span no volume.
    #[test]
    fn sticking_out_names_the_point_the_corner_hull_leaves_out() {
        let (pts, eps) = prepared(&box_corners());
        assert_eq!(pts.len(), 8);
        let all: BTreeSet<usize> = (0..8).collect();
        assert_eq!(sticking_out(&pts, &all, eps), Some(BTreeSet::new()));
        for left_out in 0..8 {
            let mut seven = all.clone();
            seven.remove(&left_out);
            assert_eq!(
                sticking_out(&pts, &seven, eps),
                Some(BTreeSet::from([left_out]))
            );
        }
        assert_eq!(sticking_out(&pts, &BTreeSet::from([0, 1, 2]), eps), None);
    }

    #[test]
    fn points_on_the_top_edges_a_rounding_step_below_the_corners_are_not_corners() {
        // What a carved mesh gives: the exact corners from the untouched side polygons, and
        // on the top edges the points where the tool's tessellation planes cut the top
        // polygon, snapped a few 1e-9 below the top plane, some very close to a corner. The
        // hull's triangles through a close pair are tilted by far more than the rounding,
        // which the corner test must not read as extra planes through the edge points.
        let cloud = noisy_box();
        let outline = design_outline(&cloud).expect("outline");
        assert_eq!(outline.corners.len(), 8, "{:?}", outline.corners);
        assert_eq!(bits(&outline.corners), bits(&box_corners()));
        assert_eq!(
            outline.extents,
            design_outline(&box_corners()).expect("outline").extents
        );
    }
}
