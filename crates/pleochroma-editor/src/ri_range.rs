//! The refractive-index range a design works in, traced at the angles it is cut with.
//!
//! Every bound is for the design as cut: the same facet angles, no retarget. For each index
//! the stone is traced as a flat material (non-dispersive, non-absorbing, isotropic) at the
//! table-up pose and at the eight small-tilt poses of
//! [`pleochroma::color::metrics::small_tilt`]. The low bound is where windowing starts to
//! rise past what the design shows at its own index; the high bound is where the tilted
//! brilliance falls away or extinction climbs. Whether the high bound is shown or only the
//! low one is decided by [`HIGH_BOUND_CALIBRATED`].
//!
//! A traced range is stored in the library beside [`stored_key`], the fixed FNV-1a 64 hash of
//! the stone's geometry and frosting, and [`n0_key`], the design's index in ten-thousandths;
//! the session cache keys on [`cache_key`], the same stream with [`n0_key`] and
//! [`THRESHOLD_VERSION`].
//!
//! Every pose is rated by the pose entry points on the face grid under the standard
//! ([`rating_environment`]). The stored key and the wire name no figure model, since
//! [`THRESHOLD_VERSION`] moves with the figures.

use crate::{rating::rating_environment, verdict::TiltWindowing};
use glam::Vec3;
use std::sync::atomic::{AtomicBool, Ordering};

use pleochroma::{
    color::metrics::{
        FinishedStone, GemOpticalMetrics, StoneOutline, evaluate_gem_optical_metrics_finished_core,
        small_tilt::{SMALL_TILT_POSE_COUNT, small_tilt_camera, small_tilt_mean, small_tilt_poses},
    },
    geometry::StoneGeometry,
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, camera::FACE_UP_PITCH},
    },
};
use pleochroma_solid::{mesh_cache::fnv1a_64, stone::halfspace_words};

/// The version of the thresholds and of the stored key layout; raised when the key or the
/// bounds change, so a stored range of another version is traced again.
pub const THRESHOLD_VERSION: u32 = 4;

/// Whether the high bound is trusted enough to be shown.
///
/// `false`: the app and the sheet say "N and up", the chart draws the high end dashed and marked
/// "uncalibrated", and material lists judge by the low bound only. `true`: the range reads "N to
/// M" and lists judge by both bounds. The calibration checkpoint sets it.
pub const HIGH_BOUND_CALIBRATED: bool = false;

/// The tilt, in degrees, of the small-tilt poses.
pub const SMALL_TILT_DEG: f32 = 10.0;

pub use crate::figure_limits::{
    BRILLIANCE_MARGIN_POINTS, EXTINCTION_LIMIT_PCT, EXTINCTION_MARGIN_POINTS, WINDOWING_LIMIT_PCT,
    WINDOWING_MARGIN_POINTS,
};

/// First index of the grid, in hundredths.
const GRID_FIRST_HUNDREDTHS: u32 = 140;
/// Spacing of the grid, in hundredths.
const GRID_STEP_HUNDREDTHS: u32 = 5;
/// The number of grid indices every range is traced at, before the search for its two ends.
pub const GRID_STEPS: u32 = 27;
/// The lowest index of the grid.
pub const GRID_FIRST_N: f64 = 1.40;
/// The highest index of the grid.
pub const GRID_LAST_N: f64 = 2.70;
/// The resolution a bound is bisected to.
const BISECT_RESOLUTION: f64 = 0.01;
/// Slack for comparing indices that went through floating-point arithmetic.
const EPS: f64 = 1e-9;

/// One index step; every figure in percent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiGridRow {
    /// The refractive index of the flat material.
    pub n: f64,
    /// Windowing with the table up.
    pub windowing_table_up: f32,
    /// Windowing, the mean of the eight small-tilt poses.
    pub windowing_tilt: f32,
    /// Brilliance, the mean of the eight small-tilt poses.
    pub brilliance_tilt: f32,
    /// Extinction, the mean of the eight small-tilt poses.
    pub extinction_tilt: f32,
}

