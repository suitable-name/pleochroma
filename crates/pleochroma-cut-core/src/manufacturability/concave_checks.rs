//! Check 6 (concave designs only): [`check_concave_tools`] and the checks behind it, with the
//! small cache that keeps the tier table from paying for them on every refresh. The flat
//! checks 1 to 5 live in [`super::mesh_checks`] and [`super::authored_checks`].

use super::{
    mesh_checks::polygon_area,
    tool_cull::{Bound, Plane, boxes_separated, needed_planes, outside_stone},
    warning::ManufacturabilityWarning,
};
use crate::design::Design;
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{
        SolidMesh, SolidMetrics, SolidStatus, TOOL_SEGMENTS, ToolBounds, build_solid_mesh,
        build_solid_mesh_and_measure_with_vertices, build_solid_mesh_geom_from_flat, mesh_volume,
        tessellate_tool, tool_bounds,
    },
    tool::ToolPrimitive,
};
// The tests build both meshes from the planes alone ([`sliver_warnings`], and `reference_tests`
// through `super::*`).
#[cfg(test)]
use pleochroma::geometry::stone_metrics::build_solid_mesh_geom;
use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};

#[cfg(test)]
#[path = "mesh_checks/reference_tests.rs"]
mod reference_tests;

/// A tool or overlap that removes less than this fraction of the stone's volume
/// removes nothing a cutter could see: it is a graze, not a cut.
const REMOVED_VOLUME_FRACTION: f64 = 1e-9;

/// Two facet normals at least this far apart (cosine at most `-0.9`, about 154
/// degrees) face opposite ways for the break-through test.
const OPPOSITE_FACET_COS: f64 = -0.9;

/// A reciprocating tool's break-through test ignores facets whose normal is
/// within 60 degrees of its axis (cosine above `0.5`): those are the ends of its
/// stroke, which leaves the stone there by design.
const STROKE_END_FACET_COS: f64 = 0.5;

/// Polygon sides for the overlap test's tool tessellation. Coarse on purpose: the test
/// runs for every nearby pair of tools. A ball always uses its 320-face icosphere, whatever
/// this says, and the bounding-box test keeps its pairs cheap.
const OVERLAP_SEGMENTS: usize = 8;

/// A tool that touches the stone's surface with less than this fraction of the stone's
/// width squared, in total facet area, is treated as not reaching it: such a patch is
/// rounding, not a cut. Far below the sliver threshold, so a real nick still counts.
const CONTACT_AREA_FRACTION: f64 = 1e-9;

/// Geometric slack, relative to `1 + width`, for "strictly inside" and "on the
/// plane" tests of a vertex.
const VERTEX_EPS: f64 = 1e-9;

/// The least a carved stone's extent may fall short of the flat stone's, as a fraction of the
/// flat stone's largest extent, for the tools to count as shrinking it. The meshes weld their
/// vertices at `1e-6` of the stone, so a smaller difference is rounding.
const EXTENT_FRACTION: f64 = 1e-6;

/// Total polygon area of each facet of `mesh`, keyed by facet id. A concave mesh
/// may carry several rings for one facet, which add.
fn facet_areas(mesh: &SolidMesh) -> BTreeMap<usize, f64> {
    let mut areas = BTreeMap::new();
    for (id, ring) in &mesh.rings {
        *areas.entry(*id).or_insert(0.0) += polygon_area(ring);
    }
    areas
}

/// Unit axis of `tool` as an `f64` vector.
fn tool_axis_f64(tool: &ToolPrimitive) -> DVec3 {
    DVec3::new(
        f64::from(tool.axis[0]),
        f64::from(tool.axis[1]),
        f64::from(tool.axis[2]),
    )
}

/// The lowest-numbered touching facet that has a touching facet facing the
/// opposite way, or `None`. `stroke_axis` is the tool axis for a reciprocating
/// tool, whose stroke-end facets are skipped ([`STROKE_END_FACET_COS`]).
fn broken_through_facet(
    planes: &[(DVec3, f64)],
    touched: &[usize],
    stroke_axis: Option<DVec3>,
) -> Option<usize> {
    let normal = |i: usize| planes[i].0.normalize_or_zero();
    let radial = |n: DVec3| stroke_axis.is_none_or(|axis| n.dot(axis).abs() < STROKE_END_FACET_COS);
    for (position, &a) in touched.iter().enumerate() {
        let na = normal(a);
        if !radial(na) {
            continue;
        }
        for &b in &touched[position + 1..] {
            let nb = normal(b);
            if radial(nb) && na.dot(nb) <= OPPOSITE_FACET_COS {
                return Some(a);
            }
        }
    }
    None
}

