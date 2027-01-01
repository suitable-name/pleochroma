//! Mesh of a stone carved by convex tools: `P \ (T1 u T2 u ..)`.
//!
//! The kernel's exact tools ([`ToolPrimitive`]) are tessellated into convex
//! polytopes `T~` (half-space lists). Because every `T~` is convex, "the part of
//! a convex polygon `A` outside `T~`" decomposes exactly into the convex
//! pieces `A n h1 n .. n h(k-1) n !hk`, each by one Sutherland-Hodgman clip, so
//! the whole construction needs no polygon-with-holes machinery:
//!
//! * the rings of the planar mesh are cut into the pieces outside every tool;
//! * each face of each `T~` is clipped to `P`, cut into the pieces outside every
//!   *other* tool, and reversed so it faces out of the stone.
//!
//! Edge visibility is tracked **by construction** rather than recovered from
//! endpoint coordinates afterwards. A cut edge created along plane `hk` is the
//! seam to the neighbouring pieces of the same facet except where the
//! neighbour is the removed tool volume, i.e. the part of the edge that lies in
//! `T~` itself; that part is found by clipping the edge against the later
//! planes. This is robust against the T-junctions the decomposition produces,
//! where an endpoint-keyed lookup would see an edge matched by several
//! fragments (or none).
//!
//! Only pieces that were actually cut have their vertices snapped to a
//! `1e-9 W` grid; rings and tool faces nothing touched keep their exact
//! `DVec3`s.

use std::collections::BTreeSet;

use glam::{DVec3, Vec3};

use super::{
    mesh::TOOL_SEGMENTS,
    types::{SolidIncompleteReason, SolidMesh, SolidStatus},
    vertices::dedup_planes,
};
use crate::{
    cast::f64_to_f32,
    geometry::tool::{PreparedTool, ToolPrimitive},
};

mod tessellation;

use tessellation::Polytope;
pub use tessellation::ToolBounds;
pub(super) use tessellation::{bounds, polytope};

type Plane = (DVec3, f64);

/// Pieces whose area is below this fraction of `W^2` are dropped after
/// snapping: at that size the snap noise exceeds the piece and its winding is
/// meaningless, while the volume it carries is below `1e-10 W^3`.
const MIN_PIECE_AREA: f64 = 1e-10;

/// Snap grid as a fraction of the stone's bounding-box width `W`.
const SNAP_GRID: f64 = 1e-9;

/// Whether a polygon edge is drawn; see [`SolidMesh::edge_visible`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    /// Inside one facet: a seam of the decomposition or between two
    /// tessellation planes of one tool.
    Hidden,
    /// Between two different facets.
    Visible,
    /// Freshly cut along a tool plane; resolved into hidden/visible runs by
    /// [`Poly::resolve_cuts`] once the later planes are known.
    Cut,
}

/// A convex polygon with a visibility flag per edge `i -> i + 1`.
#[derive(Debug, Clone)]
struct Poly {
    v: Vec<DVec3>,
    e: Vec<Edge>,
    /// A vertex was created by clipping, so the polygon is snapped at the end.
    touched: bool,
}

impl Poly {
    fn new(v: Vec<DVec3>, edge: Edge) -> Self {
        let e = vec![edge; v.len()];
        Self {
            v,
            e,
            touched: false,
        }
    }

    fn vector_area(&self) -> DVec3 {
        let p0 = self.v[0];
        let mut s = DVec3::ZERO;
        for w in self.v[1..].windows(2) {
            s += (w[0] - p0).cross(w[1] - p0);
        }
        0.5 * s
    }

    /// Drops consecutive coincident vertices. The surviving vertex keeps the
    /// flag of the edge that actually leaves it.
    fn normalise(&mut self) {
        let mut v: Vec<DVec3> = Vec::with_capacity(self.v.len());
        let mut e: Vec<Edge> = Vec::with_capacity(self.v.len());
        for (&p, &f) in self.v.iter().zip(&self.e) {
            if v.last() == Some(&p) {
                if let Some(last) = e.last_mut() {
                    *last = f;
                }
            } else {
                v.push(p);
                e.push(f);
            }
        }
        while v.len() > 1 && v.first() == v.last() {
            v.pop();
            e.pop();
        }
        self.v = v;
        self.e = e;
    }

