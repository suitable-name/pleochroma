//! The planner's candidate designs and their convex outlines.
//!
//! The rows of the extents cache that make a plannable design, and the cached hulls rotated
//! into each design's caliper frame and centred on their bounding boxes for the exact
//! single-stone fit.

use crate::rough_plan::{CandidateDesign, DesignHull, DesignPlacement, orientation::ResolvedRule};
use pleochroma::geometry::stone_metrics::caliper_frame;
use pleochroma_vault::model::{
    solid_extents::{SolidExtents, SolidExtentsSource, StoredSolidExtents},
    solid_hull::SolidHull,
};
use std::collections::{BTreeMap, BTreeSet};
use tracing::debug;

/// The relative disagreement allowed between a hull's box and the cached caliper extents.
const EXTENT_TOLERANCE: f64 = 1e-6;

/// The rounding of an `f32` coordinate as a multiple of its magnitude (with margin). A
/// design authored far from the origin loses that much when its hull is stored as `f32`.
const F32_ROUNDING: f64 = 4.0 * 1.192_092_9e-7;

/// Shown when the source has designs but every one of them is excluded from the planner.
pub const ALL_EXCLUDED_MESSAGE: &str = "Every candidate design is excluded from planning. \
     Restore one under Candidate Designs, or widen the filter.";

/// The ids a run plans, and how many of the source's designs were left out
/// because they are excluded from the planner.
#[derive(Debug, PartialEq, Eq)]
pub struct Candidates {
    /// The plannable ids, sorted ascending and unique.
    pub ids: Vec<i64>,
    /// How many ids of the source were excluded.
    pub excluded: usize,
}

/// `ids` without the members of `excluded`, and how many were removed. The order of `ids`
/// is kept.
#[must_use]
pub fn without_excluded(ids: Vec<i64>, excluded: &BTreeSet<i64>) -> (Vec<i64>, usize) {
    let before = ids.len();
    let kept: Vec<i64> = ids
        .into_iter()
        .filter(|id| !excluded.contains(id))
        .collect();
    let removed = before - kept.len();
    (kept, removed)
}

/// The message for a source that left no design to plan: the two plain ones when nothing
/// was excluded, [`ALL_EXCLUDED_MESSAGE`] when the exclusions emptied it.
#[must_use]
pub const fn no_candidates_message(filtered: bool, excluded: usize) -> &'static str {
    if excluded > 0 {
        ALL_EXCLUDED_MESSAGE
    } else if filtered {
        "No designs match the current filters."
    } else {
        "The library has no designs yet."
    }
}

/// The plannable designs: rows measured from a design file whose figures are all finite
/// and positive, in `entry_id` order.
#[must_use]
pub fn candidates_from(stored: &BTreeMap<i64, StoredSolidExtents>) -> Vec<CandidateDesign> {
    stored
        .iter()
        .filter_map(|(&entry_id, row)| {
            if row.source != SolidExtentsSource::DesignFile {
                return None;
            }
            let extents = row.extents?;
            // Checked on the stored figures: `f64::min` and `max` treat a NaN operand as
            // absent, so a NaN caliper would otherwise come out as a finite pair.
            let usable = [
                extents.width_caliper,
                extents.length_caliper,
                extents.height,
                extents.volume,
            ]
            .iter()
            .all(|figure| figure.is_finite() && *figure > 0.0);
            usable.then(|| CandidateDesign {
                entry_id,
                width: extents.width_caliper.min(extents.length_caliper),
                length: extents.width_caliper.max(extents.length_caliper),
                height: extents.height,
                volume: extents.volume,
                orientation: None,
            })
        })
        .collect()
}

/// The hulls that can be fitted, and what became of the designs that have none.
#[derive(Debug, Default)]
pub struct PreparedHulls {
    /// One hull per distinct usable design, in entry-id order.
    pub hulls: Vec<DesignHull>,
    /// Designs dropped because the hull is corrupt or no longer matches the cached
    /// extents (a stale cache).
    pub stale: usize,
    /// Designs whose hull has no usable outline (fewer than three points, or collinear).
    pub skipped: usize,
    /// Designs whose hull, volume and width equal those of an earlier (lower id) design
    /// bit for bit. Fitting the twin again would only repeat the same layout, so the
    /// first one stands for both.
    pub duplicates: usize,
}

/// The bits of everything the fit reads from a hull, for telling exact twins apart.
fn fit_key(hull: &DesignHull) -> Vec<u64> {
    let mut key = Vec::with_capacity(2 + 3 * hull.vertices.len());
    key.push(hull.volume.to_bits());
    key.push(hull.width.to_bits());
    key.extend(hull.vertices.iter().flatten().map(|c| c.to_bits()));
    key
}

