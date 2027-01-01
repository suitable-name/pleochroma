//! The look of a design, and the gates that keep it during an optimizer run.
//!
//! "Keeping the look" means three things, called G1 to G3:
//!
//! - **G1, the proportions.** The table, the crown, the pavilion, the girdle, the length to
//!   width ratio and the movement of the meets stay inside the bounds of
//!   [`PreservationPolicy::KEEP_LOOK`]. The policy enforces them: every proposal goes through
//!   the meet-preserving projection and `MeetPreservationBaseline::validate_and_solve_with`,
//!   which refuse a design that leaves the bounds. This module only reports them
//!   ([`LookReport::shape_limit`]).
//! - **G2, the shares.** Each facet tier keeps its share of its zone (crown, pavilion or
//!   girdle) within [`LookGuard::share_tolerance`] of itself. [`LookBaseline::kept_fast`]
//!   enforces it, on every candidate of the search and on every state that is scored at the
//!   end.
//! - **G3, the order of the rows.** Two tiers of one zone keep their order of steepness.
//!   [`LookBaseline::kept_fast`] enforces it with G2 when [`LookGuard::keep_row_order`] is on.
//!
//! The starting design is measured once per run ([`LookBaseline`]), unless the request brings
//! the look to hold to (`OptimizeOptions::look_baseline`): a Retarget starts from the shifted
//! stone and holds its results to the look of the design before the shift. A free run (no
//! [`LookGuard`]) may ask for a [`LookReport`] per candidate to show a badge; the report
//! changes nothing about the search.

use crate::{
    design::{AlignedMasts, Design, tier_plane_ranges_aligned},
    meet_preservation::{PreservationFacts, PreservationPolicy, ShapeMeasures},
};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::{Block, SolvedTier, classify_blocks},
    stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh_and_measure},
};

/// The two starting angles of a pair of tiers at least this far apart (in degrees) have an
/// order; the order of two equal tiers is kept until they cross by more than this.
pub const EQUAL_ANGLE_DEG: f64 = 0.05;

/// The most order swaps a report lists.
const MAX_LISTED_SWAPS: usize = 8;

/// Which view a tier's share is measured in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShareView {
    /// Crown and pavilion tiers projected onto the girdle plane (x/z; y is vertical).
    /// Girdle tiers use their true area.
    #[default]
    TopView,
    /// Every tier's true facet area.
    TrueArea,
}

/// G2 and G3 settings of a keep-look run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookGuard {
    /// A share may change by at most this fraction of itself.
    pub share_tolerance: f64,
    /// Absolute allowance on a share, as a fraction of the zone, so that a very small share
    /// may still move a little.
    pub share_floor: f64,
    /// Whether two tiers of a zone keep their order of steepness.
    pub keep_row_order: bool,
    /// The view the shares are measured in.
    pub share_view: ShareView,
}

impl LookGuard {
    /// A share within a fifth of itself (or 0.2 % of the zone), the rows in order, shares
    /// measured in the top view.
    pub const DEFAULT: Self = Self {
        share_tolerance: 0.20,
        share_floor: 0.002,
        keep_row_order: true,
        share_view: ShareView::TopView,
    };

    /// This guard with a tolerance or floor that is not a finite, non-negative number (which
    /// would make every comparison of a share false) replaced by the default's.
    #[must_use]
    pub(super) fn sanitised(&self) -> Self {
        let usable = |value: f64, fallback: f64| {
            if value.is_finite() && value >= 0.0 {
                value
            } else {
                fallback
            }
        };
        Self {
            share_tolerance: usable(self.share_tolerance, Self::DEFAULT.share_tolerance),
            share_floor: usable(self.share_floor, Self::DEFAULT.share_floor),
            ..*self
        }
    }
}

/// The row search of a keep-look run: coordinated row moves before the per-tier stages.
///
/// When the rows moved the stone and the per-tier stages that follow leave enough of the
/// budget, the run descends a second time from the starting design itself and ends on the
/// better of the two end points, so a row move that leads into the poorer basin costs
/// evaluations and not the result.
///
/// A keep-look run has no row search unless the request asks for one
/// ([`super::OptimizeOptions::row_search`]). Measured on seven designs, it
/// changed the best result by -0.02 to +0.05 points and took 1.5 to 3.2 times as long.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowSearch {
    /// The part of [`super::OptimizeConfig::max_evaluations`] the row search may spend.
    pub budget_share: f64,
}

