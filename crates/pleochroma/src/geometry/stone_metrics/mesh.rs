//! [`build_solid_mesh`]: triangulated mesh extraction from a plane arrangement.
//!
//! It also holds [`signed_ring_area`], the orientation test of every face ring, and the
//! angle-ordered reference rings (`ordered_ring`, `face_area`) of the regression fixtures.
//!
//! The mesh is built from one [`Arrangement`] and its closed shell (`arrange_shell`): the
//! ring (with its pre-sort centroid) each plane yields feeds both the volume
//! check and the triangulation, so no ring is built twice. A caller that also
//! wants the measures passes the same arrangement and rings to
//! `measure_from_arrangement` (see
//! [`build_solid_mesh_and_measure`](super::build_solid_mesh_and_measure)).

use glam::DVec3;

use crate::geometry::tool::ToolPrimitive;

#[cfg(test)]
use super::{EPS_FACE, arrangement::point_key, vertices::SolidVertex};

use super::{
    arrangement::{Arrangement, arrange_shell, try_vec},
    closing::Shell,
    concave::{self, ToolBounds},
    types::{SolidIncompleteReason, SolidMesh, SolidStatus},
};

/// A plane's face ring and its pre-sort centroid, `None` when fewer than three
/// vertices lie on the plane.
pub(super) type FaceRing = Option<(Vec<DVec3>, DVec3)>;