/// The traced range of a design.
#[derive(Debug, Clone, PartialEq)]
pub struct RiRange {
    /// The design's own refractive index.
    pub n0: f64,
    /// The design at its own index.
    pub own: RiGridRow,
    /// Ascending `n`: the 0.05 grid from 1.40 to 2.70 plus the bisection points.
    pub rows: Vec<RiGridRow>,
    /// The lowest probed hundredth that works, or the design's own index when no hundredth
    /// beside it works; `None` for a stone with no geometry.
    pub n_low: Option<f64>,
    /// The highest probed hundredth that works, or the design's own index when no hundredth
    /// beside it works; `None` when none of the grid up to 2.70 fails.
    pub n_high: Option<f64>,
    /// [`THRESHOLD_VERSION`] when the range was traced.
    pub threshold_version: u32,
}

/// Who stated a range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiSource {
    /// The designer, in the file or by hand.
    Designer,
    /// Pleochroma's trace.
    Estimate,
}

/// What a sheet or a chip prints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiStatement {
    /// The low end.
    pub low: f64,
    /// The high end, when one is stated.
    pub high: Option<f64>,
    /// Who stated it.
    pub source: RiSource,
}

/// What a bound search found.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Bound {
    /// The cancel flag was raised.
    Cancelled,
    /// The bound: a whole hundredth that was probed and passed, or the design's own index.
    At(f64),
    /// No index of the grid fails.
    Open,
}

/// A flat material of index `n`: no dispersion, no absorption, isotropic.
#[doc(hidden)]
#[must_use]
pub fn flat_material(n: f64) -> GemMaterial {
    let index = pleochroma::cast::f64_to_f32(n);
    GemMaterial::new_custom("Flat", index, 0.0, 0.0, [0.0; 3])
}

/// The `i`-th grid index.
fn grid_n(i: u32) -> f64 {
    f64::from(GRID_FIRST_HUNDREDTHS + GRID_STEP_HUNDREDTHS * i) / 100.0
}

/// `value` rounded to the nearest 0.01.
fn round_hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// One pose of `stone` in a flat material; `None` when cancelled.
fn measure(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    (yaw, pitch): (f32, f32),
    cancel: &AtomicBool,
) -> Option<GemOpticalMetrics> {
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    Some(evaluate_gem_optical_metrics_finished_core(
        stone,
        material,
        yaw,
        pitch,
        rating_environment(),
    ))
}

/// The nine poses of one index: table up, then the eight small-tilt poses. `None` when
/// cancelled between poses.
///
/// The flag is `false` when any pose found no stone to trace (its figures are placeholders);
/// a range with such a row is not a range ([`compute`] gives no bounds for it).
fn row_at(stone: FinishedStone<'_>, n: f64, cancel: &AtomicBool) -> Option<(RiGridRow, bool)> {
    let material = flat_material(n);
    row_from(n, &mut |pose| measure(stone, &material, pose, cancel))
}

/// The row of index `n` from the reading `rate` gives for each camera `(yaw, pitch)`: table
/// up, then the eight small-tilt poses. `None` as soon as `rate` gives none.
///
/// The flag is `false` when any pose was not measured.
#[doc(hidden)]
pub fn row_from(
    n: f64,
    rate: &mut dyn FnMut((f32, f32)) -> Option<GemOpticalMetrics>,
) -> Option<(RiGridRow, bool)> {
    let table_up = rate((0.0, FACE_UP_PITCH))?;
    let mut measured = table_up.measured;
    let mut brilliance = [0.0f32; SMALL_TILT_POSE_COUNT];
    let mut extinction = [0.0f32; SMALL_TILT_POSE_COUNT];
    let mut windowing = [0.0f32; SMALL_TILT_POSE_COUNT];
    for (slot, &(azimuth, tilt)) in small_tilt_poses(SMALL_TILT_DEG).iter().enumerate() {
        let metrics = rate(small_tilt_camera(azimuth, tilt))?;
        measured &= metrics.measured;
        brilliance[slot] = metrics.brilliance_pct;
        extinction[slot] = metrics.extinction_pct;
        windowing[slot] = metrics.windowing_pct;
    }
    let row = RiGridRow {
        n,
        windowing_table_up: table_up.windowing_pct,
        windowing_tilt: small_tilt_mean(&windowing),
        brilliance_tilt: small_tilt_mean(&brilliance),
        extinction_tilt: small_tilt_mean(&extinction),
    };
    Some((row, measured))
}