impl RowSearch {
    /// 15 % of the evaluation budget: the share of a row search that names none.
    pub const DEFAULT: Self = Self { budget_share: 0.15 };

    /// This request with a share outside `0.0..=1.0` clamped into it and a share that is not
    /// a number read as none.
    #[must_use]
    pub(super) const fn sanitised(self) -> Self {
        let share = if self.budget_share.is_finite() {
            self.budget_share.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            budget_share: share,
        }
    }
}

/// The zone of a design a tier belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// Above the girdle, the table included.
    Crown,
    /// Below the girdle, the culet included.
    Pavilion,
    /// Vertical facets.
    Girdle,
}

/// One tier's share before and after, and how much of its allowance the change uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShareChange {
    /// The tier index.
    pub tier: usize,
    /// The share at the start, as a fraction of the zone.
    pub before: f64,
    /// The share now; `0.0` when the tier has no facet any more.
    pub after: f64,
    /// `|after - before| / max(tolerance * before, floor)`; above `1.0` fails.
    pub ratio: f64,
}

impl ShareChange {
    /// The change as a fraction of the starting share: `0.46` for a share that grew by 46 %.
    #[must_use]
    pub const fn relative(&self) -> f64 {
        (self.after - self.before) / self.before
    }
}

/// Two tiers of one zone whose order changed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrderSwap {
    /// The tier that was steeper at the start.
    pub steeper: usize,
    /// The tier that was shallower at the start.
    pub shallower: usize,
    /// How far `shallower` is now above `steeper`, in degrees.
    pub inversion_deg: f64,
}

/// Which proportion a [`ShapeLimitHit`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeLimitKind {
    /// The original meets moved.
    MeetMovement,
    /// The length to width ratio.
    Aspect,
    /// The table width.
    Table,
    /// The crown height.
    Crown,
    /// The pavilion depth.
    Pavilion,
    /// The girdle height.
    Girdle,
}

/// A proportion that moved past its keep-look bound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeLimitHit {
    /// What moved.
    pub kind: ShapeLimitKind,
    /// Signed change; the table in percentage points, the depths and the girdle in width
    /// units, the aspect and the meets plain.
    pub change: f64,
    /// The keep-look bound it exceeds.
    pub limit: f64,
}

/// How a design compares with the starting design's look.
#[derive(Debug, Clone, PartialEq)]
pub struct LookReport {
    /// Whether the look is kept: every share within its allowance, no rows swapped and no
    /// proportion past its bound.
    pub kept: bool,
    /// The tier with the largest ratio, whether or not it fails.
    pub largest_share_change: Option<ShareChange>,
    /// At most eight swaps, the largest inversion first.
    pub order_swaps: Vec<OrderSwap>,
    /// The proportion that exceeds its keep-look bound by the most; `None` when none does
    /// or it was not measured.
    pub shape_limit: Option<ShapeLimitHit>,
}

impl LookReport {
    /// Whether every share is within its allowance and no rows are swapped (G2 and G3),
    /// whatever the proportions do.
    ///
    /// A retarget changes the depth of a stone on purpose, so its result is read by this and
    /// not by [`Self::kept`], which also holds the proportions to the keep-look bounds.
    #[must_use]
    pub fn shares_and_order_kept(&self) -> bool {
        self.order_swaps.is_empty()
            && self
                .largest_share_change
                .is_none_or(|change| share_passes(change.ratio))
    }
}

/// The starting design's zones, shares (both views), angles and proportions. Measured once
/// per run.
#[derive(Debug, Clone, PartialEq)]
pub struct LookBaseline {
    /// One zone per tier.
    zones: Vec<Zone>,
    /// Each tier's share of its zone in the top view; `None` without a live facet.
    top_shares: Vec<Option<f64>>,
    /// Each tier's share of its zone by true area; `None` without a live facet.
    area_shares: Vec<Option<f64>>,
    /// Each tier's angle magnitude in degrees.
    angles_abs: Vec<f64>,
    /// The starting proportions.
    shape: ShapeMeasures,
}

