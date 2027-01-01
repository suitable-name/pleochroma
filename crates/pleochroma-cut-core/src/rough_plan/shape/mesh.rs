//! A rough given as a closed triangle mesh, which may be non-convex.
//!
//! The planner's rough model is a convex polytope. A scanned rough with a notch or a
//! hollow is not, and planning inside its convex hull would place stones in air. A
//! [`RoughMesh`] is the exact solid: the hull still bounds the planner's grid and region
//! (so convex roughs are untouched), and the mesh is consulted only to REJECT or SHRINK a
//! placement that reaches into material that is not there.
//!
//! Everything here is in millimetres in the rough frame (bounding box at the origin, see
//! [`import_mesh`](super::hull::import_mesh)) and deterministic: ordered maps and sorted
//! vectors only, the IEEE total order, fixed ray directions, triangles in file order.
//!
//! The module is split by job: `build` turns raw points and triangles into a checked
//! solid, `repair` mends its small defects, `geometry` holds the BVH and the ray, box and
//! triangle predicates, `intersect` finds a surface that crosses itself, `inclusion` adds
//! shells inside the rough, `blockers` chooses the rows the cutting-plane fit takes, `ray`
//! answers a ray's first hit, `volume` gives the material inside cut planes, and
//! `triangulate` the display of a cut face.
//!
//! # The predicate
//!
//! A convex body P lies in the solid M exactly when no triangle of M meets the interior of
//! P and one interior point of P (its centroid) is inside M: M's boundary is a closed
//! surface, so P cannot be partly in and partly out without the surface crossing it. A
//! stone also keeps a clearance `inset` (skin plus allowance) from the surface, which the
//! queries apply by inflating the body, never the mesh. The inflation is exact for a box
//! and, for a polytope, shifts every plane outward, which contains the true offset body:
//! it can only reject too much, never accept a stone that touches the clearance.
//!
//! Touching is not meeting: the body is shrunk by [`RoughMesh::eps`] first, so a stone
//! that rests exactly on the clearance (the LP puts it there, to within its own
//! `1e-9 (1 + |m|)` tolerance) is clear.
//!
//! # Hollow roughs
//!
//! A rough with a cavity is the outer surface plus one more closed surface for the
//! cavity. [`RoughMesh::new`] groups the triangles into closed shells (sets that share
//! edges) and turns each by its nesting: a body's normals point out of the material, a
//! cavity's point into the void, whichever way the file wound them. The volume is then the
//! bodies less the cavities.
//!
//! # Small defects and self-intersection
//!
//! [`RoughMesh::new`] checks that the mesh is a closed, consistently oriented manifold. A
//! mesh that is not gets one chance (the `repair` module): a coarser weld for hair-wide gaps,
//! turning the faces that run the wrong way, and filling a small hole. What was done is in
//! [`RoughMesh::repair_note`]. A closed, consistently wound mesh is never touched.
//!
//! A self-intersecting scan has no well-defined inside; the parity test would answer wrongly
//! near the crossing. [`RoughMesh::new`] therefore looks for triangles that cross (the
//! `intersect` module) and returns [`MeshError::SelfIntersecting`], naming where, so the
//! import falls back to the convex outline. Shells that cross one another are the same
//! defect. Surfaces that only touch (a corner, or a vertex resting on a face) are not
//! crossing, and two surfaces that overlap in one plane are.
//!
//! # Inclusions
//!
//! An inclusion (a crack, a feather, a crystal of another mineral) is material you hold and
//! pay for, where no stone may go. For placement it is a cavity: a second closed shell inside
//! the outer one. [`RoughMesh::with_inclusions`] adds such shells (the `inclusion` module),
//! and the mesh then remembers which shells they are, so the weight and the yield can count
//! them as material ([`RoughMesh::gross_volume`]) while [`RoughMesh::volume`] stays the
//! volume stones can use.

use std::fmt;

use glam::DVec3;

mod blockers;
mod build;
mod geometry;
mod inclusion;
mod intersect;
mod ray;
mod repair;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_defects;
#[cfg(test)]
mod tests_queries;
#[cfg(test)]
mod tests_timing_bytes;
#[cfg(test)]
mod tests_triangulate;
mod triangulate;
mod volume;