    fn snap(&mut self, grid: f64) {
        let s = |x: f64| (x / grid).round() * grid;
        for p in &mut self.v {
            *p = DVec3::new(s(p.x), s(p.y), s(p.z));
        }
    }

    /// Sutherland-Hodgman against `normal . x <= offset`; edges created along the plane
    /// get the flag `cut`. `None` when fewer than three vertices survive.
    ///
    /// The intersection is always computed from the edge's own start vertex, and
    /// the remainder's clip against `(n, m)` and the piece's against `(-n, -m)`
    /// see exactly negated distances, so both sides of a cut get bit-identical
    /// points.
    fn clip(&self, normal: DVec3, offset: f64, cut: Edge) -> Option<Self> {
        let len = self.v.len();
        let dist: Vec<f64> = self
            .v
            .iter()
            .map(|&vertex| normal.dot(vertex) - offset)
            .collect();
        if dist.iter().all(|&value| value <= 0.0) {
            return Some(self.clone());
        }
        let mut verts = Vec::with_capacity(len + 2);
        let mut edges = Vec::with_capacity(len + 2);
        let mut touched = self.touched;
        for i in 0..len {
            let j = (i + 1) % len;
            let (da, db) = (dist[i], dist[j]);
            let cross = || self.v[i] + (self.v[j] - self.v[i]) * (da / (da - db));
            if da <= 0.0 {
                verts.push(self.v[i]);
                edges.push(self.e[i]);
                if db > 0.0 {
                    verts.push(cross());
                    edges.push(cut);
                    touched = true;
                }
            } else if db <= 0.0 {
                verts.push(cross());
                edges.push(self.e[i]);
                touched = true;
            }
        }
        if verts.len() < 3 {
            return None;
        }
        let mut out = Self {
            v: verts,
            e: edges,
            touched,
        };
        out.normalise();
        (out.v.len() >= 3).then_some(out)
    }

    /// [`Poly::clip`] by value: a polygon with every vertex inside is returned
    /// as it is, without the distance vector and the copy.
    fn clip_owned(self, normal: DVec3, offset: f64, cut: Edge) -> Option<Self> {
        if all_inside(&self.v, normal, offset) {
            Some(self)
        } else {
            self.clip(normal, offset, cut)
        }
    }

    /// Replaces every [`Edge::Cut`] by hidden/visible runs: the part of the
    /// edge inside the later planes' polytope is where the neighbour across it
    /// is the removed volume (so a different facet); the rest borders another
    /// piece of the same facet.
    fn resolve_cuts(&mut self, later: &[Plane]) {
        if !self.e.contains(&Edge::Cut) {
            return;
        }
        let len = self.v.len();
        let mut verts = Vec::with_capacity(len + 2);
        let mut edges = Vec::with_capacity(len + 2);
        for i in 0..len {
            let (p, q) = (self.v[i], self.v[(i + 1) % len]);
            verts.push(p);
            if self.e[i] != Edge::Cut {
                edges.push(self.e[i]);
                continue;
            }
            let (t0, t1) = visible_interval(p, q, later);
            if t0 < t1 {
                if t0 > 0.0 {
                    edges.push(Edge::Hidden);
                    verts.push(p + (q - p) * t0);
                }
                edges.push(Edge::Visible);
                if t1 < 1.0 {
                    verts.push(p + (q - p) * t1);
                    edges.push(Edge::Hidden);
                }
            } else {
                edges.push(Edge::Hidden);
            }
        }
        self.v = verts;
        self.e = edges;
        self.normalise();
    }

    fn reversed(&self) -> Self {
        let count = self.v.len();
        let v: Vec<DVec3> = self.v.iter().rev().copied().collect();
        // Reversed edge `i -> i + 1` is the old edge between the same vertices.
        let e: Vec<Edge> = (0..count)
            .map(|i| self.e[(2 * count - 2 - i) % count])
            .collect();
        Self {
            v,
            e,
            touched: self.touched,
        }
    }
}

/// The parameter range of segment `p -> q` lying inside every plane, empty
/// (`t0 >= t1`) when none does.
fn visible_interval(p: DVec3, q: DVec3, planes: &[Plane]) -> (f64, f64) {
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for &(normal, offset) in planes {
        let dp = normal.dot(p) - offset;
        let dq = normal.dot(q) - offset;
        if dp <= 0.0 && dq <= 0.0 {
            continue;
        }
        if dp > 0.0 && dq > 0.0 {
            return (1.0, 0.0);
        }
        let crossing = dp / (dp - dq);
        if dp > 0.0 {
            t0 = t0.max(crossing);
        } else {
            t1 = t1.min(crossing);
        }
    }
    (t0, t1)
}