#[cfg(test)]
thread_local! {
    /// Per-thread count of face rings built (test-only; each test runs on its own thread).
    pub(super) static FACE_RING_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Builds a triangulated, watertight mesh of the solid `planes` bounds -- or
/// reports why it doesn't bound one yet (see [`SolidStatus`]).
///
/// Only the *target* differs from [`measure_solid`](super::measure_solid); the
/// vertex enumeration is identical (the same plane dedup then vertex
/// enumeration, the same tolerances -- one shared `arrange_shell` step), so a
/// [`SolidStatus::Closed`] mesh's own divergence-theorem volume (computed from
/// its triangles) matches `measure_solid`'s figure for the same `planes` --
/// exercised in this module's tests. A caller that wants both the mesh and the
/// figures should call [`build_solid_mesh_and_measure`](super::build_solid_mesh_and_measure),
/// which runs that enumeration once.
///
/// # Triangulation
///
/// Each face is fan-triangulated **about its own centroid**, not its first
/// ring vertex. A schedule's facets are frequently thin slivers (a tier
/// meeting a crease at a shallow angle), and fanning from a corner of a thin
/// polygon produces triangles whose long edge is nearly the whole polygon
/// diagonal and whose opposite angle is near zero -- exactly the
/// degenerate-triangle shape rasterizers and normal-dependent shading handle
/// worst. A centroid fan instead produces exactly `k` triangles for a
/// `k`-gon, each spanning one ring edge and the centroid, so no triangle's
/// area can exceed roughly `1/k` of the face's -- bounded regardless of how
/// thin the polygon is.
///
/// Plane offsets are normalised by `pow2_scale_norm` before the vertex
/// geometry, and positions and volume are scaled back, as in
/// [`measure_solid`](super::measure_solid).
///
/// A mesh whose vertex indices would not fit in `u32` is refused as
/// [`SolidStatus::Degenerate`] (a convex stone never reaches that).
#[must_use]
pub fn build_solid_mesh(planes: &[(DVec3, f64)]) -> SolidStatus {
    build_solid_mesh_owned(planes, 0)
}

/// [`build_solid_mesh`] for a list whose first `preform_count` planes are the rough's own.
///
/// The mesh dedup keeps the first of several planes that bound the same face, which
/// for a cut plane lying in a preform wall is the wall. Here the face is filed under
/// the cut plane's index instead (a cut plane owns a face it shares with a preform
/// plane), so `facet_id` and `rings` name the cut facet and the preform plane has no
/// ring of its own. The mesh geometry is identical to [`build_solid_mesh`]'s; only the
/// facet numbers of such faces differ, and with `preform_count == 0` the result is
/// the same bit for bit.
#[must_use]
pub fn build_solid_mesh_owned(planes: &[(DVec3, f64)], preform_count: usize) -> SolidStatus {
    match arrange_shell(planes, preform_count) {
        Ok(Shell { arr, rings, volume }) => mesh_from_arrangement_with_volume(&arr, &rings, volume),
        Err(status) => *status,
    }
}

/// The `u32` base index and ring size of one facet's triangle fan, given the vertices already
/// in the mesh (`vertices`) and the fan's ring (`ring_len`); `None` when any index of the
/// fan, the centroid and the ring included, would not fit in `u32`.
pub(super) fn fan_extent(vertices: usize, ring_len: usize) -> Option<(u32, u32)> {
    let base = u32::try_from(vertices).ok()?;
    let k = u32::try_from(ring_len).ok()?;
    // The fan's vertices are `base ..= base + k`, so the last index must fit too.
    base.checked_add(k)?;
    Some((base, k))
}

/// The status of a mesh that has more vertices than a `u32` index holds: not closed, so no
/// caller draws it.
const fn too_large_status() -> SolidStatus {
    SolidStatus::Incomplete {
        reason: SolidIncompleteReason::ResourceLimit,
    }
}

/// Triangulates the accepted rings using the arrangement's signed volume.
pub(super) fn mesh_from_arrangement_with_volume(
    arr: &Arrangement,
    rings: &[FaceRing],
    volume: f64,
) -> SolidStatus {
    #[cfg(any(test, feature = "solid-build-probe"))]
    if arr.observed {
        super::build_probe::record(|counts| counts.meshes += 1);
    }
    let scale = arr.scale;
    let in_units = volume * scale * scale * scale;
    if !(volume > 0.0 && in_units.is_finite() && in_units > 0.0) {
        return SolidStatus::Degenerate {
            vertex_count: arr.verts.len(),
            volume: (in_units.is_finite() && in_units <= 0.0).then_some(in_units),
        };
    }

    let Ok(mut mesh) = empty_mesh(rings) else {
        return too_large_status();
    };
    for (i, face) in rings.iter().enumerate() {
        let Some((ring, centroid)) = face else {
            continue;
        };
        let (normal, centroid) = (arr.deduped[i].0.normalize(), *centroid);
        let facet_idx = arr.origin[i];
        // Indices and facet ids are `u32` at the mesh boundary: a mesh that does not fit is
        // refused, never wrapped and never a panic.
        let Some((base, k)) = fan_extent(mesh.positions.len(), ring.len()) else {
            return too_large_status();
        };

        // Centroid vertex first, then the ring in angular order -- see this
        // function's doc comment for why the fan pivots on the centroid
        // rather than `ring[0]`. Positions are scaled back to `planes`' own
        // real mast units here, at the point they enter the returned mesh --
        // `ring` itself (pushed into `mesh.rings` below) gets the same
        // treatment so a caller never observes the internal normalised scale.
        mesh.positions.push(centroid * scale);
        mesh.normals.push(normal);
        mesh.facet_id.push(facet_idx);
        for &v in ring {
            mesh.positions.push(v * scale);
            mesh.normals.push(normal);
            mesh.facet_id.push(facet_idx);
        }

        for e in 0..k {
            let a = base + 1 + e;
            let b = base + 1 + (e + 1) % k;
            mesh.indices.push(base);
            mesh.indices.push(a);
            mesh.indices.push(b);
        }
        let Ok(mut scaled_ring) = try_vec(ring.len()) else {
            return too_large_status();
        };
        scaled_ring.extend(ring.iter().map(|&v| v * scale));
        mesh.rings.push((facet_idx, scaled_ring));
    }

    SolidStatus::Closed(mesh)
}

/// Orders face vertices about their centroid in a deterministic basis, for the
/// independent regression fixtures (production rings come from
/// [`face_rings`](super::face_rings::face_rings)). Publishes a ring only when its signed
/// area is positive and exceeds the local arithmetic error bound.
#[cfg(test)]
pub(super) fn ordered_ring(
    normal: DVec3,
    on_face: &[DVec3],
) -> Result<FaceRing, SolidIncompleteReason> {
    let on_face = &distinct_points(on_face)?;
    if on_face.len() < 3 {
        return Ok(None);
    }

    // Deterministic in-plane basis: start from the world axis least aligned
    // with the normal.
    let seed = if normal.x.abs() <= normal.y.abs() && normal.x.abs() <= normal.z.abs() {
        DVec3::X
    } else if normal.y.abs() <= normal.z.abs() {
        DVec3::Y
    } else {
        DVec3::Z
    };
    let basis_u = (seed - normal * normal.dot(seed)).normalize();
    let basis_v = normal.cross(basis_u);

    let centroid = on_face.iter().copied().sum::<DVec3>() / on_face.len() as f64;
    let angle = |vert: DVec3| {
        let d = vert - centroid;
        basis_v.dot(d).atan2(basis_u.dot(d))
    };
    let mut angled = try_vec(on_face.len())?;
    angled.extend(
        on_face
            .iter()
            .copied()
            .enumerate()
            .map(|(i, v)| (angle(v), i)),
    );
    angled.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut ring = try_vec(on_face.len())?;
    ring.extend(angled.into_iter().map(|(_, i)| on_face[i]));
    let (area, uncertainty) = signed_ring_area(normal, &ring, centroid);
    Ok((area > uncertainty).then_some((ring, centroid)))
}

/// The points of a face without repeats, in their first-seen order.
///
/// Two exact vertices of a face can round to one `f64` position (planes that meet only to
/// rounding, as a meet solver's do). The published ring names each position once, so its
/// neighbors, which hold the same positions, pair edge for edge. A face without repeats is
/// returned unchanged, bit for bit.
#[cfg(test)]
fn distinct_points(points: &[DVec3]) -> Result<Vec<DVec3>, SolidIncompleteReason> {
    let mut keyed: Vec<([u64; 3], usize)> = try_vec(points.len())?;
    keyed.extend(points.iter().enumerate().map(|(i, &p)| (point_key(p), i)));
    keyed.sort_unstable();
    keyed.dedup_by_key(|entry| entry.0);
    let mut order: Vec<usize> = try_vec(keyed.len())?;
    order.extend(keyed.iter().map(|&(_, i)| i));
    order.sort_unstable();
    let mut distinct = try_vec(order.len())?;
    distinct.extend(order.into_iter().map(|i| points[i]));
    Ok(distinct)
}

/// Legacy distance-based area calculation for independent regression fixtures.
#[cfg(test)]
pub(super) fn face_area(normal: DVec3, offset: f64, verts: &[SolidVertex]) -> f64 {
    let vertices: Vec<DVec3> = verts
        .iter()
        .map(|s| s.v)
        .filter(|v| (normal.dot(*v) - offset).abs() <= EPS_FACE)
        .collect();
    ordered_ring(normal, &vertices)
        .expect("small reference fixture")
        .map_or(0.0, |(ring, centroid)| {
            signed_ring_area(normal, &ring, centroid).0
        })
}

/// Preallocates every fixed-size mesh buffer before emitting a face.
fn empty_mesh(rings: &[FaceRing]) -> Result<SolidMesh, SolidIncompleteReason> {
    let (corners, faces) = rings
        .iter()
        .flatten()
        .try_fold((0_usize, 0_usize), |(corners, faces), (ring, _)| {
            Some((corners.checked_add(ring.len())?, faces.checked_add(1)?))
        })
        .ok_or(SolidIncompleteReason::ResourceLimit)?;
    let positions = corners
        .checked_add(faces)
        .ok_or(SolidIncompleteReason::ResourceLimit)?;
    let indices = corners
        .checked_mul(3)
        .ok_or(SolidIncompleteReason::ResourceLimit)?;
    u32::try_from(positions).map_err(|_| SolidIncompleteReason::ResourceLimit)?;
    Ok(SolidMesh {
        positions: try_vec(positions)?,
        normals: try_vec(positions)?,
        facet_id: try_vec(positions)?,
        indices: try_vec(indices)?,
        rings: try_vec(faces)?,
        ..SolidMesh::default()
    })
}

pub(super) fn signed_ring_area(normal: DVec3, ring: &[DVec3], centroid: DVec3) -> (f64, f64) {
    let (mut sum, mut magnitude) = (0.0, 0.0);
    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let (a, b) = (a - centroid, b - centroid);
        sum += normal.dot(a.cross(b));
        let (a, b) = (a.abs(), b.abs());
        // Separate roundings: every product is rounded before it is summed (error bound).
        let (yz, zy) = (a.y * b.z, a.z * b.y);
        let (xz, zx) = (a.x * b.z, a.z * b.x);
        let (xy, yx) = (a.x * b.y, a.y * b.x);
        let term_x = normal.x.abs() * (yz + zy);
        let term_y = normal.y.abs() * (xz + zx);
        let term_z = normal.z.abs() * (xy + yx);
        magnitude += term_x + term_y + term_z;
    }
    let gamma = 4.0 * (ring.len() as f64 + 8.0) * f64::EPSILON;
    (0.5 * sum, gamma * magnitude)
}

