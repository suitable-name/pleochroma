//! M1, culet facets: new facets on the pavilion near the culet.
//!
//! The new tier is appended after the tiers already cut, so it cannot change what an earlier tier
//! meets. It is added as a `MeetExisting` tier to read the stone as cut, then moved onto a corner of
//! that stone. Only corners in the inner part of the stone count, so the new facets stay near the
//! culet. The seed grid is index set, angle step and corner rank, in that nesting, rank outermost.

use super::{Applicability, BuildRefusal, Move, Seed, SeedLimits};
use crate::{
    design::{
        AlignedMasts, ConstraintTier, Design, PickCorner, is_horizontal_angle,
        tier_plane_ranges_aligned,
    },
    edit::Edit,
    explore::{
        base::{BaseAnalysis, read_stone, tier_codes},
        gate::check,
        helpers::{depth_candidates, index_candidates, new_angle_is_safe, next_free_name},
        types::{GateFailure, GateFailureKind, MoveFamily, MoveParams, WeaknessKind},
    },
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, polygon_area},
    optics_hints::SAFE_MARGIN_DEG,
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolveStrategy, SolvedTier};
use std::collections::BTreeSet;

/// How many degrees below the lowest pavilion angle the new facets are cut.
///
/// A start value until the calibration sessions.
pub const CULET_ANGLE_STEPS_DEG: [f64; 3] = [2.0, 4.0, 6.0];

/// How many corners of distinct depth are tried for each index set and angle.
///
/// A start value until the calibration sessions.
pub const CULET_CORNER_RANKS: usize = 2;

/// The share of the stone's reach inside which the new facets must stay: the inner 45 percent.
///
/// A start value until the calibration sessions.
pub const CULET_INNER_RADIUS_FRACTION: f64 = 0.45;

/// Two corner depths closer than this, in design units, are one depth.
const SAME_MAST: f64 = 1e-6;

/// A new facet may reach this much past the radius limit and still count as inside (rounding).
const RADIUS_SLACK: f64 = 1e-6;

/// The weaknesses M1 is tried for.
const ADDRESSED: [WeaknessKind; 5] = [
    WeaknessKind::ViewerReflection,
    WeaknessKind::OneNoteCenter,
    WeaknessKind::Static,
    WeaknessKind::CoarseCenter,
    WeaknessKind::DarkCenter,
];

/// M1: additional facets on the pavilion near the culet.
#[derive(Debug, Clone, Copy, Default)]
pub struct CuletFacets;

/// One culet-facet candidate: which facets, how shallow, and which corner they are cut to.
#[derive(Debug, Clone, PartialEq)]
pub struct CuletParams {
    /// The index set of the new tier, ascending: a complete orbit on the gear.
    pub index_set: Vec<f64>,
    /// How many degrees shallower than the lowest pavilion angle the new tier is.
    pub shallower_by_deg: f64,
    /// Which corner of distinct depth the tier is cut to: 0 is the deepest, the smallest facets.
    pub corner_rank: usize,
}

/// The pavilion facet tiers of the base (the pavilion block without the culet), ascending.
fn pavilion_facets(base: &BaseAnalysis) -> Vec<usize> {
    base.tiers_of_block(Block::Pavilion)
        .into_iter()
        .filter(|&tier| {
            base.design
                .tiers
                .get(tier)
                .is_some_and(|held| !is_horizontal_angle(held.angle_deg))
        })
        .collect()
}