/// Whether `row` keeps both windowing limits, given the design's own row.
fn meets_low(row: &RiGridRow, own: &RiGridRow) -> bool {
    let limit = |own_value: f32| WINDOWING_LIMIT_PCT.max(own_value + WINDOWING_MARGIN_POINTS);
    row.windowing_tilt <= limit(own.windowing_tilt)
        && row.windowing_table_up <= limit(own.windowing_table_up)
}

/// Whether `row` keeps tilted brilliance and extinction, given the design's own row.
fn meets_high(row: &RiGridRow, own: &RiGridRow) -> bool {
    row.brilliance_tilt >= own.brilliance_tilt - BRILLIANCE_MARGIN_POINTS
        && row.extinction_tilt
            <= EXTINCTION_LIMIT_PCT.max(own.extinction_tilt + EXTINCTION_MARGIN_POINTS)
}

/// The rows traced so far (every grid index first, then the bisection points) and the design's
/// own row, which is reused for the grid index at the same index.
struct Probe<'a> {
    /// The design's own row, with whether each pose of it had a stone to trace.
    own: (RiGridRow, bool),
    /// Traces one index into its row and whether each pose had a stone to trace.
    trace: &'a mut dyn FnMut(f64) -> Option<(RiGridRow, bool)>,
    /// Every traced row with whether each pose of it had a stone to trace.
    rows: Vec<(RiGridRow, bool)>,
}

impl Probe<'_> {
    /// The row at `n`: the one already traced, the design's own row when `n` is its index, or a
    /// new one from the tracer. `None` when cancelled.
    fn row(&mut self, n: f64) -> Option<RiGridRow> {
        if let Some((found, _)) = self.rows.iter().find(|(row, _)| (row.n - n).abs() < EPS) {
            return Some(*found);
        }
        if (self.own.0.n - n).abs() < EPS {
            self.rows.push(self.own);
            return Some(self.own.0);
        }
        let traced = (self.trace)(n)?;
        self.rows.push(traced);
        Some(traced.0)
    }
}

/// Halves the interval between an index that fails (`bad`) and one that works (`good`), both
/// given in whole hundredths, until they are one hundredth apart; returns the working end in
/// hundredths. `None` when cancelled.
///
/// Every index probed is a whole hundredth, so the result is the first hundredth that works
/// and not a bracket of it.
fn bisect(mut bad: f64, mut good: f64, meets: &mut dyn FnMut(f64) -> Option<bool>) -> Option<f64> {
    let stop = BISECT_RESOLUTION.mul_add(100.0, 0.5);
    // Each step halves the gap, so 64 steps end any gap an index range can have.
    for _ in 0..64 {
        if (bad - good).abs() <= stop {
            break;
        }
        let mid = good + ((bad - good) / 2.0).trunc();
        if meets(mid / 100.0)? {
            good = mid;
        } else {
            bad = mid;
        }
    }
    Some(good)
}

/// The low bound: walks the grid down from `n0` to the first index that fails, then bisects.
/// `meets` answers whether an index keeps the low limits; `None` is a cancel.
///
/// A bound is a hundredth that was probed and passed, or `n0` itself when no hundredth beside
/// it works: when the grid walk has found no passing index, the first whole hundredth below
/// `n0` is probed.
fn search_low(n0: f64, meets: &mut dyn FnMut(f64) -> Option<bool>) -> Bound {
    let mut good = n0;
    for i in (0..GRID_STEPS).rev() {
        let n = grid_n(i);
        if n >= n0 - EPS {
            continue;
        }
        match meets(n) {
            None => return Bound::Cancelled,
            Some(true) => good = n,
            Some(false) => {
                let bad_h = (n * 100.0).round();
                let good_h = if (good - n0).abs() < EPS {
                    let top_h = n0.mul_add(100.0, EPS).floor();
                    if top_h / 100.0 < n0 - EPS {
                        match meets(top_h / 100.0) {
                            None => return Bound::Cancelled,
                            Some(true) => top_h,
                            Some(false) => return Bound::At(n0),
                        }
                    } else {
                        top_h
                    }
                } else {
                    good.mul_add(100.0, -EPS).ceil()
                };
                return bisect(bad_h, good_h, meets)
                    .map_or(Bound::Cancelled, |found| Bound::At(found / 100.0));
            }
        }
    }
    Bound::At(good)
}