use build::{
    check_closed, compact, drop_degenerate, orient_shells, signed_volume, split_flat_triangles,
    weld,
};
use geometry::{
    bounds_of, build_bvh, clip_halfspace, ray_meets_box, ray_meets_triangle, saturating_i64,
    triangle_meets_box,
};
use intersect::first_self_intersections_in;
pub use ray::RayHit;
use repair::repair;

/// The most triangles a mesh may have.
///
/// The planner asks the mesh for every candidate piece, and planning time grows with the triangle
/// count (about 50 s at this limit for a smooth pebble scan on 16 threads), so a finer scan has to
/// be decimated first.
pub const MAX_MESH_TRIANGLES: usize = 200_000;

/// Vertices closer than this fraction of the mesh's size are one vertex.
const WELD_FRACTION: f64 = 1e-7;
/// A triangle whose doubled area is below this fraction of the squared size is dropped.
const MIN_AREA_FRACTION: f64 = 1e-14;
/// Smallest volume, as a fraction of the cubed size, a mesh may enclose.
const MIN_VOLUME_FRACTION: f64 = 1e-12;
/// The shrink applied to a query body, as a fraction of the mesh's size.
const EPS_FRACTION: f64 = 1e-7;
/// The least distance along a ray that counts as a further hit, as a fraction of the diagonal of
/// the mesh's bounding box (see [`RoughMesh::ray_eps`]).
const RAY_EPS_FRACTION: f64 = 1e-7;
/// How far a cut plane is moved outward before volumes are taken, as a fraction of the
/// mesh's size. A vertex exactly on a cut then counts as inside, which is the volume of a
/// plane `1e-10` of the size further out: the volume is continuous in the plane, and the
/// shift makes every coincidence (a cut along a face of the mesh) generic.
const CUT_SHIFT_FRACTION: f64 = 1e-10;
/// How many crossing triangle pairs the self-intersection check looks for before it stops.
const INTERSECTION_LIMIT: usize = 16;
/// Triangles per BVH leaf.
const LEAF_SIZE: usize = 4;
/// Capacity of the in-place traversal stack: the median split halves every node, so a tree
/// of at most `u32::MAX` triangles is at most `u32::BITS + 1` levels deep, far below 128.
/// A deeper tree is still walked completely (the traversal spills to the heap), never
/// silently cut short. (`geometry::walk` is the one traversal.)
const STACK: usize = 128;
/// The deepest level a BVH built by `geometry::build_bvh` can reach: a node of `n > LEAF_SIZE`
/// triangles has children of at most `ceil(n / 2)`, and `n` fits `u32`.
const MAX_BVH_DEPTH: usize = u32::BITS as usize + 1;
const _: () = assert!(MAX_BVH_DEPTH < STACK);

