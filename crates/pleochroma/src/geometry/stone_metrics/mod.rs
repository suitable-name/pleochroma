//! Deterministic physical measurement of a faceted stone from its plane
//! arrangement.
//!
//! Wrong mast configurations are *self-consistent*: every tier of a wrong solve is
//! still vertex-incident, so nothing inside the arrangement separates right from
//! wrong. The proportions printed on a real diagram (`Vol/W^3`, `L/W`, `C/W`,
//! `P/W`, `H/W`) are **external** constraints: a candidate configuration either
//! reproduces them or it does not. [`measure_solid`] computes those same figures
//! from a plane arrangement -- deterministically, in `f64`, with no convex-hull
//! library. [`super::brep`] uses this module's [`vertices`] walk for the same
//! reason; the meet solver must not depend on `brep`.
//!
//! The mechanism: enumerate the solid's vertices as feasible triple
//! intersections of the planes (the same primitive `meet_solver` uses), then
//! reconstruct each facet's polygon by collecting the vertices on its plane and
//! ordering them by angle. Volume comes from the divergence theorem
//! (`V = (1/3) * sum over faces of offset * area`, exact for outward-oriented
//! planes), heights from vertex `y` extents against the girdle band, and
//! width/length from the girdle outline's `x`/`z` extents (axis-aligned, and
//! rotating-caliper as a cross-check; the printed figures use the axis convention,
//! see [`ExternalProportions`]).
//!
//! Entry points: [`measure_solid`] / [`measure_solid_with_vertices`] for the figures,
//! [`build_solid_mesh`] for the mesh, and [`build_solid_mesh_and_measure`] /
//! [`build_solid_mesh_and_measure_with_vertices`] for both from one arrangement
//! (one vertex enumeration, one face ring per plane; results bit-identical to the
//! separate calls). Optimizer candidate evaluation, result scoring and Retarget
//! analysis want both and should use the combined pair.
//!
//! Split into: [`types`] (the reported data shapes), [`vertices`] (plane-
//! arrangement vertex enumeration and dedup, shared by both entry points),
//! `arrangement` (the shared dedup + normalise + enumerate step), `face_rings` (the
//! per-plane face rings, chained from the corners' shared edges), `closing` (the closed shell,
//! without the planes that only touch the solid), [`measure`] ([`measure_solid`] itself), [`mesh`] ([`build_solid_mesh`] and
//! face reconstruction), [`concave`] (the tool-carved mesh behind
//! [`build_solid_mesh_geom`]), [`caliper`] (the rotating-caliper cross-check), and
//! [`proportions`] ([`StoneProportions`], the cutter-facing readout).

mod arrangement;
mod binding;
#[cfg(any(test, feature = "solid-build-probe"))]
mod build_probe;
mod caliper;
mod closing;
mod concave;
mod face_rings;
mod measure;
mod mesh;
mod proportions;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_arrangement;
#[cfg(test)]
mod tests_binding;
#[cfg(test)]
mod tests_score;
mod triples;
mod types;
mod vertices;

#[cfg(any(test, feature = "solid-build-probe"))]
pub use build_probe::{SolidBuildCounts, count_solid_builds};
pub use caliper::{CaliperFrame, caliper_frame};
pub use concave::ToolBounds;
pub use measure::{
    measure_solid, measure_solid_checked, measure_solid_with_vertices,
    measure_solid_with_vertices_checked,
};
pub use mesh::{
    TOOL_ICOSPHERE_LEVEL, TOOL_SEGMENTS, build_solid_mesh, build_solid_mesh_geom,
    build_solid_mesh_geom_from_flat, build_solid_mesh_geom_from_flat_with_volume,
    build_solid_mesh_geom_owned, build_solid_mesh_owned, mesh_volume, tessellate_tool, tool_bounds,
};
pub use proportions::StoneProportions;
pub use triples::{
    FeasiblePlaneTriple, FeasibleTripleError, feasible_plane_triples,
    feasible_plane_triples_checked,
};
pub use types::{ExternalProportions, SolidIncompleteReason, SolidMesh, SolidMetrics, SolidStatus};