/// Segments around a tool's axis in [`tessellate_tool`]'s polygon.
///
/// Halved on `wasm32` to bound the web build's mesh size; the equal-area radius
/// keeps the removed volume of a cylinder exact at either count.
pub const TOOL_SEGMENTS: usize = if cfg!(target_arch = "wasm32") { 24 } else { 48 };

/// Subdivision level of the icosphere that tessellates a ball tool (320 faces).
pub const TOOL_ICOSPHERE_LEVEL: u32 = 2;

/// Like [`build_solid_mesh`], but for a stone that is the plane arrangement
/// minus a union of convex `tools` (concave and fantasy facets).
///
/// With no tools this **is** [`build_solid_mesh`], so every plane-only caller is
/// bit-identical. Otherwise each tool is tessellated into a convex polytope
/// ([`tessellate_tool`]), the facets of the planar mesh are cut into the convex
/// pieces that lie outside every tool, and the tool surfaces inside the stone
/// are added with their winding reversed, giving a closed, consistently
/// oriented mesh of `P \ (T1 u T2 u ..)`. `piece_normals` and `edge_visible` are
/// filled. Tool `k` has facet id `planes.len() + k`.
///
/// Anything other than a closed planar solid is returned unchanged. If the tools
/// remove the whole stone the result is [`SolidStatus::Degenerate`].
#[must_use]
pub fn build_solid_mesh_geom(planes: &[(DVec3, f64)], tools: &[ToolPrimitive]) -> SolidStatus {
    build_solid_mesh_geom_owned(planes, tools, 0)
}