/// Which extremes of the flat stone's bounding box (`lo` and `hi`) the carved stone no longer
/// reaches: `[axis][0]` is the low side and `[axis][1]` the high side, each `true` when the
/// carved mesh's extent on that side falls short of the flat stone's by more than `eps`.
///
/// A tool that removes a vertex of an extreme does not shrink the stone when another vertex or
/// a face still sets that extreme, so the extents, not the vertices, decide.
fn shrunk_extremes(lo: DVec3, hi: DVec3, carved: &SolidMesh, eps: f64) -> [[bool; 2]; 3] {
    let mut carved_lo = DVec3::splat(f64::INFINITY);
    let mut carved_hi = DVec3::splat(f64::NEG_INFINITY);
    for (_, ring) in &carved.rings {
        for &vertex in ring {
            carved_lo = carved_lo.min(vertex);
            carved_hi = carved_hi.max(vertex);
        }
    }
    std::array::from_fn(|axis| {
        [
            carved_lo[axis] > lo[axis] + eps,
            carved_hi[axis] < hi[axis] - eps,
        ]
    })
}

/// Check 6 (concave designs only): the concave-tool warnings of an already-solved design.
///
/// Empty for a design without concave tiers, and also when the tiers cannot be
/// resolved (an invalid tier is reported by validation, not here), so planar
/// manufacturability output never changes. See [`concave_tool_warnings`] for the warnings.
#[must_use]
pub fn check_concave_tools(
    design: &Design,
    solved: &[SolvedTier],
    min_facet_area_fraction_of_w2: f64,
) -> Vec<ManufacturabilityWarning> {
    check_concave_tools_with_flat(design, solved, min_facet_area_fraction_of_w2, None)
}

/// The flat stone's one arrangement walk: the status of its mesh, and its metrics with its
/// vertices when it measures.
///
/// Bit for bit what `build_solid_mesh_and_measure_with_vertices` returns for the stone's planes.
pub(super) struct FlatStone {
    /// The mesh of the flat stone, when it closes.
    pub(super) status: SolidStatus,
    /// The metrics and the distinct vertices of the flat stone, when it measures.
    pub(super) measured: Option<(SolidMetrics, Vec<DVec3>)>,
}

impl FlatStone {
    /// Arranges `planes` once for the mesh, the metrics and the vertices.
    pub(super) fn of(planes: &[(DVec3, f64)]) -> Self {
        let (status, measured) = build_solid_mesh_and_measure_with_vertices(planes);
        Self { status, measured }
    }
}

/// [`check_concave_tools`] for a caller that already arranged the flat stone.
///
/// `flat` is `FlatStone::of(&design.planes_from_solved(solved))`, which are the planes the
/// concave tools are carved from; `None` arranges them here. The warnings are the same.
pub(super) fn check_concave_tools_with_flat(
    design: &Design,
    solved: &[SolvedTier],
    min_facet_area_fraction_of_w2: f64,
    flat: Option<FlatStone>,
) -> Vec<ManufacturabilityWarning> {
    if design.concave_tiers.is_empty() {
        return Vec::new();
    }
    let Ok((planes, tools, placements)) = design.geometry_from_solved(solved) else {
        return Vec::new();
    };
    let preform_len = design.preform.planes().len();
    // The warnings cost many mesh builds, and the tier table asks on every refresh, so an
    // unchanged stone is answered from a small shared cache. The key holds every input the
    // warnings read, and a hit compares all of them, not just the hash.
    let key = ConcaveWarningsKey::new(
        &planes,
        preform_len,
        &tools,
        &placements,
        min_facet_area_fraction_of_w2,
    );
    let hit = cached_concave_warnings(
        &CONCAVE_WARNINGS_CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
        &key,
    );
    if let Some(hit) = hit {
        return hit;
    }
    // Computed outside the lock: two threads asking for the same new stone may both
    // compute it, which only costs time -- the answer depends on the inputs alone.
    let warnings = concave_tool_warnings_with_flat(
        &planes,
        preform_len,
        &tools,
        &placements,
        min_facet_area_fraction_of_w2,
        flat,
    );
    remember_concave_warnings(key, &warnings);
    warnings
}

