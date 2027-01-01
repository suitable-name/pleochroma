//! M2, the pavilion split: the facets of one pavilion tier become narrower pairs.
//!
//! Each facet of the tier is cut into two facets, `teeth` teeth to either side of its old azimuth.
//! The two new facet sets are whole orbits under the design's symmetry, so they stay complete. On a
//! mirrored design whose tier sits on a mirror axis (the mains) the two sets are one orbit: the tier
//! keeps its place and holds both facets. Otherwise the old tier keeps one set and a new tier, cut
//! right after it, takes the other at the same angle.
//!
//! Both keep the corner of the old tier: the old tier is adopted in place first when it is
//! pinned, and the new tier takes the same pick. The tiers cut after it that met its facets are
//! adopted before the change and re-picked after it (nearest corner whose facets stay real),
//! best effort.
//!
//! This file also holds the small helpers that [`super::turn`] shares (the edits, the re-pick, the
//! set arithmetic on the gear ring).

use super::{Applicability, BuildRefusal, Move, Seed, SeedLimits};
use crate::{
    design::{
        ConstraintTier, Design, PickCorner, TierId, TierMeetPick, TierRef, is_girdle_angle,
        is_horizontal_angle,
    },
    edit::Edit,
    explore::{
        base::{BaseAnalysis, Reading, read_stone, tier_codes},
        helpers::{
            adopt_in_place, angle_is_safe, corner_keeps_facets, depth_candidates,
            new_angle_is_safe, next_free_name, relations_hold, settle_relations,
        },
        types::{GateFailure, GateFailureKind, MoveFamily, MoveParams, WeaknessKind},
    },
    manufacturability::polygon_area,
    optics_hints::SAFE_MARGIN_DEG,
    orbit::{INDEX_TOLERANCE, expected_orbit, orbit_units, ring_distance},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolveStrategy, SolvedTier};
use std::collections::BTreeSet;

/// How many pavilion tiers the split's seeds act on: the ones with the largest facets.
///
/// A start value until the calibration.
pub const SPLIT_TIER_LIMIT: usize = 2;

/// The tooth offsets of the seed grid, in grid order.
///
/// A start value until the calibration. A negative offset would only swap which of the two tiers
/// keeps the old tier's place, so the grid holds the positive ones.
pub const SPLIT_TEETH: [i32; 3] = [1, 2, 3];

/// The changes of the pair's angle in the seed grid, in degrees of steepness.
///
/// Positive is steeper, negative shallower. A start value until the calibration.
pub const SPLIT_ANGLE_OFFSETS_DEG: [f64; 5] = [0.0, 0.8, -0.8, 1.6, -1.6];

/// The weaknesses whose moves include the split.
const SPLIT_ADDRESSES: [WeaknessKind; 7] = [
    WeaknessKind::ViewerReflection,
    WeaknessKind::OneNoteCenter,
    WeaknessKind::Static,
    WeaknessKind::CoarseCenter,
    WeaknessKind::LowContrast,
    WeaknessKind::WeakSparkle,
    WeaknessKind::DarkCenter,
];

/// A re-picked tier may take a corner whose mast differs from its old mast by this share at most.
///
/// A start value until the calibration.
const REPICK_MAX_MAST_SHIFT: f64 = 0.1;

/// M2: a pavilion tier's facets become two narrower tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PavilionSplit;

/// What [`build`] needs to make one pavilion split.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitParams {
    /// The pavilion tier to split, as a position in the base design.
    pub tier: usize,
    /// How many teeth to either side of the old azimuth the new facets sit, 1 or more.
    ///
    /// A positive value leaves the lower-numbered facets with the old tier, a negative one the
    /// higher-numbered. The two give the same stone; only the tier ids differ.
    pub teeth: i32,
    /// The change of the pair's angle in degrees of steepness: positive is steeper, negative
    /// shallower. Zero keeps the angle bit for bit.
    pub angle_offset_deg: f64,
}