/// [`build_solid_mesh_geom`] over [`build_solid_mesh_owned`]'s planar mesh: a cut plane
/// in a preform wall owns the face, and the flat facets of the carved mesh are numbered
/// that way too.
#[must_use]
pub fn build_solid_mesh_geom_owned(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    preform_count: usize,
) -> SolidStatus {
    let status = build_solid_mesh_owned(planes, preform_count);
    if tools.is_empty() {
        return status;
    }
    match status {
        SolidStatus::Closed(mesh) => concave::build(planes, tools, &mesh).0,
        other => other,
    }
}

/// [`build_solid_mesh_geom`] for a caller that already built `flat = build_solid_mesh(planes)`, closed.
#[must_use]
pub fn build_solid_mesh_geom_from_flat(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    flat: &SolidMesh,
) -> SolidStatus {
    if tools.is_empty() {
        SolidStatus::Closed(flat.clone())
    } else {
        concave::build(planes, tools, flat).0
    }
}

/// Like [`build_solid_mesh_geom_from_flat`], also returning the volume of a closed result.
///
/// Carving measures the volume to validate the mesh, so this reuses that sum. With no tools it
/// measures the supplied closed flat mesh. All other statuses return `None` for the volume.
#[must_use]
pub fn build_solid_mesh_geom_from_flat_with_volume(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    flat: &SolidMesh,
) -> (SolidStatus, Option<f64>) {
    if tools.is_empty() {
        (SolidStatus::Closed(flat.clone()), Some(mesh_volume(flat)))
    } else {
        concave::build(planes, tools, flat)
    }
}

/// Convex polytope approximating one tool, as outward half-spaces
/// `n . x <= m` with unit `n`.
///
/// Cylinders, frusta and bicones use `segments` planes around the axis at the
/// **equal-area** radius `r * sqrt(2 pi / (N sin(2 pi / N)))`, so a
/// cross-section keeps its area and a through-cut removes exactly the right
/// volume; balls use an icosphere of level [`TOOL_ICOSPHERE_LEVEL`] scaled to
/// the volume of the true sphere. Sweeps are the Minkowski sum with the stroke.
/// Empty for an invalid tool.
#[must_use]
pub fn tessellate_tool(tool: &ToolPrimitive, segments: usize) -> Vec<(DVec3, f64)> {
    concave::polytope(tool, segments).map_or_else(Vec::new, |p| p.planes)
}

/// An oriented box that contains the polytope [`tessellate_tool`] builds for `tool` at
/// the same `segments`, or `None` for an invalid tool.
///
/// For cheap exclusion tests ahead of a mesh build: tools whose boxes are separated
/// cannot overlap, and a plane that the whole box lies inside cannot cut the tool. The
/// box is never smaller than the polytope (the polygon around the axis reaches the
/// equal-area circumradius, which is a little more than the tool's own radius).
#[must_use]
pub fn tool_bounds(tool: &ToolPrimitive, segments: usize) -> Option<ToolBounds> {
    concave::bounds(tool, segments)
}

/// Signed volume of the solid `mesh` bounds by the divergence formula over
/// `rings`: each ring contributes `p0 . A / 3` with `A` its vector area.
///
/// Valid for any closed, consistently oriented surface, so it covers concave
/// meshes whose facets are several rings. T-junctions between pieces cost
/// nothing because only the polygon geometry enters. Coordinates are taken
/// relative to the first ring vertex to keep cancellation small far from the
/// origin; a closed surface's volume does not depend on that choice.
#[must_use]
pub fn mesh_volume(mesh: &SolidMesh) -> f64 {
    #[cfg(any(test, feature = "solid-build-probe"))]
    if mesh.piece_normals.is_some() {
        super::build_probe::record(|counts| counts.volumes += 1);
    }
    let Some(origin) = mesh
        .rings
        .iter()
        .find_map(|(_, ring)| ring.first().copied())
    else {
        return 0.0;
    };
    let mut acc = 0.0;
    for (_, ring) in &mesh.rings {
        let Some(&p0) = ring.first() else { continue };
        let mut area = DVec3::ZERO;
        for w in ring[1..].windows(2) {
            area += (w[0] - p0).cross(w[1] - p0);
        }
        acc += (p0 - origin).dot(area);
    }
    acc / 6.0
}
