//! [`measure_solid`]: the external-verification entry point that reduces a
//! plane arrangement to the same dimensionless figures a faceting diagram
//! prints.

use glam::DVec3;

use super::{
    GIRDLE_NY,
    arrangement::{ArrangeFailure, Arrangement, try_arrange_shell, try_vec},
    caliper::caliper_extents,
    closing::Shell,
    mesh::FaceRing,
    types::{SolidIncompleteReason, SolidMetrics},
};

/// The largest `|m|` among `planes`, NaN-propagating.
///
/// Picks the representative scale for `pow2_scale_norm`. NaN propagates so a
/// non-finite offset cannot vanish into a plausible scale (the same fold as
/// `meet_solver::SolveContext::new`).
pub(in crate::geometry) fn max_abs_offset(planes: &[(DVec3, f64)]) -> f64 {
    planes
        .iter()
        .map(|&(_, m)| m.abs())
        .fold(0.0_f64, |acc, v| {
            if acc.is_nan() || v.is_nan() {
                f64::NAN
            } else {
                acc.max(v)
            }
        })
}

/// Measures the solid bounded by `planes` (`n . x <= m`, unit outward normals).
///
/// Returns `None` when the solid is degenerate or unbounded: fewer than four
/// distinct vertices, zero/negative volume, or any vertex escaping to the
/// bounding blank (a schedule missing its closing planes).
///
/// Deterministic by construction: plain nested loops over the given plane
/// order, total-order sorts, no hashing, no convex-hull library. Two calls with
/// identical inputs produce byte-identical results.
///
/// Every plane offset is divided by `pow2_scale_norm` of the arrangement's
/// representative scale before the geometry runs, because its epsilons are
/// absolute and tuned for order-1 masts. Lengths and volume are multiplied back
/// by the same factor, so the figures stay in `planes`' own units.
///
/// Cached measurements: the Rough Planner stores these figures in the catalogue
/// database. A change to the measuring rule (caliper algorithm, plane handling,
/// epsilons or this normalisation) must bump
/// `pleochroma_vault::model::solid_extents::SOLID_EXTENTS_VERSION`, so stored rows
/// count as missing and are re-measured. Restructuring that keeps the rule, such
/// as the shared arrangement behind
/// [`build_solid_mesh_and_measure`](super::build_solid_mesh_and_measure), does not.
#[must_use]
pub fn measure_solid(planes: &[(DVec3, f64)]) -> Option<SolidMetrics> {
    measure_solid_checked(planes).ok().flatten()
}

/// Measures one bounded solid, reporting resource exhaustion separately from
/// the absence of a physically valid measurement.
///
/// # Errors
///
/// Returns an incomplete reason when the arrangement exceeds a resource limit.
pub fn measure_solid_checked(
    planes: &[(DVec3, f64)],
) -> Result<Option<SolidMetrics>, SolidIncompleteReason> {
    measure_with(planes, |_, metrics| Ok(metrics))
}

/// [`measure_solid`] plus the solid's distinct vertices in input units.
#[must_use]
pub fn measure_solid_with_vertices(planes: &[(DVec3, f64)]) -> Option<(SolidMetrics, Vec<DVec3>)> {
    measure_solid_with_vertices_checked(planes).ok().flatten()
}

/// Metrics and distinct vertices, with resource exhaustion separate from
/// the absence of a physically valid measurement.
///
/// # Errors
///
/// Returns an incomplete reason when the arrangement exceeds a resource limit.
pub fn measure_solid_with_vertices_checked(
    planes: &[(DVec3, f64)],
) -> Result<Option<(SolidMetrics, Vec<DVec3>)>, SolidIncompleteReason> {
    measure_with(planes, |arr, metrics| {
        scaled_vertices(arr).map(|vertices| (metrics, vertices))
    })
}

fn measure_with<T>(
    planes: &[(DVec3, f64)],
    collect: impl FnOnce(&Arrangement, SolidMetrics) -> Result<T, SolidIncompleteReason>,
) -> Result<Option<T>, SolidIncompleteReason> {
    let Shell { arr, rings, volume } = match try_arrange_shell(planes, 0) {
        Ok(shell) => shell,
        Err(ArrangeFailure::Incomplete(reason)) => return Err(reason),
        Err(ArrangeFailure::TooFewVertices(_) | ArrangeFailure::Unbounded { .. }) => {
            return Ok(None);
        }
    };
    measure_from_arrangement_with_volume(&arr, &rings, volume)
        .map(|metrics| collect(&arr, metrics))
        .transpose()
}

#[cfg(test)]
thread_local! {
    pub(super) static SCALED_VERTEX_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn scaled_vertices(arr: &Arrangement) -> Result<Vec<DVec3>, SolidIncompleteReason> {
    let mut scaled = try_vec(arr.verts.len())?;
    scaled.extend(arr.verts.iter().map(|vertex| vertex.v * arr.scale));
    #[cfg(test)]
    SCALED_VERTEX_COPIES.with(|count| count.set(count.get() + scaled.len()));
    Ok(scaled)
}

pub(super) fn measure_from_arrangement_with_volume(
    arr: &Arrangement,
    rings: &[FaceRing],
    normalized_volume: f64,
) -> Option<SolidMetrics> {
    #[cfg(any(test, feature = "solid-build-probe"))]
    if arr.observed {
        super::build_probe::record(|counts| counts.measurements += 1);
    }
    let verts = &arr.verts;
    let scale = arr.scale;
    let volume = normalized_volume * scale * scale * scale;
    if !(volume.is_finite() && volume > 0.0) {
        return None;
    }

    let y_max = verts
        .iter()
        .map(|s| s.v.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let y_min = verts.iter().map(|s| s.v.y).fold(f64::INFINITY, f64::min);

    let (mut girdle_top, mut girdle_bottom) = (f64::NEG_INFINITY, f64::INFINITY);
    for (&(normal, _), face) in arr.deduped.iter().zip(rings) {
        if normal.y.abs() > GIRDLE_NY * normal.length() {
            continue;
        }
        if let Some((ring, _)) = face {
            for vertex in ring {
                girdle_top = girdle_top.max(vertex.y);
                girdle_bottom = girdle_bottom.min(vertex.y);
            }
        }
    }
    let has_girdle = girdle_top > girdle_bottom;

    let x_max = verts
        .iter()
        .map(|s| s.v.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let x_min = verts.iter().map(|s| s.v.x).fold(f64::INFINITY, f64::min);
    let z_max = verts
        .iter()
        .map(|s| s.v.z)
        .fold(f64::NEG_INFINITY, f64::max);
    let z_min = verts.iter().map(|s| s.v.z).fold(f64::INFINITY, f64::min);
    let (dx, dz) = (x_max - x_min, z_max - z_min);
    let (width_axis, length_axis) = if dx <= dz { (dx, dz) } else { (dz, dx) };

    let outline: Vec<(f64, f64)> = verts.iter().map(|s| (s.v.x, s.v.z)).collect();
    let (width_caliper, length_caliper) =
        caliper_extents(&outline).unwrap_or((width_axis, length_axis));

    Some(SolidMetrics {
        volume,
        width_axis: width_axis * scale,
        length_axis: length_axis * scale,
        width_caliper: width_caliper * scale,
        length_caliper: length_caliper * scale,
        total_height: (y_max - y_min) * scale,
        crown_height: has_girdle.then_some((y_max - girdle_top) * scale),
        pavilion_depth: has_girdle.then_some((girdle_bottom - y_min) * scale),
        girdle_thickness: has_girdle.then_some((girdle_top - girdle_bottom) * scale),
        vertex_count: verts.len(),
    })
}