/// Stores `warnings` under `key` in [`CONCAVE_WARNINGS_CACHE`], dropping the oldest entry
/// when it is full.
fn remember_concave_warnings(key: ConcaveWarningsKey, warnings: &[ManufacturabilityWarning]) {
    let mut cache = CONCAVE_WARNINGS_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if cached_concave_warnings(&cache, &key).is_some() {
        return;
    }
    if cache.len() >= CONCAVE_WARNINGS_CACHE_LEN {
        cache.remove(0);
    }
    cache.push((key, warnings.to_vec()));
}

/// The warnings remembered for exactly `key`, if any. Two stones whose hashes collide have
/// different inputs, so they do not answer each other.
fn cached_concave_warnings(
    cache: &[(ConcaveWarningsKey, Vec<ManufacturabilityWarning>)],
    key: &ConcaveWarningsKey,
) -> Option<Vec<ManufacturabilityWarning>> {
    cache
        .iter()
        .find(|(cached, _)| cached == key)
        .map(|(_, warnings)| warnings.clone())
}

/// How many stones' concave warnings [`check_concave_tools`] remembers (the design being
/// edited plus a few it was just switched from).
const CONCAVE_WARNINGS_CACHE_LEN: usize = 4;

/// Oldest first; see [`check_concave_tools`].
static CONCAVE_WARNINGS_CACHE: Mutex<Vec<(ConcaveWarningsKey, Vec<ManufacturabilityWarning>)>> =
    Mutex::new(Vec::new());

/// Everything [`concave_tool_warnings`] reads, as exact bits, plus a 64-bit hash of them.
///
/// The hash is the quick test; equality compares every input, so a hash collision cannot
/// hand one stone another's warnings. `DefaultHasher::new()` uses fixed keys, so equal
/// inputs always hash equally.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConcaveWarningsKey {
    hash: u64,
    inputs: Vec<u64>,
}

impl ConcaveWarningsKey {
    fn new(
        planes: &[(DVec3, f64)],
        preform_len: usize,
        tools: &[ToolPrimitive],
        placements: &[(usize, usize)],
        min_facet_area_fraction_of_w2: f64,
    ) -> Self {
        let mut inputs = Vec::with_capacity(4 * planes.len() + 18 * tools.len() + 8);
        // The counts come first, so inputs of different shapes cannot run into each other.
        inputs.extend([planes.len() as u64, preform_len as u64, tools.len() as u64]);
        for (normal, offset) in planes {
            inputs.extend([normal.x, normal.y, normal.z, *offset].map(f64::to_bits));
        }
        for tool in tools {
            inputs.extend([u64::from(tool.kind), u64::from(tool.sweep_kind)]);
            inputs.extend(
                tool.origin
                    .iter()
                    .chain(&tool.axis)
                    .chain(&tool.profile)
                    .chain(&tool.sweep_dir)
                    .map(|value| u64::from(value.to_bits())),
            );
        }
        inputs.push(placements.len() as u64);
        for &(tier, placement) in placements {
            inputs.extend([tier as u64, placement as u64]);
        }
        inputs.push(min_facet_area_fraction_of_w2.to_bits());
        Self::from_inputs(inputs)
    }

    /// The key of `inputs`, hashed.
    fn from_inputs(inputs: Vec<u64>) -> Self {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        inputs.hash(&mut hasher);
        Self {
            hash: hasher.finish(),
            inputs,
        }
    }
}