#[cfg(test)]
thread_local! {
    /// The rays [`RoughMesh::contains_point`] cast on this thread (a test probe).
    static RAYS_CAST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The fixed ray directions of the inside test. Irrational ratios keep a ray from running
/// along the edges and through the vertices of a mesh with round coordinates.
const RAY_DIRECTIONS: [DVec3; 3] = [
    DVec3::new(1.0, 1.414_7, 1.732_050_807_568_877),
    DVec3::new(-0.618_033_988_749_895, 1.0, 2.236_067_977_499_79),
    DVec3::new(2.645_751_311_064_591, -1.0, 0.577_350_269_189_626),
];

/// Why a triangle mesh is not a usable rough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshError {
    /// There are no faces.
    NoFaces,
    /// This face (0-based, in the order given) names a vertex that does not exist, or one
    /// that is not finite.
    BadFace(usize),
    /// Some edge belongs to one triangle only: the surface has a hole.
    Open,
    /// Some edge belongs to more than two triangles.
    NonManifold,
    /// Two triangles that share an edge run along it in the same direction: the faces are
    /// not consistently wound.
    Inconsistent,
    /// The mesh has this many triangles, more than [`MAX_MESH_TRIANGLES`].
    TooManyTriangles(usize),
    /// Every triangle has no area, or the mesh encloses no volume.
    Degenerate,
    /// The surface passes through itself: `count` pairs of triangles cross (the search stops
    /// at 16), the first near `first_at`, the centre of one of them in hundredths of a
    /// millimetre in the frame of the points given to [`RoughMesh::new`].
    SelfIntersecting {
        /// The crossing pairs found, at most 16.
        count: usize,
        /// Where the first one is, `x`, `y`, `z` in 0.01 mm.
        first_at: [i64; 3],
    },
    /// Inclusion `n` (0-based, in the order given) is not inside the rough's material: it
    /// lies outside the rough, in a hollow, or inside another inclusion.
    InclusionOutside(usize),
    /// The surface of inclusion `n` (0-based, in the order given) crosses the rough's
    /// surface.
    InclusionReachesSurface(usize),
    /// Two inclusions cross each other, or one lies inside the other.
    InclusionsOverlap,
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NoFaces => write!(f, "the mesh has no faces"),
            Self::BadFace(i) => write!(f, "face {} names a missing or invalid vertex", i + 1),
            Self::Open => write!(f, "the mesh surface has a hole (an edge with one face)"),
            Self::NonManifold => write!(f, "the mesh has an edge shared by more than two faces"),
            Self::Inconsistent => write!(f, "the mesh faces are not consistently wound"),
            Self::TooManyTriangles(n) => write!(
                f,
                "the mesh has {n} triangles; at most {MAX_MESH_TRIANGLES} are supported, so \
                 simplify the mesh first"
            ),
            Self::Degenerate => write!(f, "the mesh encloses no volume"),
            Self::SelfIntersecting { count, first_at } => {
                let [x, y, z] = first_at.map(|v| v as f64 / 100.0);
                let more = if count >= INTERSECTION_LIMIT {
                    "at least "
                } else {
                    ""
                };
                let places = if count == 1 { "place" } else { "places" };
                write!(
                    f,
                    "the mesh crosses itself in {more}{count} {places}, the first near \
                     x {x:.2}, y {y:.2}, z {z:.2} mm"
                )
            }
            Self::InclusionOutside(_) => write!(
                f,
                "the inclusion is not inside the rough's material (it lies outside the rough, \
                 in a hollow, or inside another inclusion)"
            ),
            Self::InclusionReachesSurface(_) => write!(
                f,
                "an inclusion that reaches the surface must be cut away: model it as a notch in \
                 the rough's own mesh"
            ),
            Self::InclusionsOverlap => write!(
                f,
                "the inclusions cross each other, or one lies inside another"
            ),
        }
    }
}

impl std::error::Error for MeshError {}

/// How the solid meets a box (see [`RoughMesh::box_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxState {
    /// The box, with its clearance, lies in the material.
    Clear,
    /// The box lies in air: the surface does not meet it and its centre is outside.
    Air,
    /// The surface meets the box: some of it may be material.
    Crossing,
}

/// A node of the bounding-volume hierarchy. A leaf (`count > 0`) holds the triangles
/// `order[first..first + count]`; an inner node has children `first` and `first + 1`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct BvhNode {
    min: DVec3,
    max: DVec3,
    first: u32,
    count: u32,
}

impl BvhNode {
    const EMPTY: Self = Self {
        min: DVec3::ZERO,
        max: DVec3::ZERO,
        first: 0,
        count: 0,
    };
}

/// The vertices and triangles of a mesh as the wire carries it: points in mm and triangles
/// as indices into them.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MeshParts {
    /// Mesh vertices `[x, y, z]` in mm, in the rough frame.
    pub vertices: Vec<[f64; 3]>,
    /// Triangles as indices into `vertices`.
    pub triangles: Vec<[u32; 3]>,
}

impl From<RoughMesh> for MeshParts {
    fn from(mesh: RoughMesh) -> Self {
        Self {
            vertices: mesh.verts.iter().map(DVec3::to_array).collect(),
            triangles: mesh.tris,
        }
    }
}