// Shared with `geometry::brep`, which reconstructs its B-rep from the same
// deterministic arrangement walk (see that module's docs).
pub(super) use measure::max_abs_offset;
#[cfg(test)]
pub(super) use vertices::for_each_feasible_triple;
pub(super) use vertices::{TripleWalkFailure, escaping_planes_with_budget, walk_feasible_triples};

use super::girdle::GIRDLE_NORMAL_Y_EPSILON;

/// How many plane-arrangement vertex walks (the expensive step of [`build_solid_mesh`],
/// [`measure_solid`] and [`build_solid_mesh_and_measure`]) the calling thread has made so far.
///
/// A counter for tests of the mechanism: a caller that wants the mesh and the measures of
/// the same planes pays one walk, not two. Take the difference around the work.
#[must_use]
pub fn arrangement_walk_count() -> usize {
    vertices::FEASIBLE_VERTEX_CALLS.with(std::cell::Cell::get)
}

/// The mesh and the measures of one plane arrangement, from ONE arrangement and ONE
/// set of face rings.
///
/// Bit for bit equal to `(build_solid_mesh(planes), measure_solid(planes))`, but the
/// plane dedup, the vertex enumeration (the expensive step) and each plane's face ring
/// run once. The second element is `None` exactly
/// when [`measure_solid`] would return `None`.
///
/// Use this wherever both are wanted for the same planes: optimizer candidate
/// evaluation, result scoring, Retarget analysis. A caller that needs only one of the
/// two should keep calling [`build_solid_mesh`] or [`measure_solid`].
#[must_use]
pub fn build_solid_mesh_and_measure(
    planes: &[(glam::DVec3, f64)],
) -> (SolidStatus, Option<SolidMetrics>) {
    build_and_measure(planes, 0, |_, metrics| Ok(metrics))
}

/// [`build_solid_mesh_and_measure`] plus the solid's distinct vertices.
///
/// For callers of [`measure_solid_with_vertices`]: bit for bit equal to
/// `(build_solid_mesh(planes), measure_solid_with_vertices(planes))` from one
/// arrangement.
#[must_use]
pub fn build_solid_mesh_and_measure_with_vertices(
    planes: &[(glam::DVec3, f64)],
) -> (SolidStatus, Option<(SolidMetrics, Vec<glam::DVec3>)>) {
    build_solid_mesh_and_measure_with_vertices_owned(planes, 0)
}

/// Like [`build_solid_mesh_and_measure_with_vertices`], with face ownership rules.
///
/// The rules are those of [`build_solid_mesh_owned`]. The first `preform_count` planes are
/// preform walls. A coincident cut owns the face in the mesh, while the
/// measurements and distinct vertices use the same geometry as [`measure_solid_with_vertices`].
#[must_use]
pub fn build_solid_mesh_and_measure_with_vertices_owned(
    planes: &[(glam::DVec3, f64)],
    preform_count: usize,
) -> (SolidStatus, Option<(SolidMetrics, Vec<glam::DVec3>)>) {
    build_and_measure(planes, preform_count, |arr, metrics| {
        measure::scaled_vertices(arr).map(|vertices| (metrics, vertices))
    })
}

fn build_and_measure<T>(
    planes: &[(glam::DVec3, f64)],
    preform_count: usize,
    collect: impl FnOnce(&arrangement::Arrangement, SolidMetrics) -> Result<T, SolidIncompleteReason>,
) -> (SolidStatus, Option<T>) {
    let closing::Shell { arr, rings, volume } =
        match arrangement::arrange_shell(planes, preform_count) {
            Ok(shell) => shell,
            Err(status) => return (*status, None),
        };
    let status = mesh::mesh_from_arrangement_with_volume(&arr, &rings, volume);
    if !matches!(status, SolidStatus::Closed(_)) {
        return (status, None);
    }
    match measure::measure_from_arrangement_with_volume(&arr, &rings, volume)
        .map(|metrics| collect(&arr, metrics))
        .transpose()
    {
        Ok(measured) => (status, measured),
        Err(reason) => (SolidStatus::Incomplete { reason }, None),
    }
}