/// The area one tier's facets cover in a measured solid.
#[derive(Debug, Clone, Copy, Default)]
struct TierArea {
    /// Projected onto the girdle plane.
    top: f64,
    /// True area.
    full: f64,
    /// Whether the tier has a facet in the solid.
    live: bool,
}

const fn zone_of(block: Block) -> Zone {
    match block {
        Block::Crown => Zone::Crown,
        Block::Pavilion => Zone::Pavilion,
        Block::Girdle => Zone::Girdle,
    }
}

const fn zone_slot(zone: Zone) -> usize {
    match zone {
        Zone::Crown => 0,
        Zone::Pavilion => 1,
        Zone::Girdle => 2,
    }
}

/// The closed mesh of `planes` and, when they are measurable, their proportions, from ONE
/// arrangement walk (mesh and metrics together). `None` when the stone does not close.
fn closed_stone(planes: &[(DVec3, f64)]) -> Option<(SolidMesh, Option<ShapeMeasures>)> {
    let (SolidStatus::Closed(mesh), metrics) = build_solid_mesh_and_measure(planes) else {
        return None;
    };
    let shape = metrics.and_then(|m| ShapeMeasures::measure_with_metrics(planes, &mesh, &m).ok());
    Some((mesh, shape))
}

/// The area of a ring seen from above (y is vertical).
fn top_view_area(ring: &[DVec3]) -> f64 {
    let twice: f64 = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| f64::mul_add(b.x, -a.z, a.x * b.z))
        .sum();
    0.5 * twice.abs()
}

/// The true area of a ring.
fn true_area(ring: &[DVec3]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let centroid = ring.iter().copied().sum::<DVec3>() / ring.len() as f64;
    let cross_sum = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| (*a - centroid).cross(*b - centroid))
        .sum::<DVec3>();
    0.5 * cross_sum.length()
}

/// The area of every tier's facets in `mesh`, one entry per tier range. A ring that belongs
/// to no tier (a preform face) is skipped. Empty when `solved` is not one entry per tier of
/// `design`: no tier then has a live facet.
fn tier_areas(design: &Design, solved: &[SolvedTier], mesh: &SolidMesh) -> Vec<TierArea> {
    let Some(masts) = AlignedMasts::new(design, solved) else {
        return Vec::new();
    };
    let ranges = tier_plane_ranges_aligned(design, &masts);
    let mut areas = vec![TierArea::default(); ranges.len()];
    for (plane, ring) in &mesh.rings {
        if ring.len() < 3 {
            continue;
        }
        let at = ranges.partition_point(|range| range.end <= *plane);
        if ranges.get(at).is_none_or(|range| range.start > *plane) {
            continue;
        }
        let area = &mut areas[at];
        area.top += top_view_area(ring);
        area.full += true_area(ring);
        area.live = true;
    }
    areas
}

/// The area `view` measures for a tier of `zone`.
const fn area_in_view(view: ShareView, zone: Zone, area: TierArea) -> f64 {
    match (view, zone) {
        (ShareView::TopView, Zone::Crown | Zone::Pavilion) => area.top,
        _ => area.full,
    }
}

/// Each tier's share of its zone in `view`. `None` for a tier without a live facet and for
/// every tier of a zone whose total is zero.
fn shares(zones: &[Zone], areas: &[TierArea], view: ShareView) -> Vec<Option<f64>> {
    let area_of = |tier: usize, zone: Zone| {
        area_in_view(view, zone, areas.get(tier).copied().unwrap_or_default())
    };
    let mut sums = [0.0_f64; 3];
    for (tier, &zone) in zones.iter().enumerate() {
        sums[zone_slot(zone)] += area_of(tier, zone);
    }
    zones
        .iter()
        .enumerate()
        .map(|(tier, &zone)| {
            let live = areas.get(tier).is_some_and(|area| area.live);
            let sum = sums[zone_slot(zone)];
            if live && sum > 0.0 {
                Some(area_of(tier, zone) / sum)
            } else {
                None
            }
        })
        .collect()
}