/// The concave-tool warnings for `tools` carved from the flat stone `planes`.
///
/// The order is fixed: per tool in primitive order (`ToolMissesStone`, or
/// `ToolEnclosed`, or else `ToolBreaksThrough`, `ToolRemovesMeet` per vertex,
/// `ToolRemovesHullVertex`), then every `ToolsOverlap` pair, then every `ConcaveSliver`
/// by facet id.
///
/// - **Misses**: the tool's convex polytope clipped to the stone has (almost) no
///   volume: it lies outside the stone or only grazes it. A missing tool is reported
///   alone, the other per-tool checks being moot.
/// - **Enclosed**: the tool removes volume but touches no flat facet and no other tool, so
///   it is an internal void the cutter cannot reach. Reported alone, like a miss. A tool
///   that opens into another tool's cavity is reached through that tool and is not enclosed.
/// - **Breaks through**: the removed region touches two flat facets facing
///   opposite ways. A reciprocating tool's stroke-end facets are ignored.
/// - **Removes a meet**: the tool strictly contains a vertex where at least three
///   schedule facets (not the preform's walls, `preform_len` planes first) meet.
/// - **Removes a hull vertex**: the tools shrink the stone's extent in x, y or z (the
///   carved mesh is smaller than the flat one on that side), and the tool strictly contains
///   a vertex at that extreme. A vertex that another vertex or a face still backs does not
///   count: the stone is not smaller.
/// - **Overlap**: two tools remove common volume (a bounding-box test first).
/// - **Sliver**: a facet at least the minimum area on the flat stone is left
///   below it, but not gone, by the tools (`min_facet_area_fraction_of_w2` times
///   the flat width squared, like check 2).
///
/// `placements[k]` is the `(tier, placement)` of `tools[k]`.
///
/// # Cost
///
/// A plane-arrangement mesh is cubic in its plane count, so each mesh leaves out the planes
/// that cannot change it ([`super::tool_cull`]). A tool wholly beyond a stone plane, or a
/// pair of tools with separated boxes, needs no mesh at all. None of this changes an answer.
/// The flat stone is arranged once for both its metrics and its mesh.
///
/// # Panics
///
/// Panics when `placements` has fewer entries than `tools`: `placements[k]` is the
/// `(tier, placement)` of `tools[k]`.
#[must_use]
pub fn concave_tool_warnings(
    planes: &[(DVec3, f64)],
    preform_len: usize,
    tools: &[ToolPrimitive],
    placements: &[(usize, usize)],
    min_facet_area_fraction_of_w2: f64,
) -> Vec<ManufacturabilityWarning> {
    concave_tool_warnings_with_flat(
        planes,
        preform_len,
        tools,
        placements,
        min_facet_area_fraction_of_w2,
        None,
    )
}

/// [`concave_tool_warnings`] for a caller that already arranged the flat stone `planes`
/// (`flat` is `FlatStone::of(planes)`); `None` arranges it here. The warnings are the same.
///
/// # Panics
///
/// As [`concave_tool_warnings`].
fn concave_tool_warnings_with_flat(
    planes: &[(DVec3, f64)],
    preform_len: usize,
    tools: &[ToolPrimitive],
    placements: &[(usize, usize)],
    min_facet_area_fraction_of_w2: f64,
    flat: Option<FlatStone>,
) -> Vec<ManufacturabilityWarning> {
    let mut warnings = Vec::new();
    if tools.is_empty() {
        return warnings;
    }
    let FlatStone {
        status: flat_status,
        measured,
    } = flat.unwrap_or_else(|| FlatStone::of(planes));
    let Some((metrics, vertices)) = measured else {
        return warnings;
    };
    let area_threshold = min_facet_area_fraction_of_w2 * metrics.width_axis * metrics.width_axis;
    let min_removed = REMOVED_VOLUME_FRACTION * metrics.volume;
    let eps = VERTEX_EPS * (1.0 + metrics.width_axis);
    let contact_floor = CONTACT_AREA_FRACTION * metrics.width_axis * metrics.width_axis;
    let stone = stone_around(planes, &vertices, eps);
    let (lo, hi) = (stone.lo, stone.hi);
    // The carved stone, once: its extents decide the hull warning and its facets the slivers.
    // It is built from the flat mesh already held, which a stone that does not close never has.
    let carved = match &flat_status {
        SolidStatus::Closed(flat) => match build_solid_mesh_geom_from_flat(planes, tools, flat) {
            SolidStatus::Closed(carved) => Some(carved),
            _ => None,
        },
        _ => None,
    };
    let shrunk = carved
        .as_ref()
        .map(|carved| shrunk_extremes(lo, hi, carved, EXTENT_FRACTION * (hi - lo).max_element()));
    let overlaps = overlap_warnings(&stone, tools, min_removed);

    let polytopes: Vec<Vec<Plane>> = tools
        .iter()
        .map(|tool| tessellate_tool(tool, TOOL_SEGMENTS))
        .collect();
    for (k, polytope) in polytopes.iter().enumerate() {
        let (tier, placement) = placements[k];
        // An invalid tool has no polytope and no box; a tool wholly beyond a stone
        // plane has no volume in the stone, so neither needs a mesh.
        let removed = tool_bounds(&tools[k], TOOL_SEGMENTS)
            .filter(|bounds| {
                !polytope.is_empty() && !outside_stone(&Bound::Obb(bounds), planes, eps)
            })
            .and_then(|bounds| stone.clipped(&[(polytope.as_slice(), &bounds)]))
            .filter(|(mesh, _)| mesh_volume(mesh) > min_removed);
        let Some((removed, kept)) = removed else {
            warnings.push(ManufacturabilityWarning::ToolMissesStone { tier, placement });
            continue;
        };

        // `kept[id]` is the flat plane of mesh facet `id < kept.len()`; the rest are tool facets.
        let areas = facet_areas(&removed);
        if !areas
            .iter()
            .any(|(&id, &area)| id < kept.len() && area > contact_floor)
        {
            // A tool that opens into another tool's cavity is reached through it.
            let opens_into_a_tool = overlaps.iter().any(|warning| {
                matches!(warning, ManufacturabilityWarning::ToolsOverlap { a, b } if *a == k || *b == k)
            });
            if !opens_into_a_tool {
                warnings.push(ManufacturabilityWarning::ToolEnclosed { tier, placement });
            }
            continue;
        }
        let touched: Vec<usize> = areas
            .into_iter()
            .filter(|&(id, area)| id < kept.len() && area >= area_threshold)
            .map(|(id, _)| kept[id])
            .collect();
        let stroke_axis = (tools[k].sweep_kind != 0).then(|| tool_axis_f64(&tools[k]));
        if let Some(facet) = broken_through_facet(planes, &touched, stroke_axis) {
            warnings.push(ManufacturabilityWarning::ToolBreaksThrough {
                tier,
                placement,
                facet,
            });
        }

        let mut removes_hull_vertex = false;
        for (vertex, &v) in vertices.iter().enumerate() {
            if !polytope.iter().all(|&(n, m)| n.dot(v) - m < -eps) {
                continue;
            }
            if planes_meeting_at(planes, preform_len, v, eps) >= 3 {
                warnings.push(ManufacturabilityWarning::ToolRemovesMeet {
                    tier,
                    placement,
                    vertex,
                });
            }
            removes_hull_vertex |= sets_extent(v, (lo, hi), eps, shrunk);
        }
        if removes_hull_vertex {
            warnings.push(ManufacturabilityWarning::ToolRemovesHullVertex { tier, placement });
        }
    }

    warnings.extend(overlaps);
    if let (SolidStatus::Closed(flat), Some(carved)) = (&flat_status, &carved) {
        warnings.extend(sliver_warnings_of(
            planes.len(),
            flat,
            carved,
            area_threshold,
        ));
    }
    warnings
}