/// A point set rotated into the caliper frame, not yet centred.
pub struct CaliperOutline {
    /// The rotated points.
    pub vertices: Vec<[f64; 3]>,
    /// The smallest coordinate of each axis.
    min: [f64; 3],
    /// The largest coordinate of each axis.
    max: [f64; 3],
    /// The direction `(x, z)` of the caliper width in the design frame, which the rotation
    /// turns onto x.
    pub width_dir: [f64; 2],
}

impl CaliperOutline {
    /// The bounding box's size `[width, height, length]`.
    #[must_use]
    pub fn size(&self) -> [f64; 3] {
        [0, 1, 2].map(|i| self.max[i] - self.min[i])
    }

    /// The centre of the bounding box.
    #[must_use]
    pub fn centre(&self) -> [f64; 3] {
        [0, 1, 2].map(|i| self.min[i].midpoint(self.max[i]))
    }

    /// The largest coordinate magnitude.
    fn magnitude(&self) -> f64 {
        self.vertices
            .iter()
            .flatten()
            .fold(0.0_f64, |largest, c| largest.max(c.abs()))
    }

    /// The vertices with the bounding-box centre moved to the origin.
    fn centred(&self) -> Vec<[f64; 3]> {
        let centre = self.centre();
        self.vertices
            .iter()
            .map(|v| [v[0] - centre[0], v[1] - centre[1], v[2] - centre[2]])
            .collect()
    }
}

/// What became of one cached hull.
#[derive(Debug)]
pub enum Prepared {
    /// The hull the fit places.
    Ready(DesignHull),
    /// No usable outline (too few or collinear points): the design is not fitted.
    Skipped,
    /// The hull is corrupt or disagrees with the cached extents.
    Stale,
}

/// Grows the box `min..max` to contain `point`.
fn widen_bounds(min: &mut [f64; 3], max: &mut [f64; 3], point: [f64; 3]) {
    for ((low, high), value) in min.iter_mut().zip(max.iter_mut()).zip(point) {
        *low = low.min(value);
        *high = high.max(value);
    }
}

/// Turns `point` about the y axis so the caliper width direction `(wx, wz)` becomes x and
/// the length z (a proper rotation, so a stone is not mirrored).
#[must_use]
pub fn to_caliper_frame(point: [f64; 3], width_dir: [f64; 2]) -> [f64; 3] {
    let [wx, wz] = width_dir;
    let [px, py, pz] = point;
    [px.mul_add(wx, pz * wz), py, (-px).mul_add(wz, pz * wx)]
}

/// Rotates `points` (a design's hull or facet corners) into the caliper frame of their
/// x/z outline. `None` for a degenerate outline.
#[must_use]
pub fn rotate_into_caliper_frame(points: &[[f64; 3]]) -> Option<CaliperOutline> {
    let outline: Vec<(f64, f64)> = points.iter().map(|p| (p[0], p[2])).collect();
    let width_dir = caliper_frame(&outline)?.width_dir;

    let mut vertices = Vec::with_capacity(points.len());
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for &point in points {
        let rotated = to_caliper_frame(point, width_dir);
        widen_bounds(&mut min, &mut max, rotated);
        vertices.push(rotated);
    }
    Some(CaliperOutline {
        vertices,
        min,
        max,
        width_dir,
    })
}

/// Whether the hull's box `[width, height, length]` matches the cached extents.
///
/// The tolerance is relative, widened by the `f32` rounding of the stored coordinates. Any
/// non-finite figure fails: an infinite one is refused outright (its tolerance would be
/// infinite too) and the comparison is written so that a NaN is "not close".
fn agrees_with_extents(size: [f64; 3], extents: &SolidExtents, slack: f64) -> bool {
    let expected = [
        extents.width_caliper.min(extents.length_caliper),
        extents.height,
        extents.width_caliper.max(extents.length_caliper),
    ];
    size.iter().zip(expected).all(|(&got, want)| {
        let tolerance = EXTENT_TOLERANCE.mul_add(got.max(want).max(1e-12), slack);
        got.is_finite() && want.is_finite() && (got - want).abs() <= tolerance
    })
}