/// Who owns a polygon lying in a plane of the tool it is split against.
#[derive(Debug, Clone, Copy)]
enum Tie {
    /// A facet of the stone: against a tool plane of the same orientation the tool lies
    /// behind the facet, inside the stone, and the polygon is the opening of its pocket
    /// (removed); against the opposite orientation the tool lies in front of the stone
    /// and touches it only (kept).
    Facet,
    /// A face of another tool: against a plane of the opposite orientation the two
    /// tools touch face to face and the polygon is interior to their union (removed);
    /// against the same orientation both faces bound the union and the tool with the
    /// lower index keeps its face (`keep_same`).
    Tool { keep_same: bool },
}

/// The polygon's outward normal, the distance within which it counts as lying in a
/// plane, and the [`Tie`] rule.
#[derive(Debug, Clone, Copy)]
struct Coplanar {
    normal: DVec3,
    tol: f64,
    tie: Tie,
}

impl Coplanar {
    /// `Some(outside)` when every vertex lies within `tol` of the plane
    /// `plane_normal . x = plane_offset`: whether the polygon then counts as outside that
    /// tool plane. `None` otherwise.
    fn outside(&self, verts: &[DVec3], plane_normal: DVec3, plane_offset: f64) -> Option<bool> {
        if !verts
            .iter()
            .all(|&p| (plane_normal.dot(p) - plane_offset).abs() <= self.tol)
        {
            return None;
        }
        let same = plane_normal.dot(self.normal) > 0.0;
        Some(match self.tie {
            Tie::Facet => !same,
            Tie::Tool { keep_same } => same && keep_same,
        })
    }
}