/// The high bound: walks the grid up from `n0` to the first index that fails, then bisects.
/// `meets` answers whether an index keeps the high limits; `None` is a cancel.
///
/// A bound is a hundredth that was probed and passed, or `n0` itself when no hundredth beside
/// it works: when the grid walk has found no passing index, the first whole hundredth above
/// `n0` is probed.
fn search_high(n0: f64, meets: &mut dyn FnMut(f64) -> Option<bool>) -> Bound {
    let mut good = n0;
    for i in 0..GRID_STEPS {
        let n = grid_n(i);
        if n <= n0 + EPS {
            continue;
        }
        match meets(n) {
            None => return Bound::Cancelled,
            Some(true) => good = n,
            Some(false) => {
                let bad_h = (n * 100.0).round();
                let good_h = if (good - n0).abs() < EPS {
                    let bottom_h = n0.mul_add(100.0, -EPS).ceil();
                    if bottom_h / 100.0 > n0 + EPS {
                        match meets(bottom_h / 100.0) {
                            None => return Bound::Cancelled,
                            Some(true) => bottom_h,
                            Some(false) => return Bound::At(n0),
                        }
                    } else {
                        bottom_h
                    }
                } else {
                    good.mul_add(100.0, EPS).floor()
                };
                return bisect(bad_h, good_h, meets)
                    .map_or(Bound::Cancelled, |found| Bound::At(found / 100.0));
            }
        }
    }
    Bound::Open
}

/// Traces the range of a design with index `n0`.
///
/// `stone` is the finished-stone argument of
/// `evaluate_gem_optical_metrics_finished_core`. It costs about 350 pose evaluations and checks
/// `cancel` before each of them; a cancel gives `None`. A stone with no planes gives a range with
/// no rows and no bounds.
#[must_use]
pub fn compute(stone: FinishedStone<'_>, n0: f64, cancel: &AtomicBool) -> Option<RiRange> {
    if stone.geometry().planes.is_empty() {
        return Some(no_range(n0));
    }
    // About 350 poses of one stone: its outline is measured once, not once per pose.
    let held = stone
        .outline()
        .is_none()
        .then(|| StoneOutline::measure(stone.geometry().planes));
    let stone = held
        .as_ref()
        .map_or(stone, |outline| stone.with_outline(outline));
    let own = row_at(stone, n0, cancel)?;
    if !own.1 {
        // The design's own row holds placeholders: every limit is judged against it.
        return Some(no_range(n0));
    }
    let mut probe = Probe {
        own,
        trace: &mut |n: f64| row_at(stone, n, cancel),
        rows: Vec::new(),
    };
    for i in 0..GRID_STEPS {
        probe.row(grid_n(i))?;
    }
    let low = search_low(n0, &mut |n: f64| {
        probe.row(n).map(|row| meets_low(&row, &own.0))
    });
    let high = search_high(n0, &mut |n: f64| {
        probe.row(n).map(|row| meets_high(&row, &own.0))
    });
    assemble(n0, own, probe.rows, [low, high])
}

/// The range of a design that has nothing to trace: no rows and no bounds.
const fn no_range(n0: f64) -> RiRange {
    let own = RiGridRow {
        n: n0,
        windowing_table_up: 0.0,
        windowing_tilt: 0.0,
        brilliance_tilt: 0.0,
        extinction_tilt: 0.0,
    };
    RiRange {
        n0,
        own,
        rows: Vec::new(),
        n_low: None,
        n_high: None,
        threshold_version: THRESHOLD_VERSION,
    }
}