/// The fit hull of one design, or why there is none.
#[must_use]
pub fn prepare_one(entry_id: i64, extents: &SolidExtents, hull: &SolidHull) -> Prepared {
    if hull.vertices.len() < 3 {
        return Prepared::Skipped;
    }
    if hull.vertices.iter().flatten().any(|c| !c.is_finite()) || !extents.volume.is_finite() {
        debug!("Rough planner: dropping design #{entry_id}: its cached hull is not finite");
        return Prepared::Stale;
    }
    let points: Vec<[f64; 3]> = hull.vertices.iter().map(|v| v.map(f64::from)).collect();
    let Some(outline) = rotate_into_caliper_frame(&points) else {
        return Prepared::Skipped;
    };
    let size = outline.size();
    if !agrees_with_extents(size, extents, F32_ROUNDING * outline.magnitude()) {
        debug!(
            "Rough planner: dropping design #{entry_id}: rotated bbox ({:.4}, {:.4}, {:.4}) \
             disagrees with cached extents ({:.4}, {:.4}, {:.4})",
            size[0],
            size[1],
            size[2],
            extents.width_caliper.min(extents.length_caliper),
            extents.height,
            extents.width_caliper.max(extents.length_caliper)
        );
        return Prepared::Stale;
    }
    Prepared::Ready(DesignHull {
        entry_id,
        vertices: outline.centred(),
        volume: extents.volume,
        width: extents.width_caliper.min(extents.length_caliper),
    })
}

/// How the design with outline `hull` sits in its caliper frame.
///
/// The caliper width direction and the centre of the turned outline's bounding box, the two
/// numbers a rule with an azimuth target needs to read a stone's pose in the design's own
/// frame. `None` for a degenerate outline.
#[must_use]
pub fn placement_of(hull: &SolidHull) -> Option<DesignPlacement> {
    if hull.vertices.len() < 3 {
        return None;
    }
    let points: Vec<[f64; 3]> = hull.vertices.iter().map(|v| v.map(f64::from)).collect();
    let outline = rotate_into_caliper_frame(&points)?;
    let placement = DesignPlacement {
        width_dir: outline.width_dir,
        centre_units: outline.centre(),
    };
    placement.is_valid().then_some(placement)
}

/// The placement of every design that has a plannable extents row and a usable hull (by entry id),
/// for the rules with an azimuth target (see [`placement_of`]).
#[must_use]
pub fn design_placements(
    extents_map: &BTreeMap<i64, StoredSolidExtents>,
    hulls_map: &BTreeMap<i64, SolidHull>,
) -> BTreeMap<i64, DesignPlacement> {
    extents_map
        .iter()
        .filter(|(_, stored)| stored.source == SolidExtentsSource::DesignFile)
        .filter_map(|(&entry_id, _)| {
            placement_of(hulls_map.get(&entry_id)?).map(|placement| (entry_id, placement))
        })
        .collect()
}

/// Builds the [`DesignHull`]s of the measured designs from the cached extents and hulls.
///
/// Each hull is rotated by its rotating-caliper direction so the width lies along x and
/// the length along z, and centred on its bounding box. A design is dropped when its
/// rotated box disagrees with the cached caliper extents (a stale cache) or the cached
/// data is not finite; a design without a hull is simply not fitted. A design whose fit
/// hull equals an earlier one's bit for bit is left out as a duplicate.
#[must_use]
pub fn prepare_design_hulls(
    extents_map: &BTreeMap<i64, StoredSolidExtents>,
    hulls_map: &BTreeMap<i64, SolidHull>,
) -> PreparedHulls {
    prepare_design_hulls_ruled(extents_map, hulls_map, &|_| None)
}

/// [`prepare_design_hulls`] where two designs of one outline are twins only when they are cut
/// under the same resolved orientation rule (`rule_of`).
///
/// A Required and an Ignore design of one shape fit differently, so each keeps its own hull.
#[must_use]
pub fn prepare_design_hulls_ruled(
    extents_map: &BTreeMap<i64, StoredSolidExtents>,
    hulls_map: &BTreeMap<i64, SolidHull>,
    rule_of: &dyn Fn(i64) -> Option<ResolvedRule>,
) -> PreparedHulls {
    let mut prepared = PreparedHulls::default();
    let mut seen: BTreeMap<Vec<u64>, Vec<Option<ResolvedRule>>> = BTreeMap::new();
    for (&entry_id, stored) in extents_map {
        if stored.source != SolidExtentsSource::DesignFile {
            continue;
        }
        let (Some(extents), Some(hull)) = (&stored.extents, hulls_map.get(&entry_id)) else {
            continue;
        };
        match prepare_one(entry_id, extents, hull) {
            Prepared::Ready(design_hull) => {
                let rule = rule_of(entry_id);
                let rules = seen.entry(fit_key(&design_hull)).or_default();
                if rules.contains(&rule) {
                    prepared.duplicates += 1;
                } else {
                    rules.push(rule);
                    prepared.hulls.push(design_hull);
                }
            }
            Prepared::Skipped => prepared.skipped += 1,
            Prepared::Stale => prepared.stale += 1,
        }
    }
    prepared
}

#[cfg(test)]
mod tests;