impl TryFrom<MeshParts> for RoughMesh {
    type Error = MeshError;

    fn try_from(parts: MeshParts) -> Result<Self, Self::Error> {
        let points: Vec<DVec3> = parts
            .vertices
            .iter()
            .map(|&v| DVec3::from_array(v))
            .collect();
        Self::new(&points, &parts.triangles)
    }
}

/// A closed, consistently wound triangle mesh with outward normals, and the queries the
/// planner needs. See the module documentation.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(into = "MeshParts", try_from = "MeshParts")]
pub struct RoughMesh {
    verts: Vec<DVec3>,
    tris: Vec<[u32; 3]>,
    /// The outward unit normal and offset `n . p == d` of every triangle's plane.
    planes: Vec<(DVec3, f64)>,
    volume: f64,
    lo: DVec3,
    hi: DVec3,
    bvh: Vec<BvhNode>,
    /// Triangle indices in BVH order.
    order: Vec<u32>,
    /// What [`new`](Self::new) repaired, for the user; `None` for a mesh that was closed.
    repair_note: Option<String>,
    /// The index of the first triangle of every inclusion's shells, ascending. The
    /// inclusions come after the rough's own triangles, and their vertices after its
    /// vertices. Empty for a mesh without inclusions.
    inclusion_shells: Vec<u32>,
    /// The volume of the inclusions together, in mm^3 (what [`volume`](Self::volume) lacks of
    /// the material you hold).
    inclusion_volume_mm3: f64,
    /// Every inclusion as a solid of its own, wound outward. Empty without inclusions.
    inclusions: Vec<Self>,
}

/// The majority of three votes, the third asked for only when the first two disagree (two equal
/// answers already decide it, and a ray costs a BVH traversal).
fn majority(first: bool, second: bool, third: impl FnOnce() -> bool) -> bool {
    if first == second { first } else { third() }
}

/// The surface of a mesh cut by planes, for display.
#[derive(Debug, Clone, PartialEq)]
pub struct ClippedSurface {
    /// The triangles of the mesh's own surface that remain, outward wound.
    pub triangles: Vec<[DVec3; 3]>,
    /// One cap per cut that cuts into the material.
    pub caps: Vec<SurfaceCap>,
}

/// The flat face a cut leaves on the mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceCap {
    /// Index of the cut in the list given to [`RoughMesh::clipped_surface`].
    pub cut: usize,
    /// The cut's outward unit normal.
    pub normal: DVec3,
    /// The face as triangles, wound counter-clockwise seen from outside.
    pub triangles: Vec<[DVec3; 3]>,
}

impl RoughMesh {
    /// Builds a mesh from `points` and triangles `tris` indexing them.
    ///
    /// Vertices within `1e-7` of the mesh's size of an earlier vertex are welded (in
    /// first-use order, so the result does not depend on anything but the input), triangles
    /// with no area are dropped, and every undirected edge must then belong to exactly two
    /// triangles that run along it in opposite directions.
    ///
    /// The triangles are then grouped into closed shells (sets that share edges) and every
    /// shell is turned to face out of the material: a lone shell is flipped when its signed
    /// volume is negative; with several shells (an outer surface and the surface of a
    /// cavity) a shell inside an even number of the others is a body with outward normals,
    /// one inside an odd number is a cavity with normals into the void, whichever way the
    /// file wound it. The volume is the bodies less the cavities.
    ///
    /// A mesh that is open or inconsistently wound is repaired first when the defect is
    /// small (see the module documentation).
    ///
    /// # Errors
    ///
    /// Returns [`MeshError`] for no faces, too many triangles, a bad vertex index, an open
    /// or non-manifold or inconsistently wound surface that the repair cannot fix, a surface
    /// that crosses itself, or a mesh with no volume.
    pub fn new(points: &[DVec3], tris: &[[u32; 3]]) -> Result<Self, MeshError> {
        Self::new_phased(points, tris, &mut |_| {})
    }