/// The range from what was traced: the design's own row, every traced row (each with whether
/// all its poses had a stone to trace) and the low and high bound searches.
///
/// `None` when either search was cancelled. A range whose own row or any traced row holds
/// placeholder figures has no rows and no bounds: a bound set from a placeholder row would
/// state a limit nothing measured.
fn assemble(
    n0: f64,
    own: (RiGridRow, bool),
    traced: Vec<(RiGridRow, bool)>,
    [low, high]: [Bound; 2],
) -> Option<RiRange> {
    let bound = |found: Bound| match found {
        Bound::Cancelled => None,
        Bound::At(n) => Some(Some(n)),
        Bound::Open => Some(None),
    };
    let (n_low, n_high) = (bound(low)?, bound(high)?);
    if !own.1 || traced.iter().any(|(_, measured)| !measured) {
        return Some(no_range(n0));
    }
    let mut rows: Vec<RiGridRow> = traced.into_iter().map(|(row, _)| row).collect();
    rows.sort_by(|a, b| a.n.total_cmp(&b.n));
    Some(RiRange {
        n0,
        own: own.0,
        rows,
        n_low,
        n_high,
        threshold_version: THRESHOLD_VERSION,
    })
}

/// The tag that opens every stored range key, with its stream layout version.
const KEY_TAG: &[u8] = b"pleochroma.ri-range.v1";

/// The byte stream that names a stone's geometry: the plane count and the tool count as
/// little-endian `u64`, every plane's four `f32` words `(nx, ny, nz, m)` with `n . x <= m`
/// ([`halfspace_words`], so `m = -d`) as little-endian bit patterns, then every tool's `u32`
/// words and `f32` fields in `ToolPrimitive`'s field order as little-endian bytes.
fn geometry_bytes(geom: StoneGeometry<'_>) -> impl Iterator<Item = u8> + '_ {
    let count = |len: usize| u64::try_from(len).unwrap_or(u64::MAX).to_le_bytes();
    let counts = [count(geom.planes.len()), count(geom.tools.len())]
        .into_iter()
        .flatten();
    let planes = geom.planes.iter().flat_map(|plane| {
        halfspace_words(Vec3::from_array(plane.normal), -plane.d)
            .into_iter()
            .flat_map(|component| component.to_bits().to_le_bytes())
    });
    let tools = geom.tools.iter().flat_map(|tool| {
        let words = [tool.kind, tool.sweep_kind, tool.pad[0], tool.pad[1]]
            .into_iter()
            .flat_map(u32::to_le_bytes);
        let floats = tool
            .origin
            .into_iter()
            .chain(tool.axis)
            .chain(tool.profile)
            .chain(tool.sweep_dir)
            .flat_map(|component| component.to_bits().to_le_bytes());
        words.chain(floats)
    });
    counts.chain(planes).chain(tools)
}

/// The frosted facet indices of `finishes` as little-endian `u64`s: their count first, then
/// each index in ascending order.
fn frosted_bytes(finishes: &[FacetFinish]) -> impl Iterator<Item = u8> + '_ {
    let frosted = finishes
        .iter()
        .enumerate()
        .filter(|(_, finish)| **finish == FacetFinish::Frosted)
        .map(|(index, _)| u64::try_from(index).unwrap_or(u64::MAX));
    let count = frosted.clone().count();
    u64::try_from(count)
        .unwrap_or(u64::MAX)
        .to_le_bytes()
        .into_iter()
        .chain(frosted.flat_map(u64::to_le_bytes))
}