/// How much of its allowance a share change uses: above `1.0` fails.
pub(crate) fn share_ratio(before: f64, after: f64, guard: &LookGuard) -> f64 {
    (after - before).abs() / (guard.share_tolerance * before).max(guard.share_floor)
}

/// Whether a [`share_ratio`] is within the allowance. A ratio that is not a number fails.
const fn share_passes(ratio: f64) -> bool {
    ratio <= 1.0
}

/// The share change of one tier; a ratio that is not a number reads as infinite.
fn share_change(tier: usize, before: f64, after: f64, guard: &LookGuard) -> ShareChange {
    let ratio = share_ratio(before, after, guard);
    ShareChange {
        tier,
        before,
        after,
        ratio: if ratio.is_nan() { f64::INFINITY } else { ratio },
    }
}

/// The swap of the pair `(i, j)` of one zone, if its order failed.
///
/// A pair whose starting angles differ by more than [`EQUAL_ANGLE_DEG`] keeps its order: the
/// steeper one must stay strictly steeper. A pair closer than that is equal: it may cross by
/// at most [`EQUAL_ANGLE_DEG`], the lower index counting as the steeper one on an exact tie.
fn swap_of(i: usize, j: usize, before_abs: &[f64], after_abs: &[f64]) -> Option<OrderSwap> {
    let equal = (before_abs[i] - before_abs[j]).abs() <= EQUAL_ANGLE_DEG;
    let (steeper, shallower) = if before_abs[j] > before_abs[i] {
        (j, i)
    } else {
        (i, j)
    };
    let inversion_deg = after_abs[shallower] - after_abs[steeper];
    let failed = if equal {
        inversion_deg.is_nan() || inversion_deg > EQUAL_ANGLE_DEG
    } else {
        inversion_deg.is_nan() || inversion_deg >= 0.0
    };
    failed.then_some(OrderSwap {
        steeper,
        shallower,
        inversion_deg,
    })
}

/// Every pair of one crown or pavilion zone whose order failed, in tier order. The
/// girdle is never ordered.
fn swapped_pairs<'a>(
    zones: &'a [Zone],
    before_abs: &'a [f64],
    after_abs: &'a [f64],
) -> impl Iterator<Item = OrderSwap> + 'a {
    let count = zones.len().min(before_abs.len()).min(after_abs.len());
    (0..count).flat_map(move |i| {
        ((i + 1)..count).filter_map(move |j| {
            if zones[i] == zones[j] && zones[i] != Zone::Girdle {
                swap_of(i, j, before_abs, after_abs)
            } else {
                None
            }
        })
    })
}

/// The pairs of `zones` whose order changed from `before_abs` to `after_abs` (the tiers'
/// angle magnitudes), in tier order.
pub(crate) fn order_swaps(zones: &[Zone], before_abs: &[f64], after_abs: &[f64]) -> Vec<OrderSwap> {
    swapped_pairs(zones, before_abs, after_abs).collect()
}

/// The change of an optional proportion under the rules of `ShapeMeasures::validate`:
/// present on both sides gives `after - before`, a new one gives itself, a lost one gives
/// minus the old value.
fn optional_change(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    match (before, after) {
        (Some(a), Some(b)) => Some(b - a),
        (None, Some(b)) => Some(b),
        (Some(a), None) => Some(-a),
        (None, None) => None,
    }
}