/// The [`Stone`] of `planes` whose corners are `vertices`, with `eps` of slack.
fn stone_around<'a>(planes: &'a [Plane], vertices: &[DVec3], eps: f64) -> Stone<'a> {
    Stone {
        planes,
        lo: vertices
            .iter()
            .fold(DVec3::splat(f64::INFINITY), |a, &v| a.min(v)),
        hi: vertices
            .iter()
            .fold(DVec3::splat(f64::NEG_INFINITY), |a, &v| a.max(v)),
        slack: eps,
    }
}

/// How many of the authored planes after the first `preform_len` pass within `eps` of `v`.
fn planes_meeting_at(planes: &[(DVec3, f64)], preform_len: usize, v: DVec3, eps: f64) -> usize {
    planes[preform_len.min(planes.len())..]
        .iter()
        .filter(|&&(n, m)| (n.dot(v) - m).abs() <= eps)
        .count()
}

/// Whether the vertex `v` sets an extent of the stone `(lo, hi)` that the carved stone lost.
///
/// With no carved mesh to compare (`shrunk` is `None`), a removed extreme vertex is taken to
/// shrink the stone.
fn sets_extent(
    v: DVec3,
    (lo, hi): (DVec3, DVec3),
    eps: f64,
    shrunk: Option<[[bool; 2]; 3]>,
) -> bool {
    (0..3).any(|axis| {
        let (low_side, high_side) = shrunk.map_or((true, true), |s| s[axis].into());
        (low_side && (v[axis] - lo[axis]).abs() <= eps)
            || (high_side && (v[axis] - hi[axis]).abs() <= eps)
    })
}

/// The flat stone as the concave checks see it: its planes, the axis-aligned box around its
/// vertices, and the slack the bounding tests allow for rounding.
struct Stone<'a> {
    planes: &'a [Plane],
    lo: DVec3,
    hi: DVec3,
    slack: f64,
}