/// The byte stream every range key hashes: [`KEY_TAG`], the stone's geometry bytes and its
/// frosted facet indices.
fn key_stream(stone: FinishedStone<'_>) -> impl Iterator<Item = u8> + '_ {
    KEY_TAG
        .iter()
        .copied()
        .chain(geometry_bytes(stone.geometry()))
        .chain(frosted_bytes(stone.finishes()))
}

/// The fixed hash of a stone that the library stores beside a range.
///
/// FNV-1a 64 ([`fnv1a_64`]) over the documented byte stream: [`KEY_TAG`], the plane and tool
/// counts and every plane's and tool's fields as little-endian bytes ([`geometry_bytes`]), then
/// the frosted facet indices as little-endian `u64`s (their count, then each index ascending).
/// The algorithm, the widths and the byte order are fixed, so the key is the same on every
/// target and toolchain and a stored range of the same stone reads current.
#[must_use]
pub fn stored_key(stone: FinishedStone<'_>) -> u64 {
    fnv1a_64(key_stream(stone))
}

/// The design's own index as a stored range keys it: in ten-thousandths, so two indices that
/// differ by less than 5e-5 count as one and an index typed with four decimals is exact.
///
/// The range depends on the index (the bounds are judged against the stone's own row at it), so
/// the library stores it beside [`stored_key`] and a range is current only when both match.
#[must_use]
pub fn n0_key(n0: f64) -> i64 {
    pleochroma::cast::f64_to_i64((n0 * 1.0e4).round())
}

/// The whole cache key of a stone's range: the byte stream of [`stored_key`], then [`n0_key`]
/// of the design's index `n0` as little-endian `i64`, then [`THRESHOLD_VERSION`] as
/// little-endian `u32`.
///
/// The range depends on both the stone and the design's index, so both are in the key. The
/// same bytes on every run; the session cache and the library agree.
#[must_use]
pub fn cache_key(stone: FinishedStone<'_>, n0: f64) -> u64 {
    key_for_version(stone, n0, THRESHOLD_VERSION)
}

/// `stone`'s key stream, [`n0_key`] of `n0` as little-endian `i64`, then `version` as
/// little-endian `u32`, hashed with FNV-1a 64.
fn key_for_version(stone: FinishedStone<'_>, n0: f64, version: u32) -> u64 {
    fnv1a_64(
        key_stream(stone)
            .chain(n0_key(n0).to_le_bytes())
            .chain(version.to_le_bytes()),
    )
}

impl RiRange {
    /// The estimate as it is stated: the high end only when `calibrated`.
    ///
    /// `None` when there is no low bound.
    #[must_use]
    pub fn statement_as(&self, calibrated: bool) -> Option<RiStatement> {
        let low = self.n_low?;
        Some(RiStatement {
            low,
            high: if calibrated { self.n_high } else { None },
            source: RiSource::Estimate,
        })
    }

    /// [`Self::statement_as`] with [`HIGH_BOUND_CALIBRATED`].
    #[must_use]
    pub fn statement(&self) -> Option<RiStatement> {
        self.statement_as(HIGH_BOUND_CALIBRATED)
    }

    /// Whether a material of index `n` works: the low bound, and the high one when `calibrated`.
    ///
    /// The index is compared exactly with the bounds.
    #[must_use]
    pub fn contains_as(&self, n: f64, calibrated: bool) -> bool {
        let Some(low) = self.n_low else {
            return false;
        };
        if n < low - EPS {
            return false;
        }
        !calibrated || self.n_high.is_none_or(|high| n <= high + EPS)
    }

    /// [`Self::contains_as`] with [`HIGH_BOUND_CALIBRATED`].
    #[must_use]
    pub fn contains(&self, n: f64) -> bool {
        self.contains_as(n, HIGH_BOUND_CALIBRATED)
    }

    /// The windowing reading of the small-tilt poses at the design's own index, with the tilt
    /// it was measured at, for the windowing Check.
    #[must_use]
    pub const fn own_small_tilt_windowing(&self) -> TiltWindowing {
        TiltWindowing {
            tilt_deg: SMALL_TILT_DEG,
            pct: self.own.windowing_tilt,
        }
    }
}

/// One bound as text: a whole hundredth prints with two decimals, any other index (the
/// design's own) with four decimals and no trailing zeros.
#[must_use]
pub fn bound_text(n: f64) -> String {
    if (n - round_hundredths(n)).abs() < EPS {
        return format!("{n:.2}");
    }
    let text = format!("{n:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// "1.63 and up" or "1.63 to 2.31"; an own index prints with up to four decimals
/// ("1.5442 and up").
#[must_use]
pub fn range_text(statement: &RiStatement) -> String {
    let low = bound_text(statement.low);
    statement.high.map_or_else(
        || format!("{low} and up"),
        |high| format!("{low} to {}", bound_text(high)),
    )
}

#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod test_ranges;

#[cfg(test)]
mod tests;