/// The convex pieces of `poly` outside the convex polytope: `poly n h1 n .. n
/// h(k-1) n !hk` for `k = 1..m`, disjoint, their union `poly \ T~`.
///
/// A polygon wholly outside one plane is returned as is (this is also what
/// keeps an untouched ring's exact vertices). A polygon lying in a plane is
/// classified by `coplanar` instead of by the sign of rounding noise.
fn split_outside(poly: Poly, tool: &Polytope, coplanar: Coplanar) -> Vec<Poly> {
    for &(normal, offset) in &tool.planes {
        let apart = coplanar
            .outside(&poly.v, normal, offset)
            .unwrap_or_else(|| poly.v.iter().all(|&p| normal.dot(p) - offset > 0.0));
        if apart {
            return vec![poly];
        }
    }
    let mut out = Vec::new();
    let mut rem = poly;
    for (k, &(normal, offset)) in tool.planes.iter().enumerate() {
        if let Some(outside) = coplanar.outside(&rem.v, normal, offset) {
            if outside {
                out.push(rem);
                return out;
            }
            continue;
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &p in &rem.v {
            let d = normal.dot(p) - offset;
            lo = lo.min(d);
            hi = hi.max(d);
        }
        if hi <= 0.0 {
            continue;
        }
        if lo >= 0.0 {
            out.push(rem);
            return out;
        }
        if let Some(mut piece) = rem.clip(-normal, -offset, Edge::Cut) {
            piece.resolve_cuts(&tool.planes[k + 1..]);
            out.push(piece);
        }
        match rem.clip(normal, offset, Edge::Hidden) {
            Some(rest) => rem = rest,
            None => return out,
        }
    }
    out
}

/// Faces of the polytope (one per plane that has area), wound counter-clockwise
/// about the outward normal.
///
/// Each is a large square in the plane clipped by every other plane, which is
/// exact for a convex region and needs no adjacency data.
fn faces(pt: &Polytope) -> Vec<Poly> {
    let big = 4.0 * pt.radius;
    let min_area = 1e-14 * pt.radius * pt.radius;
    let mut out = Vec::new();
    for (i, &(normal, offset)) in pt.planes.iter().enumerate() {
        let tangent = normal.any_orthonormal_vector();
        let bitangent = normal.cross(tangent);
        let foot = pt.centre + normal * (offset - normal.dot(pt.centre));
        // `tangent x bitangent = normal`, so this order is counter-clockwise about `normal`.
        let mut poly = Poly::new(
            vec![
                foot - tangent * big - bitangent * big,
                foot + tangent * big - bitangent * big,
                foot + tangent * big + bitangent * big,
                foot - tangent * big + bitangent * big,
            ],
            Edge::Hidden,
        );
        // Bounding sphere of the current polygon: a plane it lies well inside of
        // cannot clip it, so the per-vertex test is skipped.
        let mut sphere = bounding_sphere(&poly.v);
        let mut alive = true;
        for (j, &(n2, m2)) in pt.planes.iter().enumerate() {
            if j == i || n2.dot(sphere.0) - m2 + sphere.1 < -1e-9 * pt.radius {
                continue;
            }
            if all_inside(&poly.v, n2, m2) {
                continue;
            }
            if let Some(clipped) = poly.clip(n2, m2, Edge::Hidden) {
                poly = clipped;
                sphere = bounding_sphere(&poly.v);
            } else {
                alive = false;
                break;
            }
        }
        if alive && poly.vector_area().length() > min_area {
            // Generated geometry, not a stone vertex: nothing to keep exact.
            poly.touched = false;
            out.push(poly);
        }
    }
    out
}

/// Centre (the mean of the vertices) and radius (the largest distance from the
/// centre to a vertex) of a sphere containing the polygon `v`.
fn bounding_sphere(v: &[DVec3]) -> (DVec3, f64) {
    let centre = centroid(v);
    let reach = v
        .iter()
        .map(|&p| (p - centre).length())
        .fold(0.0_f64, f64::max);
    (centre, reach)
}

/// Whether every vertex of `v` satisfies `n . x <= m`.
fn all_inside(v: &[DVec3], n: DVec3, m: f64) -> bool {
    v.iter().all(|&p| n.dot(p) - m <= 0.0)
}

/// Volume of the tessellated tool (test support: it is the "constant" a
/// dimple's removed volume is compared against).
#[cfg(test)]
pub(super) fn polytope_volume(tool: &ToolPrimitive, segments: usize) -> f64 {
    let Some(pt) = polytope(tool, segments) else {
        return 0.0;
    };
    let mut acc = 0.0;
    for face in faces(&pt) {
        acc += (face.v[0] - pt.centre).dot(face.vector_area());
    }
    acc / 3.0
}

fn centroid(v: &[DVec3]) -> DVec3 {
    v.iter().copied().sum::<DVec3>() / v.len() as f64
}

/// Appends one ring and its centroid fan the way `build_solid_mesh` does.
///
/// # Errors
///
/// A vertex count or index that no longer fits the `u32` index buffer is a
/// [`SolidIncompleteReason::ResourceLimit`]; nothing is pushed then.
fn push_ring(
    out: &mut SolidMesh,
    facet: usize,
    ring: Vec<DVec3>,
    centre: DVec3,
    normal: DVec3,
) -> Result<(), SolidIncompleteReason> {
    let (base, k) = ring_indices(out.positions.len(), ring.len())?;
    out.positions.push(centre);
    out.normals.push(normal);
    out.facet_id.push(facet);
    for &v in &ring {
        out.positions.push(v);
        out.normals.push(normal);
        out.facet_id.push(facet);
    }
    for e in 0..k {
        out.indices.push(base);
        out.indices.push(base + 1 + e);
        out.indices.push(base + 1 + (e + 1) % k);
    }
    out.rings.push((facet, ring));
    Ok(())
}

/// The `u32` first index and ring length of a ring of `ring_len` vertices appended to a mesh
/// of `vertex_count` vertices (the centre comes first), or the resource limit when the last
/// index of the ring does not fit `u32`.
fn ring_indices(vertex_count: usize, ring_len: usize) -> Result<(u32, u32), SolidIncompleteReason> {
    let limit = SolidIncompleteReason::ResourceLimit;
    let base = u32::try_from(vertex_count).map_err(|_| limit)?;
    let k = u32::try_from(ring_len).map_err(|_| limit)?;
    base.checked_add(1)
        .and_then(|first| first.checked_add(k))
        .ok_or(limit)?;
    Ok((base, k))
}

/// What the two passes of [`build`] collect: the mesh and the per-piece data that runs
/// parallel to its rings.
struct Collected {
    out: SolidMesh,
    piece_normals: Vec<DVec3>,
    edge_visible: Vec<Vec<bool>>,
}

/// The fixed inputs of one carve, shared by both passes.
struct Carve<'a> {
    planes: &'a [Plane],
    /// The stone's planes with duplicates removed.
    stone_planes: Vec<Plane>,
    tools: Vec<Option<PreparedTool>>,
    polytopes: Vec<Option<Polytope>>,
    grid: f64,
    min_area: f64,
}