/// The proportion of `now` that exceeds its [`PreservationPolicy::KEEP_LOOK`] bound by the
/// most, relative to the bound. `meet_distance` is the movement of the original meets
/// (`PreservationFacts::shape_distance`), `None` when it was not measured.
pub(crate) fn shape_limit_between(
    before: &ShapeMeasures,
    now: &ShapeMeasures,
    meet_distance: Option<f64>,
) -> Option<ShapeLimitHit> {
    let policy = PreservationPolicy::KEEP_LOOK;
    [
        (
            ShapeLimitKind::Aspect,
            Some(now.aspect - before.aspect),
            policy.max_aspect_change,
        ),
        (
            ShapeLimitKind::Table,
            optional_change(before.table_percent, now.table_percent),
            policy.max_table_percent_change,
        ),
        (
            ShapeLimitKind::Crown,
            optional_change(before.crown, now.crown),
            policy.max_depth_change,
        ),
        (
            ShapeLimitKind::Pavilion,
            optional_change(before.pavilion, now.pavilion),
            policy.max_depth_change,
        ),
        (
            ShapeLimitKind::Girdle,
            optional_change(before.girdle, now.girdle),
            policy.max_girdle_change,
        ),
        (
            ShapeLimitKind::MeetMovement,
            meet_distance,
            policy.max_junction_displacement,
        ),
    ]
    .into_iter()
    .filter_map(|(kind, change, limit)| {
        let change = change?;
        if !change.is_nan() && change.abs() <= limit {
            return None;
        }
        let ratio = if change.is_nan() || limit <= 0.0 {
            f64::INFINITY
        } else {
            change.abs() / limit
        };
        Some((
            ratio,
            ShapeLimitHit {
                kind,
                change,
                limit,
            },
        ))
    })
    .max_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(_, hit)| hit)
}

impl LookBaseline {
    /// Solves and meshes `design` and measures its look; `None` when it does not solve, does
    /// not close or has no measurable proportions.
    #[must_use]
    pub fn measure_design(design: &Design) -> Option<Self> {
        let solved = design.solve().ok()?;
        Self::measure_solved(design, &solved)
    }

    /// [`Self::measure_design`] for a design that is solved already: `solved` are its masts,
    /// one per tier. `None` when the list does not fit the design, the stone does not close or
    /// it has no measurable proportions.
    #[must_use]
    pub fn measure_solved(design: &Design, solved: &[SolvedTier]) -> Option<Self> {
        let masts = AlignedMasts::new(design, solved)?;
        let planes = design.planes_from_aligned(&masts);
        let (SolidStatus::Closed(mesh), metrics) = build_solid_mesh_and_measure(&planes) else {
            return None;
        };
        let shape = ShapeMeasures::measure_with_metrics(&planes, &mesh, &metrics?).ok()?;
        Some(Self::measure(design, solved, &planes, &mesh, shape))
    }

    /// [`Self::report_for`] for a design that is solved already: `solved` are its masts, one per
    /// tier. `None` when the list does not fit the design, the design has another number of
    /// tiers than this baseline, or the stone does not close.
    #[must_use]
    pub fn report_for_solved(
        &self,
        guard: &LookGuard,
        design: &Design,
        solved: &[SolvedTier],
    ) -> Option<LookReport> {
        let masts = AlignedMasts::new(design, solved)?;
        if design.tiers.len() != self.zones.len() {
            return None;
        }
        let (mesh, shape) = closed_stone(&design.planes_from_aligned(&masts))?;
        Some(self.report(guard, design, solved, shape, &mesh, None))
    }

    /// How many tiers the measured design has.
    #[must_use]
    pub const fn tier_count(&self) -> usize {
        self.zones.len()
    }

    /// How `design` compares with this baseline. Solves and meshes `design` itself; `None`
    /// when it does not solve or close. The report leaves out the movement of the meets
    /// (`ShapeLimitKind::MeetMovement`), which needs the preservation baseline.
    #[must_use]
    pub fn report_for(&self, guard: &LookGuard, design: &Design) -> Option<LookReport> {
        let masts = design.solve_aligned().ok()?;
        let (mesh, shape) = closed_stone(&design.planes_from_aligned(&masts))?;
        Some(self.report(guard, design, masts.as_slice(), shape, &mesh, None))
    }