impl Move for PavilionSplit {
    fn family(&self) -> MoveFamily {
        MoveFamily::Split
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        if splittable_tiers(base).is_empty() {
            return None;
        }
        Some(Applicability {
            addresses: fired_addresses(base, &SPLIT_ADDRESSES),
            control: false,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        let blocked = matches!(limits.options.block, Some(Block::Crown | Block::Girdle));
        if limits.max_seeds == 0 || blocked || !limits.options.allows(MoveFamily::Split) {
            return Vec::new();
        }
        let tiers = ranked_tiers(base);
        let mut seeds = Vec::new();
        for angle_offset_deg in SPLIT_ANGLE_OFFSETS_DEG {
            for &tier in &tiers {
                for teeth in SPLIT_TEETH {
                    if seeds.len() >= limits.max_seeds {
                        return seeds;
                    }
                    let params = SplitParams {
                        tier,
                        teeth,
                        angle_offset_deg,
                    };
                    if let Ok(mut seed) = build(base, &params) {
                        seed.params.ordinal = seeds.len();
                        seeds.push(seed);
                    }
                }
            }
        }
        seeds
    }
}

/// Builds the seed of one pavilion split, not gated.
///
/// The seed is solved here once, so every seed that comes back solves.
///
/// # Errors
///
/// `NotApplicable` when the tier is not a pavilion tier with complete, undetached orbits and no
/// target, relation, frosting or cheater offset; `NoIndexSet` when the gear has no room for the pair
/// (no tooth between the neighbours, or the new facets would fall on each other);
/// `AngleNotAllowed` when the changed angle is unsafe or inside the safety margin of the critical
/// angle, or a relation takes the angle back; `EditRefused` when an edit does not apply; `Gate` with
/// the solve failure when the finished design does not solve.
pub fn build(base: &BaseAnalysis, params: &SplitParams) -> Result<Seed, BuildRefusal> {
    let plan = plan_split(base, params)?;
    let tier = params.tier;
    let inserted = usize::from(plan.other.is_some());
    let mut design = base.design.clone();
    let later = cut_after(base, tier);
    let mut adopts = Vec::new();
    if let Some(edit) = adopt_in_place(&design, &base.solved, tier) {
        apply(&mut design, edit)?;
        adopts.push(tier);
    }
    adopts.extend(adopt_dependants(&mut design, base, tier, &later)?);
    cut_pair(&mut design, tier, &plan)?;
    let repicked = repick_dependants(&mut design, base, tier, &later, inserted)?;
    solve_checked(&design)?;
    let mut refine_tiers: BTreeSet<usize> = BTreeSet::new();
    refine_tiers.insert(tier);
    refine_tiers.extend(partners_of(&design, tier));
    if inserted == 1 {
        refine_tiers.insert(tier + 1);
        refine_tiers.extend(partners_of(&design, tier + 1));
    }
    refine_tiers.extend(repicked);
    refine_tiers.retain(|&at| at < design.tiers.len());
    let described = describe(base, &design, params, &plan);
    let mut seed = Seed::new(design, described);
    seed.refine_tiers = refine_tiers;
    seed.adopts = adopts
        .into_iter()
        .map(|at| shifted(tier, at, inserted))
        .collect();
    Ok(seed)
}

/// The index sets of the pair a split of `tier` by `teeth` teeth makes.
///
/// The first set is the old tier's. The second is the new tier's, or `None` when the two sets are
/// one orbit (a tier on a mirror axis), where the old tier holds both. `None` when the tier has no
/// complete orbits, `teeth` is zero, the new facets would reach the neighbours (twice the offset
/// must be under the smallest gap between facets), or a new set is not a whole orbit of the same
/// size as the old one.
#[must_use]
pub fn split_index_sets(
    design: &Design,
    tier: usize,
    teeth: i32,
) -> Option<(Vec<f64>, Option<Vec<f64>>)> {
    let indices = &design.tiers.get(tier)?.indices;
    let meta = &design.meta;
    let (gear, order) = (meta.gear_teeth_abs(), meta.symmetry_order);
    if gear == 0 || order == 0 || teeth == 0 {
        return None;
    }
    let ring = f64::from(gear);
    let shift = f64::from(teeth.unsigned_abs());
    if 2.0 * shift >= smallest_gap(indices, ring) {
        return None;
    }
    let units = orbit_units(indices, meta);
    if units.is_empty() || units.iter().any(|unit| !unit.is_complete()) {
        return None;
    }
    let full = full_orbit_len(order, meta.mirror);
    let mut low: Vec<f64> = Vec::new();
    let mut high: Vec<f64> = Vec::new();
    for unit in &units {
        let seed = *unit.members.first()?;
        for (target, offset) in [(&mut low, -shift), (&mut high, shift)] {
            let orbit = expected_orbit((seed + offset).rem_euclid(ring), order, meta.mirror, gear);
            if orbit.len() != full {
                return None;
            }
            target.extend(orbit);
        }
    }
    let low = normalize(low, ring);
    let high = normalize(high, ring);
    if low.len() != units.len() * full || high.len() != low.len() {
        return None;
    }
    if sets_match(&low, &high, ring) {
        return Some((low, None));
    }
    let touching = low.iter().any(|a| {
        high.iter()
            .any(|b| ring_distance(*a, *b, ring) < INDEX_TOLERANCE)
    });
    if touching {
        return None;
    }
    Some(if teeth > 0 {
        (low, Some(high))
    } else {
        (high, Some(low))
    })
}

/// What a split does to the design: the two sets and the pair's angle.
struct SplitPlan {
    /// The index set the old tier holds afterwards.
    own: Vec<f64>,
    /// The index set of the new tier, `None` when the old tier holds both.
    other: Option<Vec<f64>>,
    /// The signed angle of the pair.
    angle_deg: f64,
}

/// Checks the precondition of the split and works out its sets and angle.
fn plan_split(base: &BaseAnalysis, params: &SplitParams) -> Result<SplitPlan, BuildRefusal> {
    if !is_splittable_structure(base, params.tier) {
        return Err(BuildRefusal::NotApplicable);
    }
    let old_deg = base
        .design
        .tiers
        .get(params.tier)
        .map(|flat| flat.angle_deg)
        .ok_or(BuildRefusal::NotApplicable)?;
    let (own, other) = split_index_sets(&base.design, params.tier, params.teeth)
        .ok_or(BuildRefusal::NoIndexSet)?;
    let angle_deg = pair_angle(base, old_deg, params.angle_offset_deg, other.is_some())?;
    Ok(SplitPlan {
        own,
        other,
        angle_deg,
    })
}

/// The pair's angle: the old magnitude plus `offset_deg`, on the old side, checked for safety.
fn pair_angle(
    base: &BaseAnalysis,
    old_deg: f64,
    offset_deg: f64,
    second: bool,
) -> Result<f64, BuildRefusal> {
    let magnitude = old_deg.abs() + offset_deg;
    let angle = old_deg.signum() * magnitude;
    if !angle_is_safe(old_deg, angle) || (second && !new_angle_is_safe(angle)) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    let floor = base.material.critical_angle_deg + SAFE_MARGIN_DEG;
    if magnitude < floor && (second || magnitude < old_deg.abs()) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    Ok(angle)
}

/// Whether the tier has what a split needs apart from room on the gear.
fn is_splittable_structure(base: &BaseAnalysis, tier: usize) -> bool {
    editable_tier(base, tier, &[Block::Pavilion])
        && base
            .design
            .tier_id_at(tier)
            .is_some_and(|id| !base.design.tier_relations.contains_key(&id))
}

/// Whether the tier can be split with the smallest offset.
fn is_splittable(base: &BaseAnalysis, tier: usize) -> bool {
    is_splittable_structure(base, tier) && split_index_sets(&base.design, tier, 1).is_some()
}

/// The tiers a split may act on, ascending.
fn splittable_tiers(base: &BaseAnalysis) -> Vec<usize> {
    (0..base.tier_count())
        .filter(|&tier| is_splittable(base, tier))
        .collect()
}

/// The splittable tiers with the largest facets, the largest first, at most [`SPLIT_TIER_LIMIT`].
fn ranked_tiers(base: &BaseAnalysis) -> Vec<usize> {
    let tiers = splittable_tiers(base);
    let Some(reading) = read_stone(&base.design, &base.solved) else {
        return tiers.into_iter().take(SPLIT_TIER_LIMIT).collect();
    };
    let mut scored: Vec<(usize, f64)> = tiers
        .into_iter()
        .map(|tier| (tier, mean_facet_area(base, &reading, tier)))
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored
        .into_iter()
        .take(SPLIT_TIER_LIMIT)
        .map(|(tier, _)| tier)
        .collect()
}

/// The mean area of the live facets of `tier`, zero when it has none.
fn mean_facet_area(base: &BaseAnalysis, reading: &Reading, tier: usize) -> f64 {
    let Some(range) = base.plane_ranges.get(tier) else {
        return 0.0;
    };
    let (sum, count) = reading
        .mesh
        .rings
        .iter()
        .filter(|(plane, ring)| range.contains(plane) && ring.len() >= 3)
        .fold((0.0_f64, 0_u32), |(sum, count), (_, ring)| {
            (sum + polygon_area(ring), count + 1)
        });
    if count == 0 {
        0.0
    } else {
        sum / f64::from(count)
    }
}

/// Cuts the pair into the design: the pair's angle, the old tier's set and, when there is a second
/// tier, the new tier right after the old one with the old tier's constraint and pick.
fn cut_pair(design: &mut Design, tier: usize, plan: &SplitPlan) -> Result<(), BuildRefusal> {
    if let Some(flat) = design.tiers.get_mut(tier) {
        flat.angle_deg = plan.angle_deg;
    }
    apply(
        design,
        Edit::SetIndices {
            index: tier,
            indices: plan.own.clone(),
            detached: Vec::new(),
        },
    )?;
    if let Some(other) = &plan.other {
        let constraint = design
            .tiers
            .get(tier)
            .map(|flat| flat.constraint.clone())
            .ok_or(BuildRefusal::EditRefused)?;
        let added = ConstraintTier {
            angle_deg: plan.angle_deg,
            name: next_free_name(design, Block::Pavilion),
            indices: other.clone(),
            constraint,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        let pick = design.tier_meet_pick(tier).copied();
        apply(
            design,
            Edit::AddTier {
                index: tier + 1,
                tier: added,
            },
        )?;
        if let Some(pick) = pick {
            apply(
                design,
                Edit::SetTierMeetPick {
                    index: tier + 1,
                    pick: Some(pick),
                },
            )?;
        }
    }
    let settled = settle_relations(design) && relations_hold(design).is_ok();
    let held = design.tiers.get(tier).map(|flat| flat.angle_deg.to_bits())
        == Some(plan.angle_deg.to_bits());
    if settled && held {
        Ok(())
    } else {
        Err(BuildRefusal::AngleNotAllowed)
    }
}

/// The record of the split for the explanation and the cache key.
fn describe(
    base: &BaseAnalysis,
    design: &Design,
    params: &SplitParams,
    plan: &SplitPlan,
) -> MoveParams {
    let tier = params.tier;
    let codes = tier_codes(design);
    let mut named = vec![tier];
    if plan.other.is_some() {
        named.push(tier + 1);
    }
    let old_facets = base
        .design
        .tiers
        .get(tier)
        .map_or(0, |flat| flat.indices.len());
    let new_facets = plan.own.len() + plan.other.as_ref().map_or(0, Vec::len);
    let mut described = MoveParams::new(MoveFamily::Split);
    described.tiers = vec![tier];
    described.tier_codes = named
        .iter()
        .filter_map(|&at| codes.get(at).cloned())
        .collect();
    described.index_set = plan.other.clone().unwrap_or_else(|| plan.own.clone());
    described.angle_deg = Some(plan.angle_deg);
    described.angle_offset_deg = Some(params.angle_offset_deg);
    described.teeth = Some(params.teeth);
    described.corner_tiers = corner_tiers(base, design, tier);
    described.count_change = Some(i32::from(plan.other.is_some()));
    described.extra = vec![("facets_added", new_facets.saturating_sub(old_facets) as f64)];
    described
}

/// Whether `tier` is a tier the index moves may change: one of `blocks`, a real facet tier with
/// complete orbits that nothing else is attached to.
pub(super) fn editable_tier(base: &BaseAnalysis, tier: usize, blocks: &[Block]) -> bool {
    let design = &base.design;
    let (Some(flat), Some(id), Some(block)) = (
        design.tiers.get(tier),
        design.tier_id_at(tier),
        base.block_of(tier),
    ) else {
        return false;
    };
    blocks.contains(&block)
        && !is_horizontal_angle(flat.angle_deg)
        && !is_girdle_angle(flat.angle_deg)
        && !flat.indices.is_empty()
        && flat.detached.is_empty()
        && base.orbit_complete.get(tier).copied().unwrap_or(false)
        && design.tier_target(tier).is_none()
        && !design.tier_frosting.contains_key(&id)
        && !design.tier_surfaces.contains_key(&id)
        && !design.cheater_offsets_deg.contains_key(&tier)
}

/// The fired weaknesses of the sensed base that are in `named`, in the order of [`WeaknessKind`].
///
/// Empty when the base has not been sensed or none of them fired.
pub(super) fn fired_addresses(base: &BaseAnalysis, named: &[WeaknessKind]) -> Vec<WeaknessKind> {
    let Some(sense) = base.sense.as_ref() else {
        return Vec::new();
    };
    let fired: BTreeSet<WeaknessKind> = sense
        .weaknesses
        .iter()
        .map(|weakness| weakness.kind)
        .filter(|kind| named.contains(kind))
        .collect();
    fired.into_iter().collect()
}

/// Applies `edit` to `design`, dropping the inverse.
pub(super) fn apply(design: &mut Design, edit: Edit) -> Result<(), BuildRefusal> {
    design
        .apply_edit(edit)
        .map(|_inverse| ())
        .map_err(|_| BuildRefusal::EditRefused)
}

/// The solve of `design`, refused as a solve failure when it does not solve or a tier failed.
pub(super) fn solve_checked(design: &Design) -> Result<Vec<SolvedTier>, BuildRefusal> {
    let failure = || BuildRefusal::Gate(GateFailure::whole(GateFailureKind::Solve));
    let solved = design.solve().map_err(|_| failure())?;
    let failed = solved
        .iter()
        .any(|tier| tier.strategy == SolveStrategy::Failed);
    if failed || solved.len() != design.tiers.len() {
        return Err(failure());
    }
    Ok(solved)
}

/// The flat tiers cut after `tier` in the base design, in cutting order.
pub(super) fn cut_after(base: &BaseAnalysis, tier: usize) -> Vec<usize> {
    base.cutting_order
        .iter()
        .filter_map(|entry| match entry {
            TierRef::Flat(flat) => Some(*flat),
            TierRef::Concave(_) => None,
        })
        .skip_while(|&flat| flat != tier)
        .skip(1)
        .collect()
}

/// Where the base tier `position` sits after `inserted` tiers went in right after `tier`.
pub(super) const fn shifted(tier: usize, position: usize, inserted: usize) -> usize {
    if position > tier {
        position + inserted
    } else {
        position
    }
}

/// The absolute solved mast of a base tier, zero for an unknown tier.
pub(super) fn mast_of(base: &BaseAnalysis, tier: usize) -> f64 {
    base.solved.get(tier).map_or(0.0, |held| held.mast.abs())
}

/// Whether one of the three facets of `pick` belongs to the tier `id`.
pub(super) fn pick_involves(pick: &TierMeetPick, id: TierId) -> bool {
    pick.facets.iter().any(|facet| facet.tier == id)
}

/// Whether `edit` stores a pick that names a facet of the tier `id`.
fn edit_involves(edit: &Edit, id: TierId) -> bool {
    match edit {
        Edit::SetTierMeetPick {
            pick: Some(pick), ..
        } => pick_involves(pick, id),
        Edit::Batch(edits) => edits.iter().any(|inner| edit_involves(inner, id)),
        _ => false,
    }
}

/// `adopt_in_place` for the tiers cut after `tier` that are pinned at a corner made with its facets.
///
/// Each is turned into a picked meet at the corner it passes through, so it follows `tier` when the
/// move changes it. Nothing moves. Returns the adopted positions.
pub(super) fn adopt_dependants(
    design: &mut Design,
    base: &BaseAnalysis,
    tier: usize,
    later: &[usize],
) -> Result<Vec<usize>, BuildRefusal> {
    let Some(id) = design.tier_id_at(tier) else {
        return Ok(Vec::new());
    };
    let mut adopted = Vec::new();
    for &dependant in later {
        let Some(edit) = adopt_in_place(design, &base.solved, dependant) else {
            continue;
        };
        if edit_involves(&edit, id) {
            apply(design, edit)?;
            adopted.push(dependant);
        }
    }
    Ok(adopted)
}

/// `depth_candidates` again for the tiers cut after `tier` whose pick names its facets, after the move changed them.
///
/// `inserted` is the number of tiers that went in right after `tier`. Returns the positions (in the
/// candidate) of the tiers that took a new corner.
pub(super) fn repick_dependants(
    design: &mut Design,
    base: &BaseAnalysis,
    tier: usize,
    later: &[usize],
    inserted: usize,
) -> Result<Vec<usize>, BuildRefusal> {
    let Some(id) = design.tier_id_at(tier) else {
        return Ok(Vec::new());
    };
    let mut repicked = Vec::new();
    for &dependant in later {
        let position = shifted(tier, dependant, inserted);
        let names_tier = design
            .tier_meet_pick(position)
            .is_some_and(|pick| pick_involves(pick, id));
        if !names_tier {
            continue;
        }
        let Some(original) = base.design.tiers.get(dependant) else {
            continue;
        };
        if repick_dependant(base, design, position, mast_of(base, dependant), original)? {
            repicked.push(position);
        }
    }
    Ok(repicked)
}

/// [`repick`] for a dependant whose pick named the changed tier and a facet the change removed
/// from it: the stale pick is cleared and the tier's base constraint put back first, so the
/// candidate solves while the new corners are measured. When no usable new corner lies near the
/// old mast the restored constraint stays, and the tier is left to the gate.
fn repick_dependant(
    base: &BaseAnalysis,
    design: &mut Design,
    tier: usize,
    old_mast: f64,
    original: &ConstraintTier,
) -> Result<bool, BuildRefusal> {
    restore_dependant(design, tier, old_mast, original)?;
    if !old_mast.is_finite() || old_mast <= 0.0 {
        return Ok(false);
    }
    repick(base, design, tier, old_mast)
}

/// Puts back the base constraint of `tier` and clears its pick so the changed stone solves.
/// Should the base constraint no longer hold after the change, the tier is pinned at `old_mast`
/// instead, which always solves.
fn restore_dependant(
    design: &mut Design,
    tier: usize,
    old_mast: f64,
    original: &ConstraintTier,
) -> Result<(), BuildRefusal> {
    apply(
        design,
        Edit::Batch(vec![
            Edit::SetConstraint {
                index: tier,
                constraint: original.constraint.clone(),
            },
            Edit::SetTierMeetPick {
                index: tier,
                pick: None,
            },
        ]),
    )?;
    if solve_checked(design).is_ok() {
        return Ok(());
    }
    if old_mast.is_finite() && old_mast > 0.0 {
        apply(
            design,
            Edit::SetConstraint {
                index: tier,
                constraint: MeetConstraint::ScaleReference(old_mast),
            },
        )?;
        if solve_checked(design).is_ok() {
            return Ok(());
        }
    }
    Err(BuildRefusal::Gate(GateFailure::whole(
        GateFailureKind::Solve,
    )))
}

/// Cuts `tier` to a corner of the stone cut before it within [`REPICK_MAX_MAST_SHIFT`] of
/// `old_mast`: the nearest one whose pick leaves the tier's facets as real as they were in
/// `base` ([`corner_keeps_facets`]).
///
/// A nearer corner is passed over when the tier's facet would vanish or shrink into a sliver
/// there: a depth close to the old one is only worth taking when the facet stays real. `false`
/// (and no change) when the tier cannot take a pick, no corner lies within the shift, or none of
/// them keeps the facets.
pub(super) fn repick(
    base: &BaseAnalysis,
    design: &mut Design,
    tier: usize,
    old_mast: f64,
) -> Result<bool, BuildRefusal> {
    if design.meet_pick_blocked(tier).is_some() || !old_mast.is_finite() || old_mast <= 0.0 {
        return Ok(false);
    }
    let solved = solve_checked(design)?;
    let mut candidates: Vec<(f64, PickCorner)> = depth_candidates(design, &solved, tier)
        .into_iter()
        .map(|corner| ((corner.mast - old_mast).abs(), corner))
        .filter(|(shift, _)| *shift <= REPICK_MAX_MAST_SHIFT * old_mast)
        .collect();
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, corner) in candidates {
        let Some(edit) = design.meet_pick_edit(tier, &corner) else {
            continue;
        };
        let mut trial = design.clone();
        apply(&mut trial, edit.clone())?;
        if !corner_keeps_facets(base, &trial, tier) {
            continue;
        }
        apply(design, edit)?;
        return Ok(true);
    }
    Ok(false)
}

/// The direct meet partners of `tier` in `design`: the tiers of its picked corner, or the tiers its
/// named meet names. Ascending, without duplicates.
pub(super) fn partners_of(design: &Design, tier: usize) -> Vec<usize> {
    let Some(flat) = design.tiers.get(tier) else {
        return Vec::new();
    };
    let mut partners: Vec<usize> = design.tier_meet_pick(tier).map_or_else(
        || flat.meet_target_indices(&design.tiers),
        |pick| {
            pick.facets
                .iter()
                .filter_map(|facet| design.index_of_tier_id(facet.tier))
                .collect()
        },
    );
    partners.sort_unstable();
    partners.dedup();
    partners
}

/// The base positions of the tiers whose facets form the corner `tier` is picked to.
pub(super) fn corner_tiers(base: &BaseAnalysis, design: &Design, tier: usize) -> Vec<usize> {
    let Some(pick) = design.tier_meet_pick(tier) else {
        return Vec::new();
    };
    let mut tiers: Vec<usize> = pick
        .facets
        .iter()
        .filter_map(|facet| base.design.index_of_tier_id(facet.tier))
        .collect();
    tiers.sort_unstable();
    tiers.dedup();
    tiers
}

/// The size of a complete orbit of an off-axis facet: the symmetry order, doubled by a mirror.
pub(super) const fn full_orbit_len(order: u32, mirror: bool) -> usize {
    if mirror {
        order as usize * 2
    } else {
        order as usize
    }
}

/// `set` folded onto the ring, sorted ascending, with positions on one tooth merged (also across
/// the wrap from the last to the first).
pub(super) fn normalize(mut set: Vec<f64>, ring: f64) -> Vec<f64> {
    for value in &mut set {
        *value = value.rem_euclid(ring);
    }
    set.sort_by(f64::total_cmp);
    set.dedup_by(|a, b| ring_distance(*a, *b, ring) < INDEX_TOLERANCE);
    let wraps = set.len() > 1
        && set
            .first()
            .zip(set.last())
            .is_some_and(|(first, last)| ring_distance(*first, *last, ring) < INDEX_TOLERANCE);
    if wraps {
        set.pop();
    }
    set
}

/// Whether two normalized sets hold the same positions.
pub(super) fn sets_match(left: &[f64], right: &[f64], ring: f64) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| ring_distance(*a, *b, ring) < INDEX_TOLERANCE)
}

/// The smallest gap between two neighbouring positions of `indices` on the ring.
fn smallest_gap(indices: &[f64], ring: f64) -> f64 {
    let sorted = normalize(indices.to_vec(), ring);
    match sorted.as_slice() {
        [] => 0.0,
        [_] => ring,
        [first, .., last] => sorted
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(ring - *last + *first, f64::min),
    }
}