/// The per-edge visibility flags of a piece.
fn visible_flags(piece: &Poly) -> Vec<bool> {
    piece.e.iter().map(|&flag| flag == Edge::Visible).collect()
}

impl Carve<'_> {
    /// Snaps a piece that was cut, and drops it when it is too small to matter.
    fn finalise(&self, mut piece: Poly) -> Option<Poly> {
        if piece.touched {
            piece.snap(self.grid);
            piece.normalise();
        }
        (piece.v.len() >= 3 && piece.vector_area().length() >= self.min_area).then_some(piece)
    }

    /// Flat facets: the pieces of each ring outside every tool.
    fn flat_facets(
        &self,
        mesh: &SolidMesh,
        col: &mut Collected,
    ) -> Result<(), SolidIncompleteReason> {
        let mut base = 0usize;
        for (facet, ring) in &mesh.rings {
            let normal = mesh.normals[base];
            let fan_centre = mesh.positions[base];
            base += 1 + ring.len();
            // The facet's own offset, not one vertex's reading of it: a vertex may sit off its
            // face by up to `EPS_FACE`, which would skew the bounding-sphere reject below.
            let offset = self.planes[*facet].1;
            let mut pieces = vec![Poly::new(ring.clone(), Edge::Visible)];
            for pt in self.polytopes.iter().flatten() {
                // The ring lies in its plane, so a plane that misses the bounding
                // sphere misses the tool; skipping also keeps round-off away.
                if (normal.dot(pt.centre) - offset).abs() > pt.radius {
                    continue;
                }
                let coplanar = Coplanar {
                    normal,
                    tol: self.grid,
                    tie: Tie::Facet,
                };
                pieces = pieces
                    .into_iter()
                    .flat_map(|piece| split_outside(piece, pt, coplanar))
                    .collect();
            }
            if pieces.len() == 1 && !pieces[0].touched {
                // Untouched: the planar mesh's own ring and fan centre, bit for bit.
                col.edge_visible.push(vec![true; ring.len()]);
                col.piece_normals.push(normal);
                push_ring(&mut col.out, *facet, ring.clone(), fan_centre, normal)?;
                continue;
            }
            for piece in pieces.into_iter().filter_map(|piece| self.finalise(piece)) {
                col.edge_visible.push(visible_flags(&piece));
                col.piece_normals.push(normal);
                let centre = centroid(&piece.v);
                push_ring(&mut col.out, *facet, piece.v, centre, normal)?;
            }
        }
        Ok(())
    }

    /// Tool surfaces inside the stone, facing out of it.
    fn tool_surfaces(&self, col: &mut Collected) -> Result<(), SolidIncompleteReason> {
        for (k, pt) in self.polytopes.iter().enumerate() {
            let Some(pt) = pt else { continue };
            if self
                .stone_planes
                .iter()
                .any(|&(normal, offset)| normal.dot(pt.centre) - offset > pt.radius)
            {
                continue;
            }
            let facet = self.planes.len() + k;
            for face in faces(pt) {
                self.carve_face(face, k, pt, facet, col)?;
            }
        }
        Ok(())
    }

    /// One face of tool `k`: clipped to the stone, cut by every other tool, reversed.
    fn carve_face(
        &self,
        face: Poly,
        k: usize,
        pt: &Polytope,
        facet: usize,
        col: &mut Collected,
    ) -> Result<(), SolidIncompleteReason> {
        // A face lying in a plane of the stone is not a surface of the carved stone:
        // the tool's cap there is the opening of a pocket, or the tool only touches.
        if self.stone_planes.iter().any(|&(normal, offset)| {
            face.v
                .iter()
                .all(|&p| (normal.dot(p) - offset).abs() <= self.grid)
        }) {
            return Ok(());
        }
        let face_normal = face.vector_area().normalize_or_zero();
        // Clip to P, then keep what lies outside every other tool.
        let mut inside_p = Some(face);
        for &(normal, offset) in &self.stone_planes {
            if normal.dot(pt.centre) - offset < -pt.radius {
                continue;
            }
            inside_p = inside_p.and_then(|piece| piece.clip_owned(normal, offset, Edge::Visible));
        }
        let Some(inside_p) = inside_p else {
            return Ok(());
        };
        let mut pieces = vec![inside_p];
        for (j, other) in self.polytopes.iter().enumerate() {
            let Some(other) = other else { continue };
            if j == k || (other.centre - pt.centre).length() > other.radius + pt.radius {
                continue;
            }
            let coplanar = Coplanar {
                normal: face_normal,
                tol: self.grid,
                tie: Tie::Tool { keep_same: k < j },
            };
            pieces = pieces
                .into_iter()
                .flat_map(|piece| split_outside(piece, other, coplanar))
                .collect();
        }
        for piece in pieces.into_iter().filter_map(|piece| self.finalise(piece)) {
            let piece = piece.reversed();
            let centre = centroid(&piece.v);
            // The centroid is narrowed to f32 for the tool's normal query, the GPU/storage
            // precision.
            let at = Vec3::new(
                f64_to_f32(centre.x),
                f64_to_f32(centre.y),
                f64_to_f32(centre.z),
            );
            let Some(tool) = &self.tools[k] else { continue };
            let tool_normal = tool.outward_normal(at);
            // The tool's outward normal points into the stone's material.
            let normal = -DVec3::new(
                f64::from(tool_normal.x),
                f64::from(tool_normal.y),
                f64::from(tool_normal.z),
            );
            col.edge_visible.push(visible_flags(&piece));
            col.piece_normals.push(normal);
            push_ring(&mut col.out, facet, piece.v, centre, normal)?;
        }
        Ok(())
    }
}