/// The weaknesses of `ADDRESSED` that fired, in the order of [`WeaknessKind`].
fn fired(base: &BaseAnalysis) -> Vec<WeaknessKind> {
    let Some(sense) = &base.sense else {
        return Vec::new();
    };
    let mut kinds: Vec<WeaknessKind> = sense
        .weaknesses
        .iter()
        .map(|weakness| weakness.kind)
        .filter(|kind| ADDRESSED.contains(kind))
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

/// The farthest horizontal distance of a corner the base walk found: the stone's reach.
fn stone_reach(base: &BaseAnalysis) -> f64 {
    base.corners
        .iter()
        .flatten()
        .map(|corner| corner.point.x.hypot(corner.point.z))
        .fold(0.0, f64::max)
}

/// Whether `set` is a non-empty, complete orbit of teeth on the design's gear.
fn is_complete_set(design: &Design, set: &[f64]) -> bool {
    let gear = f64::from(design.meta.gear_teeth_abs());
    !set.is_empty()
        && set
            .iter()
            .all(|index| index.is_finite() && *index >= 0.0 && *index < gear)
        && orbit_units(set, &design.meta)
            .iter()
            .all(OrbitUnit::is_complete)
}

/// The solve of `design`, or the gate's own refusal when it does not solve.
fn solve_design(design: &Design) -> Result<Vec<SolvedTier>, BuildRefusal> {
    match design.solve() {
        Ok(solved)
            if solved.len() == design.tiers.len()
                && solved
                    .iter()
                    .all(|tier| tier.strategy != SolveStrategy::Failed) =>
        {
            Ok(solved)
        }
        _ => Err(BuildRefusal::Gate(GateFailure::whole(
            GateFailureKind::Solve,
        ))),
    }
}

/// The angle magnitude of the new tier, or the refusal when the step is not allowed.
fn new_magnitude(
    base: &BaseAnalysis,
    params: &CuletParams,
    facets: &[usize],
) -> Result<f64, BuildRefusal> {
    let lowest = facets
        .iter()
        .filter_map(|&tier| base.design.tiers.get(tier))
        .map(|held| held.angle_deg.abs())
        .min_by(f64::total_cmp)
        .ok_or(BuildRefusal::NotApplicable)?;
    if !params.shallower_by_deg.is_finite() || params.shallower_by_deg <= 0.0 {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    let magnitude = lowest - params.shallower_by_deg;
    let floor = base.material.critical_angle_deg + SAFE_MARGIN_DEG;
    if magnitude < floor || !new_angle_is_safe(-magnitude) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    Ok(magnitude)
}

/// The corner of distinct depth number `rank` (deepest first) inside `limit` of the axis that the
/// new tier can be cut to.
fn choose_corner(
    design: &Design,
    new_index: usize,
    limit: f64,
    rank: usize,
) -> Result<PickCorner, BuildRefusal> {
    let solved = solve_design(design)?;
    let mut corners: Vec<PickCorner> = depth_candidates(design, &solved, new_index)
        .into_iter()
        .filter(|corner| corner.point.x.hypot(corner.point.z) <= limit)
        .collect();
    corners.sort_by(|a, b| b.mast.total_cmp(&a.mast));
    corners.dedup_by(|a, b| (a.mast - b.mast).abs() <= SAME_MAST);
    corners.into_iter().nth(rank).ok_or(BuildRefusal::NoCorner)
}

/// Whether the new tier has a facet of real size and every vertex of its facets is inside `limit`.
///
/// A facet is of real size when its area reaches the gate's own undersized threshold
/// ([`DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2`] of the stone's width squared). A corner whose cut
/// leaves the whole tier at slivers (or none at all) is no candidate: the gate would refuse every
/// seed of it, and it must not take a place of the seed budget ahead of a corner that keeps the
/// tier.
fn facets_inside(design: &Design, solved: &[SolvedTier], tier: usize, limit: f64) -> bool {
    let Some(reading) = read_stone(design, solved) else {
        return false;
    };
    let Some(masts) = AlignedMasts::new(design, solved) else {
        return false;
    };
    let ranges = tier_plane_ranges_aligned(design, &masts);
    let Some(range) = ranges.get(tier) else {
        return false;
    };
    let width = reading.metrics.width_axis;
    let smallest = DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2 * width * width;
    let mut live = false;
    for (plane, ring) in &reading.mesh.rings {
        if ring.len() < 3 || !range.contains(plane) {
            continue;
        }
        live |= polygon_area(ring) >= smallest;
        if ring
            .iter()
            .any(|point| point.x.hypot(point.z) > limit * (1.0 + RADIUS_SLACK))
        {
            return false;
        }
    }
    live
}

/// Whether the gate refuses `seed` for an undersized or vanished facet on the seed's new tier.
///
/// The seed is judged by the gate itself, so the screen reads the very stone the gate reads (the
/// gate may snap the depths onto their meet points first, which `build` does not). Such a corner
/// leaves the new tier at slivers or nothing and must not spend a place of the seed budget (test
/// ).
fn collapses_its_tier(base: &BaseAnalysis, seed: &Seed) -> bool {
    let Some(new_tier) = seed.design.tiers.len().checked_sub(1) else {
        return false;
    };
    check(base, &seed.design, MoveFamily::Culet).is_err_and(|failure| {
        matches!(
            failure.kind,
            GateFailureKind::UndersizedFacet | GateFailureKind::VanishedFacet
        ) && failure.tiers.contains(&new_tier)
    })
}

/// What the move did, for the sentence and the cache key.
fn move_params(
    params: &CuletParams,
    design: &Design,
    new_index: usize,
    corner: &PickCorner,
) -> MoveParams {
    let codes = tier_codes(design);
    let mut record = MoveParams::new(MoveFamily::Culet);
    record.tiers.clone_from(&corner.tiers);
    record.tiers.sort_unstable();
    record.tiers.dedup();
    record.tier_codes = std::iter::once(new_index)
        .chain(record.tiers.iter().copied())
        .filter_map(|tier| codes.get(tier).cloned())
        .collect();
    record.index_set.clone_from(&params.index_set);
    record.angle_deg = design.tiers.get(new_index).map(|held| held.angle_deg.abs());
    record.angle_offset_deg = Some(-params.shallower_by_deg);
    record.corner_tiers.clone_from(&corner.tiers);
    record.count_change = i32::try_from(params.index_set.len()).ok();
    record.extra = vec![("corner_rank", params.corner_rank as f64)];
    record
}

/// Builds one culet-facet candidate. It does not run the gate.
///
/// The new tier is appended to the pavilion, named with the next free code of its block, and cut to
/// the corner of distinct depth number `params.corner_rank` among the corners of the stone as cut
/// that lie in the inner part of the stone. The seed's `refine_tiers` are the new tier and the tiers
/// that form the corner; it adopts nothing.
///
/// # Errors
///
/// - `NotApplicable` when the design has no pavilion facet tier;
/// - `NoIndexSet` when the index set is empty or not a complete orbit on the gear;
/// - `AngleNotAllowed` when the step is not positive, or the angle would be less than 2 degrees above
///   the critical angle, or is not a safe angle;
/// - `NoCorner` when no corner of that depth rank leaves the new facets in the inner part of the stone;
/// - `EditRefused` when an edit does not apply, and `Gate(Solve)` when a design does not solve.
pub fn build(base: &BaseAnalysis, params: &CuletParams) -> Result<Seed, BuildRefusal> {
    let facets = pavilion_facets(base);
    let magnitude = new_magnitude(base, params, &facets)?;
    if !is_complete_set(&base.design, &params.index_set) {
        return Err(BuildRefusal::NoIndexSet);
    }
    let limit = CULET_INNER_RADIUS_FRACTION * stone_reach(base);
    if !limit.is_finite() || limit <= 0.0 {
        return Err(BuildRefusal::NoCorner);
    }
    let mut design = base.design.clone();
    let new_index = design.tiers.len();
    let tier = ConstraintTier {
        angle_deg: -magnitude,
        name: next_free_name(&design, Block::Pavilion),
        indices: params.index_set.clone(),
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    design
        .apply_edit(Edit::AddTier {
            index: new_index,
            tier,
        })
        .map_err(|_| BuildRefusal::EditRefused)?;
    let corner = choose_corner(&design, new_index, limit, params.corner_rank)?;
    let pick = design
        .meet_pick_edit(new_index, &corner)
        .ok_or(BuildRefusal::EditRefused)?;
    design
        .apply_edit(pick)
        .map_err(|_| BuildRefusal::EditRefused)?;
    let solved = solve_design(&design)?;
    if !facets_inside(&design, &solved, new_index, limit) {
        return Err(BuildRefusal::NoCorner);
    }
    let record = move_params(params, &design, new_index, &corner);
    let mut seed = Seed::new(design, record);
    seed.refine_tiers = BTreeSet::from([new_index]);
    seed.refine_tiers.extend(corner.tiers.iter().copied());
    Ok(seed)
}

impl Move for CuletFacets {
    fn family(&self) -> MoveFamily {
        MoveFamily::Culet
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        let facets = pavilion_facets(base);
        if facets.is_empty() || index_candidates(base, Block::Pavilion, &facets).is_empty() {
            return None;
        }
        Some(Applicability {
            addresses: fired(base),
            control: false,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        let mut seeds = Vec::new();
        if limits.options.block == Some(Block::Crown) {
            return seeds;
        }
        let facets = pavilion_facets(base);
        let sets = index_candidates(base, Block::Pavilion, &facets);
        'grid: for corner_rank in 0..CULET_CORNER_RANKS {
            for &shallower_by_deg in &CULET_ANGLE_STEPS_DEG {
                for set in &sets {
                    if seeds.len() >= limits.max_seeds {
                        break 'grid;
                    }
                    let params = CuletParams {
                        index_set: set.clone(),
                        shallower_by_deg,
                        corner_rank,
                    };
                    let Ok(mut seed) = build(base, &params) else {
                        continue;
                    };
                    if collapses_its_tier(base, &seed) {
                        continue;
                    }
                    seed.params.ordinal = seeds.len();
                    seeds.push(seed);
                }
            }
        }
        seeds
    }
}