    /// [`new`](Self::new) with the duration of each phase: the weld, compaction and closed
    /// check (with any repair), the self-intersection check, and the orientation plus the BVH.
    /// A refused mesh reports the phases it got through.
    #[cfg(test)]
    pub(crate) fn new_timed(
        points: &[DVec3],
        tris: &[[u32; 3]],
    ) -> (
        Result<Self, MeshError>,
        Vec<(&'static str, std::time::Duration)>,
    ) {
        let mut phases = Vec::new();
        let mut last = std::time::Instant::now();
        let built = Self::new_phased(points, tris, &mut |name| {
            let now = std::time::Instant::now();
            phases.push((name, now - last));
            last = now;
        });
        (built, phases)
    }

    /// The body of [`new`](Self::new); `phase` is called with a phase's name as it ends.
    fn new_phased(
        points: &[DVec3],
        tris: &[[u32; 3]],
        phase: &mut dyn FnMut(&'static str),
    ) -> Result<Self, MeshError> {
        if tris.is_empty() {
            return Err(MeshError::NoFaces);
        }
        if tris.len() > MAX_MESH_TRIANGLES {
            return Err(MeshError::TooManyTriangles(tris.len()));
        }
        for (i, tri) in tris.iter().enumerate() {
            let usable = |&v: &u32| points.get(v as usize).is_some_and(|p| p.is_finite());
            if !tri.iter().all(usable) {
                return Err(MeshError::BadFace(i));
            }
        }
        let (lo, hi) = bounds_of(tris.iter().flatten().map(|&v| points[v as usize]));
        let scale = (hi - lo).max_element();
        if scale.is_nan() || scale <= 0.0 {
            return Err(MeshError::Degenerate);
        }

        let (verts, mut welded) = weld(points, tris, scale);
        // A flat stitching triangle is removed by splitting its neighbour, so a watertight
        // mesh stays watertight; what cannot be split is dropped.
        split_flat_triangles(&verts, &mut welded, scale);
        drop_degenerate(&verts, &mut welded, scale);
        if welded.is_empty() {
            return Err(MeshError::Degenerate);
        }
        let (verts, tris) = compact(&verts, &welded);
        // A mesh that is closed and consistently wound is never touched by the repair.
        let (verts, mut tris, repair_note) = match check_closed(&tris) {
            Ok(()) => (verts, tris, None),
            Err(error) => {
                let fixed = repair(&verts, &tris, scale, error).ok_or(error)?;
                (fixed.verts, fixed.tris, Some(fixed.note))
            }
        };
        phase("weld + closed check");
        // One BVH serves the crossing check, the shell orientation and the finished mesh: it
        // depends on the triangles' boxes only, not on their winding.
        let (bvh, order) = build_bvh(&verts, &tris);
        let crossings =
            first_self_intersections_in(&verts, &tris, (&bvh, &order), scale, INTERSECTION_LIMIT);
        phase("self-intersection check");
        if let Some(&(first, _)) = crossings.first() {
            let [a, b, c] = tris[first as usize].map(|v| verts[v as usize]);
            let at = (a + b + c) / 3.0;
            // Hundredths of a millimetre of the centroid, far inside the i64 range.
            let first_at = at.to_array().map(|x| saturating_i64((x * 100.0).round()));
            return Err(MeshError::SelfIntersecting {
                count: crossings.len(),
                first_at,
            });
        }
        orient_shells(&verts, &mut tris, lo, (&bvh, &order));
        let mut mesh =
            Self::from_parts_with(verts, tris, bvh, order).ok_or(MeshError::Degenerate)?;
        mesh.repair_note = repair_note;
        phase("orientation + BVH");
        Ok(mesh)
    }

    /// What the import repaired to make the mesh closed, as one sentence for the user, or
    /// `None` when it was closed to begin with. Only the mesh [`new`](Self::new) built has
    /// it: a mesh read back from a saved plan is already repaired and says nothing.
    #[must_use]
    pub fn repair_note(&self) -> Option<&str> {
        self.repair_note.as_deref()
    }

    /// The mesh of already checked vertices and triangles; `None` when it encloses no
    /// volume.
    fn from_parts(verts: Vec<DVec3>, tris: Vec<[u32; 3]>) -> Option<Self> {
        let (bvh, order) = build_bvh(&verts, &tris);
        Self::from_parts_with(verts, tris, bvh, order)
    }

    /// The rough's own mesh without its inclusions, built from its outer vertices and
    /// triangles as they are, with this mesh's repair note: the first step of
    /// [`without_inclusion`](Self::without_inclusion). `None` when it encloses no volume.
    pub(in crate::rough_plan) fn outer_only(&self) -> Option<Self> {
        let mut outer = Self::from_parts(
            self.outer_vertices().to_vec(),
            self.outer_triangles().to_vec(),
        )?;
        outer.repair_note.clone_from(&self.repair_note);
        Some(outer)
    }

    /// [`from_parts`](Self::from_parts) with the BVH of the triangles already built (`bvh` and
    /// `order`, as `build_bvh` returns them).
    fn from_parts_with(
        verts: Vec<DVec3>,
        tris: Vec<[u32; 3]>,
        bvh: Vec<BvhNode>,
        order: Vec<u32>,
    ) -> Option<Self> {
        let (lo, hi) = bounds_of(verts.iter().copied());
        let scale = (hi - lo).max_element();
        let volume = signed_volume(&verts, &tris, lo);
        if !(volume.is_finite() && volume > MIN_VOLUME_FRACTION * scale * scale * scale) {
            return None;
        }
        let planes = tris
            .iter()
            .map(|tri| {
                let [a, b, c] = tri.map(|v| verts[v as usize]);
                let n = (b - a).cross(c - a).normalize_or_zero();
                (n, n.dot(a))
            })
            .collect();
        Some(Self {
            verts,
            tris,
            planes,
            volume,
            lo,
            hi,
            bvh,
            order,
            repair_note: None,
            inclusion_shells: Vec::new(),
            inclusion_volume_mm3: 0.0,
            inclusions: Vec::new(),
        })
    }

    /// The mesh moved by `by`; `None` when the moved mesh would enclose no volume (the
    /// caller must not pair moved planes with an unmoved mesh). The repair note and the
    /// inclusions come along.
    #[must_use]
    pub fn translated(&self, by: DVec3) -> Option<Self> {
        let verts = self.verts.iter().map(|&v| v + by).collect();
        // A shift moves every box of the BVH by the same amount and changes no structure.
        let bvh = self
            .bvh
            .iter()
            .map(|node| BvhNode {
                min: node.min + by,
                max: node.max + by,
                ..*node
            })
            .collect();
        let mut moved = Self::from_parts_with(verts, self.tris.clone(), bvh, self.order.clone())?;
        moved.repair_note.clone_from(&self.repair_note);
        self.carry_inclusions(moved, |body| body.translated(by))
    }

    /// The mesh with every length multiplied by `factor`; `None` when `factor` is not a
    /// usable scale (finite and positive) or the scaled mesh would enclose no volume.
    #[must_use]
    pub fn scaled(&self, factor: f64) -> Option<Self> {
        if !(factor.is_finite() && factor > 0.0) {
            return None;
        }
        let verts = self.verts.iter().map(|&v| v * factor).collect();
        let scaled = Self::from_parts(verts, self.tris.clone())?;
        self.carry_inclusions(scaled, |body| body.scaled(factor))
    }

    /// The mesh with every length multiplied by `factor` and then moved by `by`; `None` when
    /// `factor` is not a usable scale (finite and positive) or the result would enclose no
    /// volume.
    ///
    /// The result is bit for bit that of [`scaled`](Self::scaled) followed by
    /// [`translated`](Self::translated), with one tree build and one set of planes instead of
    /// two. The repair note does not come along (a scaled mesh has none), the inclusions do.
    #[must_use]
    pub fn scaled_and_translated(&self, factor: f64, by: DVec3) -> Option<Self> {
        if !(factor.is_finite() && factor > 0.0) {
            return None;
        }
        let scaled: Vec<DVec3> = self.verts.iter().map(|&v| v * factor).collect();
        let (bvh, order) = build_bvh(&scaled, &self.tris);
        // A shift moves every box of the tree by the same amount and changes no structure.
        let bvh = bvh
            .into_iter()
            .map(|node| BvhNode {
                min: node.min + by,
                max: node.max + by,
                ..node
            })
            .collect();
        let verts = scaled.into_iter().map(|v| v + by).collect();
        let moved = Self::from_parts_with(verts, self.tris.clone(), bvh, order)?;
        self.carry_inclusions(moved, |body| body.scaled_and_translated(factor, by))
    }

    /// The welded vertices, in the rough frame in mm. With [`triangles`](Self::triangles)
    /// these are what a saved plan stores.
    #[must_use]
    pub fn vertices(&self) -> &[DVec3] {
        &self.verts
    }

    /// The triangles as indices into [`vertices`](Self::vertices), wound counter-clockwise
    /// seen from outside the material.
    #[must_use]
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.tris
    }

    /// The enclosed volume in mm^3.
    #[must_use]
    pub const fn volume(&self) -> f64 {
        self.volume
    }

    /// The minimum and maximum corner of the mesh's bounding box.
    #[must_use]
    pub const fn bounds(&self) -> (DVec3, DVec3) {
        (self.lo, self.hi)
    }

    /// The outward unit normal and offset of triangle `index`'s plane (`n . p <= d` on the
    /// material side).
    ///
    /// # Panics
    ///
    /// Panics if `index` is not a triangle of the mesh.
    #[must_use]
    pub fn triangle_plane(&self, index: u32) -> (DVec3, f64) {
        self.planes[index as usize]
    }

    /// The shrink applied to a query body: touching the clearance is not meeting it.
    #[must_use]
    pub fn eps(&self) -> f64 {
        EPS_FRACTION * (self.hi - self.lo).max_element()
    }

    /// The least distance along a ray from a surface point of this mesh, in mm, that counts as a
    /// further hit: [`RAY_EPS_FRACTION`] of the diagonal of its bounding box. It is the `t_min` of
    /// every ray query against a stone or a holder (the trace, the locate and the masks), so a
    /// ray that leaves the surface it stands on does not hit it again.
    #[must_use]
    pub fn ray_eps(&self) -> f64 {
        RAY_EPS_FRACTION * (self.hi - self.lo).length()
    }

    /// Whether the mesh stands in the way of the ray `origin + t dir` for `t` below `max_t`:
    /// its first hit beyond [`ray_eps`](Self::ray_eps) is nearer than `max_t`. This is how a
    /// holder blocks the camera ray, the legs outside the stone and the exit rays (the
    /// forward model) and how it hides the stone in a photo (the mask).
    #[must_use]
    pub fn blocks_ray(&self, origin: DVec3, dir: DVec3, max_t: f64) -> bool {
        self.first_hit(origin, dir, self.ray_eps())
            .is_some_and(|hit| hit.t < max_t)
    }

    /// The corners of triangle `t`.
    fn corners(&self, t: u32) -> [DVec3; 3] {
        self.tris[t as usize].map(|v| self.verts[v as usize])
    }

    /// Visits the leaves under every node `enter` accepts; `visit` returns `false` to stop.
    fn walk(&self, enter: impl FnMut(&BvhNode) -> bool, visit: impl FnMut(u32) -> bool) {
        geometry::walk(&self.bvh, &self.order, enter, visit);
    }

    /// Whether `p` is inside the material: the majority of three ray parities.
    ///
    /// A point on the surface may answer either way.
    #[must_use]
    pub fn contains_point(&self, p: DVec3) -> bool {
        if p.cmplt(self.lo).any() || p.cmpgt(self.hi).any() {
            return false;
        }
        let odd = |dir: DVec3| self.crossings(p, dir) % 2 == 1;
        let [first, second, third] = RAY_DIRECTIONS;
        majority(odd(first), odd(second), || odd(third))
    }

    /// The number of triangles the ray `origin + t dir`, `t > 0`, meets.
    fn crossings(&self, origin: DVec3, dir: DVec3) -> usize {
        #[cfg(test)]
        RAYS_CAST.with(|rays| rays.set(rays.get() + 1));
        let inv = DVec3::ONE / dir;
        let mut count = 0;
        self.walk(
            |node| ray_meets_box(origin, inv, node.min, node.max),
            |t| {
                count += usize::from(ray_meets_triangle(origin, dir, self.corners(t)));
                true
            },
        );
        count
    }

    /// The box `[min, max]` grown by `inset` and shrunk by [`eps`](Self::eps), as corners.
    fn inflated(&self, min: [f64; 3], max: [f64; 3], inset: f64) -> (DVec3, DVec3) {
        let grow = inset - self.eps();
        let mut lo = DVec3::from(min) - DVec3::splat(grow);
        let mut hi = DVec3::from(max) + DVec3::splat(grow);
        // A box thinner than the shrink collapses to its middle.
        let mid = (lo + hi) * 0.5;
        lo = lo.min(mid);
        hi = hi.max(mid);
        (lo, hi)
    }

    /// How the material meets the box `[min, max]` kept `inset` clear of the surface.
    ///
    /// [`Crossing`](BoxState::Crossing) when a triangle meets the box grown by `inset`;
    /// otherwise the surface is entirely outside it and its centre decides:
    /// [`Clear`](BoxState::Clear) in the material, [`Air`](BoxState::Air) outside.
    #[must_use]
    pub fn box_state(&self, min: [f64; 3], max: [f64; 3], inset: f64) -> BoxState {
        let (lo, hi) = self.inflated(min, max, inset);
        let (centre, half) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        let mut hit = false;
        self.walk(
            |node| node.min.cmple(hi).all() && node.max.cmpge(lo).all(),
            |t| {
                hit = triangle_meets_box(centre, half, self.corners(t));
                !hit
            },
        );
        if hit {
            BoxState::Crossing
        } else if self.contains_point(DVec3::from(min).midpoint(DVec3::from(max))) {
            BoxState::Clear
        } else {
            BoxState::Air
        }
    }

    /// Writes into `out` (cleared first, ascending) the triangles that meet the box
    /// `[min, max]` grown by `inset`.
    pub fn box_blockers(&self, min: [f64; 3], max: [f64; 3], inset: f64, out: &mut Vec<u32>) {
        out.clear();
        let (lo, hi) = self.inflated(min, max, inset);
        let (centre, half) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        self.walk(
            |node| node.min.cmple(hi).all() && node.max.cmpge(lo).all(),
            |t| {
                if triangle_meets_box(centre, half, self.corners(t)) {
                    out.push(t);
                }
                true
            },
        );
        out.sort_unstable();
    }

    /// Writes into `out` (cleared first, ascending) the triangles that meet the interior of
    /// the convex polytope `n . p <= d` for `planes_world`, grown by `inset` (every plane
    /// moved outward by it) and shrunk by [`eps`](Self::eps).
    ///
    /// The BVH discards what lies wholly beyond a plane; each surviving triangle is
    /// clipped by every plane (Sutherland-Hodgman) and is a blocker when anything of it
    /// survives.
    pub fn polytope_blockers(&self, planes_world: &[(DVec3, f64)], inset: f64, out: &mut Vec<u32>) {
        out.clear();
        let grow = inset - self.eps();
        let beyond = |lo: DVec3, hi: DVec3| {
            planes_world.iter().any(|&(n, d)| {
                let low = DVec3::select(n.cmpge(DVec3::ZERO), lo, hi);
                n.dot(low) > d + grow
            })
        };
        let mut current: Vec<DVec3> = Vec::with_capacity(12);
        let mut next: Vec<DVec3> = Vec::with_capacity(12);
        self.walk(
            |node| !beyond(node.min, node.max),
            |t| {
                current.clear();
                current.extend(self.corners(t));
                for &(n, d) in planes_world {
                    clip_halfspace(&current, n, d + grow, &mut next);
                    std::mem::swap(&mut current, &mut next);
                    if current.len() < 3 {
                        return true;
                    }
                }
                out.push(t);
                true
            },
        );
        out.sort_unstable();
    }
}