/// The status of the collected mesh: closed when it encloses a positive volume.
fn finish(col: Collected) -> (SolidStatus, Option<f64>) {
    let Collected {
        mut out,
        piece_normals,
        edge_visible,
    } = col;
    out.piece_normals = Some(piece_normals);
    out.edge_visible = Some(edge_visible);
    let volume = super::mesh::mesh_volume(&out);
    if volume.is_finite() && volume > 0.0 {
        (SolidStatus::Closed(out), Some(volume))
    } else {
        let corners: BTreeSet<[u64; 3]> = out
            .rings
            .iter()
            .flat_map(|(_, ring)| ring.iter())
            .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
            .collect();
        let status = SolidStatus::Degenerate {
            vertex_count: corners.len(),
            volume: volume.is_finite().then_some(volume),
        };
        (status, None)
    }
}

/// Builds the carved mesh from the closed planar `mesh` of `planes`.
pub(super) fn build(
    planes: &[Plane],
    tools: &[ToolPrimitive],
    mesh: &SolidMesh,
) -> (SolidStatus, Option<f64>) {
    #[cfg(any(test, feature = "solid-build-probe"))]
    if super::build_probe::observes(planes) {
        super::build_probe::record(|counts| counts.carves += 1);
    }
    // An exact repeat of an earlier tool adds no volume and would put every face of
    // the pair on the other's planes; the first one stands.
    let polytopes: Vec<Option<Polytope>> = tools
        .iter()
        .enumerate()
        .map(|(index, tool)| {
            if tools[..index].contains(tool) {
                None
            } else {
                polytope(tool, TOOL_SEGMENTS)
            }
        })
        .collect();

    let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    for &point in &mesh.positions {
        lo = lo.min(point);
        hi = hi.max(point);
    }
    let width = (hi - lo).max_element();
    let carve = Carve {
        planes,
        stone_planes: dedup_planes(planes),
        tools: tools
            .iter()
            .zip(&polytopes)
            .map(|(&tool, polytope)| polytope.as_ref().map(|_| PreparedTool::new(tool)))
            .collect(),
        polytopes,
        grid: SNAP_GRID * width,
        min_area: MIN_PIECE_AREA * width * width,
    };

    let mut col = Collected {
        out: SolidMesh::default(),
        piece_normals: Vec::new(),
        edge_visible: Vec::new(),
    };
    if let Err(reason) = carve
        .flat_facets(mesh, &mut col)
        .and_then(|()| carve.tool_surfaces(&mut col))
    {
        return (SolidStatus::Incomplete { reason }, None);
    }
    finish(col)
}

#[cfg(test)]
mod face_clip_tests;