impl Stone<'_> {
    /// The mesh of the stone cut down to where every one of `tools` is (each given as its
    /// polytope's planes and the box around it), if that is a closed solid, and the position
    /// in `self.planes` of each stone plane the mesh was built with: mesh facet `id` below
    /// that list's length is the stone plane `kept[id]`, any later id is a tool facet.
    ///
    /// Leaves out the planes that cannot shape the result ([`needed_planes`]): a stone plane
    /// some tool lies strictly inside, and a tool plane the stone's box, or another tool's
    /// box, lies strictly inside.
    fn clipped(&self, tools: &[(&[Plane], &ToolBounds)]) -> Option<(SolidMesh, Vec<usize>)> {
        let boxes: Vec<Bound<'_>> = tools
            .iter()
            .map(|&(_, bounds)| Bound::Obb(bounds))
            .collect();
        let kept = needed_planes(self.planes, &boxes, self.slack);
        let mut all: Vec<Plane> = kept.iter().map(|&index| self.planes[index]).collect();
        let stone_box = Bound::Aabb {
            lo: self.lo,
            hi: self.hi,
        };
        for (position, &(polytope, _)) in tools.iter().enumerate() {
            let mut others = vec![stone_box];
            others.extend(
                boxes
                    .iter()
                    .enumerate()
                    .filter(|&(other, _)| other != position)
                    .map(|(_, &bound)| bound),
            );
            all.extend(
                needed_planes(polytope, &others, self.slack)
                    .into_iter()
                    .map(|index| polytope[index]),
            );
        }
        match build_solid_mesh(&all) {
            SolidStatus::Closed(mesh) => Some((mesh, kept)),
            _ => None,
        }
    }
}

/// `ToolsOverlap` for every pair of tools that remove common volume from the stone.
///
/// The tools are the coarse ([`OVERLAP_SEGMENTS`]) polytopes. A pair whose boxes are
/// separated, or a tool wholly outside the stone, cannot overlap inside it, so only nearby
/// pairs pay for a mesh.
fn overlap_warnings(
    stone: &Stone<'_>,
    tools: &[ToolPrimitive],
    min_removed: f64,
) -> Vec<ManufacturabilityWarning> {
    let mut warnings = Vec::new();
    let coarse: Vec<Option<(Vec<Plane>, ToolBounds)>> = tools
        .iter()
        .map(|tool| {
            let bounds = tool_bounds(tool, OVERLAP_SEGMENTS)?;
            let polytope = tessellate_tool(tool, OVERLAP_SEGMENTS);
            (!polytope.is_empty()
                && !outside_stone(&Bound::Obb(&bounds), stone.planes, stone.slack))
            .then_some((polytope, bounds))
        })
        .collect();
    for (a, first) in coarse.iter().enumerate() {
        let Some((polytope_a, box_a)) = first else {
            continue;
        };
        for (offset, second) in coarse[a + 1..].iter().enumerate() {
            let Some((polytope_b, box_b)) = second else {
                continue;
            };
            if boxes_separated(box_a, box_b, stone.slack) {
                continue;
            }
            let overlap = stone
                .clipped(&[
                    (polytope_a.as_slice(), box_a),
                    (polytope_b.as_slice(), box_b),
                ])
                .is_some_and(|(mesh, _)| mesh_volume(&mesh) > min_removed);
            if overlap {
                warnings.push(ManufacturabilityWarning::ToolsOverlap {
                    a,
                    b: a + 1 + offset,
                });
            }
        }
    }

    warnings
}

/// `ConcaveSliver` for every facet the tools leave smaller than `area_threshold`, from the
/// flat stone's mesh and the carved stone's (`plane_count` flat planes come first in the
/// carved mesh's facet ids).
fn sliver_warnings_of(
    plane_count: usize,
    flat: &SolidMesh,
    carved: &SolidMesh,
    area_threshold: f64,
) -> Vec<ManufacturabilityWarning> {
    let mut warnings = Vec::new();
    let flat_areas = facet_areas(flat);
    for (id, area) in facet_areas(carved) {
        let was_big_enough =
            id >= plane_count || flat_areas.get(&id).is_some_and(|&a| a >= area_threshold);
        if was_big_enough && area > 0.0 && area < area_threshold {
            warnings.push(ManufacturabilityWarning::ConcaveSliver { facet: id });
        }
    }
    warnings
}

/// [`sliver_warnings_of`] for planes and tools alone, building both meshes.
#[cfg(test)]
fn sliver_warnings(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    area_threshold: f64,
) -> Vec<ManufacturabilityWarning> {
    if let (SolidStatus::Closed(flat), SolidStatus::Closed(carved)) = (
        build_solid_mesh(planes),
        build_solid_mesh_geom(planes, tools),
    ) {
        sliver_warnings_of(planes.len(), &flat, &carved, area_threshold)
    } else {
        Vec::new()
    }
}