    /// Measures the look of a solved, closed `design` whose proportions are `shape`.
    pub(crate) fn measure(
        design: &Design,
        solved: &[SolvedTier],
        _planes: &[(DVec3, f64)],
        mesh: &SolidMesh,
        shape: ShapeMeasures,
    ) -> Self {
        let zones: Vec<Zone> = classify_blocks(&design.meet_tier_inputs())
            .into_iter()
            .map(zone_of)
            .collect();
        let areas = tier_areas(design, solved, mesh);
        Self {
            top_shares: shares(&zones, &areas, ShareView::TopView),
            area_shares: shares(&zones, &areas, ShareView::TrueArea),
            angles_abs: design.tiers.iter().map(|t| t.angle_deg.abs()).collect(),
            zones,
            shape,
        }
    }

    /// The starting shares in `view`.
    fn baseline_shares(&self, view: ShareView) -> &[Option<f64>] {
        match view {
            ShareView::TopView => &self.top_shares,
            ShareView::TrueArea => &self.area_shares,
        }
    }

    /// The angle magnitudes of `design`'s tiers.
    fn angles_of(design: &Design) -> Vec<f64> {
        design.tiers.iter().map(|t| t.angle_deg.abs()).collect()
    }

    /// G2 and G3 only, for the gates of the search: stops at the first failure and builds no
    /// report. A design with another number of tiers than the baseline never passes.
    pub(crate) fn kept_fast(
        &self,
        guard: &LookGuard,
        design: &Design,
        solved: &[SolvedTier],
        _planes: &[(DVec3, f64)],
        mesh: &SolidMesh,
    ) -> bool {
        if design.tiers.len() != self.zones.len() {
            return false;
        }
        if guard.keep_row_order
            && swapped_pairs(&self.zones, &self.angles_abs, &Self::angles_of(design))
                .next()
                .is_some()
        {
            return false;
        }
        let areas = tier_areas(design, solved, mesh);
        let after = shares(&self.zones, &areas, guard.share_view);
        self.baseline_shares(guard.share_view)
            .iter()
            .zip(&after)
            .all(|(before, after)| {
                before.is_none_or(|before| {
                    share_passes(share_ratio(before, after.unwrap_or(0.0), guard))
                })
            })
    }

    /// The full report of a solved, closed `design`. With `facts` the proportions and the
    /// movement of the meets come from the preservation check; without them the proportions
    /// are `measured` (from the walk that built `mesh`, see [`closed_stone`]) and the meets
    /// are left out.
    pub(crate) fn report(
        &self,
        guard: &LookGuard,
        design: &Design,
        solved: &[SolvedTier],
        measured: Option<ShapeMeasures>,
        mesh: &SolidMesh,
        facts: Option<&PreservationFacts>,
    ) -> LookReport {
        let areas = tier_areas(design, solved, mesh);
        let after = shares(&self.zones, &areas, guard.share_view);
        let largest_share_change = self
            .baseline_shares(guard.share_view)
            .iter()
            .zip(&after)
            .enumerate()
            .filter_map(|(tier, (before, after))| {
                before.map(|before| share_change(tier, before, after.unwrap_or(0.0), guard))
            })
            .max_by(|a, b| a.ratio.total_cmp(&b.ratio));
        let mut swaps = if guard.keep_row_order {
            order_swaps(&self.zones, &self.angles_abs, &Self::angles_of(design))
        } else {
            Vec::new()
        };
        swaps.sort_by(|a, b| b.inversion_deg.total_cmp(&a.inversion_deg));
        swaps.truncate(MAX_LISTED_SWAPS);
        let now = facts.map_or(measured, |facts| Some(facts.shape));
        let shape_limit = now.and_then(|now| {
            shape_limit_between(&self.shape, &now, facts.map(|facts| facts.shape_distance))
        });
        let kept = largest_share_change.is_none_or(|change| share_passes(change.ratio))
            && swaps.is_empty()
            && shape_limit.is_none();
        LookReport {
            kept,
            largest_share_change,
            order_swaps: swaps,
            shape_limit,
        }
    }

    /// The zones of the starting design, one per tier.
    #[cfg(test)]
    pub(crate) fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// The starting shares in `view`, one per tier.
    #[cfg(test)]
    pub(crate) fn shares_in(&self, view: ShareView) -> &[Option<f64>] {
        self.baseline_shares(view)
    }
}

#[cfg(test)]
mod tests;