// One definition of the blank box half-extent (a solid that reaches it is
// unbounded -- a schedule missing its closing planes -- which [`measure_solid`]
// reports as `None`), the feasibility slack (a vertex may poke this far beyond a
// plane and still count as part of the solid) and the minimum triple
// determinant, shared with the meet solver's own candidate enumeration.
pub(super) use super::meet_solver::{BLANK_HALF_EXTENT, EPS_FEAS, MIN_TRIPLE_DET};

/// A vertex within this absolute distance of a plane counts as lying on its
/// face. Sized to cover [`EPS_FEAS`] feasibility drift and `VERTEX_DEDUP`
/// merging; the resulting polygon-corner error is quadratically small in it.
#[cfg(test)]
const EPS_FACE: f64 = 2e-5;

/// Two candidate vertices within this distance (per axis) are one vertex.
#[cfg(test)]
const VERTEX_DEDUP: f64 = 1e-6;

/// `|normal.y|` at or below this means a vertical (girdle) plane.
///
/// Classifies `f32`-derived normals widened to `f64`, hence the `1e-3` noise
/// floor. The meet solver classifies exact `f64` schedule angles with `1e-6`.
///
/// Shares [`super::girdle::GIRDLE_NORMAL_Y_EPSILON`]: this module's planes carry
/// the same `f32` normalisation noise, so both must classify a facet alike.
const GIRDLE_NY: f64 = GIRDLE_NORMAL_Y_EPSILON as f64;

/// `normal.y` at or above this counts as a flat table facet: an outward
/// normal within this of straight up (`+Y`) -- the horizontal-plane
/// counterpart to [`GIRDLE_NY`]'s vertical-plane threshold.
const TABLE_NY: f64 = 1.0 - 1e-6;

/// Rounds a design's representative absolute scale (the largest `|m|`
/// among its planes) to the nearest power of two. [`measure_solid`] and
/// [`build_solid_mesh`] divide every plane offset by this before running any
/// vertex-arrangement geometry, and multiply their length/volume results back
/// by it afterward. The broad feasibility filter and bounding blank are tuned
/// for offsets of order 1,
/// so a design at a very different absolute scale would otherwise make them too
/// tight or too
/// loose. Non-finite or non-positive input (an empty plane list, or every
/// offset exactly `0.0`) falls back to `1.0`, i.e. no normalisation.
/// `scale == 1.0` (or already an exact power of two) makes this `1.0` exactly,
/// so every division/multiplication by it is a bit-exact no-op.
///
/// Computed from the IEEE exponent and mantissa (`scale = m * 2^k`, `m` in
/// `[1, 2)`; the result is `2^k` when `m < sqrt(2)`, else `2^(k+1)`), with no
/// platform `log2`/`powi`. The exponent is clamped to the normal range.
///
/// A subnormal input is not a no-op: it is lifted by `2^64` into the normal range, its
/// exponent is read there and the lift is subtracted again, so it rounds like any other
/// positive value. Only zero, a negative value, NaN and infinity return `1.0`. The callers
/// pass the largest `|offset|` of the planes, so a subnormal reaches this only when every
/// offset of the design is subnormal.
pub(super) fn pow2_scale_norm(scale: f64) -> f64 {
    const MANTISSA: u64 = (1 << 52) - 1;
    /// 2^64, lifts a subnormal into the normal range.
    const SUBNORMAL_LIFT: f64 = 18_446_744_073_709_551_616.0;
    if !(scale.is_finite() && scale > 0.0) {
        return 1.0;
    }
    // `scale` is positive, so the sign bit is clear and `bits >> 52` is the biased exponent.
    let raw = scale.to_bits();
    let (bits, lift) = if raw >> 52 == 0 {
        ((scale * SUBNORMAL_LIFT).to_bits(), 64_i64)
    } else {
        (raw, 0_i64)
    };
    let biased = i64::from(u16::try_from(bits >> 52).unwrap_or(1023));
    let mantissa = f64::from_bits((bits & MANTISSA) | (1023_u64 << 52));
    let mut exponent = biased - 1023 - lift;
    if mantissa >= std::f64::consts::SQRT_2 {
        exponent += 1;
    }
    let biased_out = u64::try_from((exponent + 1023).clamp(1, 2046)).unwrap_or(1023);
    f64::from_bits(biased_out << 52)
}
