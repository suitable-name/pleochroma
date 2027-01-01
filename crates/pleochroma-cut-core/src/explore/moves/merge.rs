//! M9, the merge of two neighbouring tiers of one block into one.
//!
//! The pair must be crown or pavilion tiers of one block within [`MERGE_MAX_ANGLE_GAP_DEG`] of each
//! other, on index sets that interleave (they share no tooth and every gap between neighbouring
//! facets of the sparser set holds a facet of the other). The kept tier takes the union of both sets
//! and the area-weighted mean of both angles; the other tier is removed with the editor's cascade,
//! its name in the tiers that met it replaced by the kept tier's. A kept tier that was pinned is cut
//! to the corner nearest to the depth that keeps its girdle edge, or keeps that depth when no
//! corner is within reach. Pinned tiers that met either tier are adopted first and every picked
//! corner the merge cut away is picked again.

use super::{
    Applicability, BuildRefusal, Move, Seed, SeedLimits,
    remove::{
        TierArea, addressed, adopt_dependants, apply_all, block_allowed, block_keeps_anchor,
        cascade_edits, code_of, met_picks, nearest_corner, number_seeds, plain_angle, positions_of,
        refine_set, repick_unmet_with, solve_checked_with, tier_areas, touches_relation,
    },
};
use crate::{
    design::{ConstraintTier, DEFAULT_SNAP_MAX_MOVE_FRACTION, Design, PickCorner, mast_through},
    edit::Edit,
    explore::{
        base::BaseAnalysis,
        helpers::angle_is_safe,
        types::{ExploreOptions, MoveFamily, MoveParams, WeaknessKind},
    },
    optics_hints::SAFE_MARGIN_DEG,
    orbit::{OrbitUnit, SAME_POSITION_EPSILON, orbit_units, ring_distance},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};
use std::sync::atomic::{AtomicBool, Ordering};

/// Two tiers merge only when their angles differ by at most this many degrees.
///
/// A start value until the calibration.
pub const MERGE_MAX_ANGLE_GAP_DEG: f64 = 2.5;

/// The most pairs M9 merges, one seed each.
///
/// A start value until the calibration.
pub const MERGE_MAX_SEEDS: usize = 6;

/// A mast at or below this is no depth.
const MIN_MAST: f64 = 1e-9;

/// What M9 merges: two tiers of the base, by position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergeParams {
    /// The tier that stays; it takes the union of the index sets and the mean angle.
    pub tier: usize,
    /// The tier that is merged into it and removed.
    pub partner: usize,
}

/// M9: merges two neighbouring tiers of one block into one.
#[derive(Debug, Clone, Copy, Default)]
pub struct TierMerge;

/// Whether every gap between neighbouring members of `sparse` holds a member of `dense`.
fn gaps_hold(sparse: &[f64], dense: &[f64], ring: f64) -> bool {
    let mut cuts: Vec<f64> = sparse.iter().map(|value| value.rem_euclid(ring)).collect();
    cuts.sort_by(f64::total_cmp);
    let count = cuts.len();
    cuts.iter().enumerate().all(|(at, &start)| {
        let end = cuts.get((at + 1) % count).copied().unwrap_or(start);
        let span = if count == 1 {
            ring
        } else {
            (end - start).rem_euclid(ring)
        };
        dense.iter().any(|&member| {
            let offset = (member.rem_euclid(ring) - start).rem_euclid(ring);
            offset > SAME_POSITION_EPSILON && offset < span - SAME_POSITION_EPSILON
        })
    })
}

/// Whether two index sets share no tooth and interleave.
fn interleave(first: &[f64], second: &[f64], ring: f64) -> bool {
    if first.is_empty() || second.is_empty() {
        return false;
    }
    let shared = first.iter().any(|&a| {
        second
            .iter()
            .any(|&b| ring_distance(a, b, ring) < SAME_POSITION_EPSILON)
    });
    if shared {
        return false;
    }
    if first.len() <= second.len() {
        gaps_hold(first, second, ring)
    } else {
        gaps_hold(second, first, ring)
    }
}

/// Whether `tier` and `partner` of the base are two tiers one block can merge.
fn mergeable(base: &BaseAnalysis, tier: usize, partner: usize) -> bool {
    let design = &base.design;
    let (Some(first), Some(second)) = (design.tiers.get(tier), design.tiers.get(partner)) else {
        return false;
    };
    let block = base.block_of(tier);
    let ring = f64::from(design.meta.gear_teeth_abs());
    tier != partner
        && block == base.block_of(partner)
        && matches!(block, Some(Block::Crown | Block::Pavilion))
        && plain_angle(first.angle_deg)
        && plain_angle(second.angle_deg)
        && (first.angle_deg - second.angle_deg).abs() <= MERGE_MAX_ANGLE_GAP_DEG
        && first.detached.is_empty()
        && second.detached.is_empty()
        && design.tier_target(tier).is_none()
        && design.tier_target(partner).is_none()
        && !touches_relation(design, tier)
        && !touches_relation(design, partner)
        && ring > 0.0
        && interleave(&first.indices, &second.indices, ring)
}

/// The union of two index sets, ascending.
fn union_indices(first: &ConstraintTier, second: &ConstraintTier) -> Vec<f64> {
    let mut union: Vec<f64> = first
        .indices
        .iter()
        .chain(&second.indices)
        .copied()
        .collect();
    union.sort_by(f64::total_cmp);
    union.dedup_by(|a, b| (*a - *b).abs() < SAME_POSITION_EPSILON);
    union
}

/// What the merge does to the kept tier.
struct Plan {
    /// The kept tier's angle after the merge.
    angle_deg: f64,
    /// The kept tier's index set after the merge.
    indices: Vec<f64>,
    /// The depth that keeps the girdle edge of the kept tier, when it is pinned.
    mast: Option<f64>,
}

/// The area-weighted mean angle of the pair, checked against the rules of the gate.
fn merged_angle(
    base: &BaseAnalysis,
    params: &MergeParams,
    areas: Option<&[TierArea]>,
) -> Result<f64, BuildRefusal> {
    let design = &base.design;
    let (Some(first), Some(second)) = (
        design.tiers.get(params.tier),
        design.tiers.get(params.partner),
    ) else {
        return Err(BuildRefusal::NoMergePartner);
    };
    let weight = |at: usize| {
        areas
            .and_then(|list| list.get(at))
            .map_or(1.0, |area| area.total)
    };
    let (weight_tier, weight_partner) = (weight(params.tier), weight(params.partner));
    let total = weight_tier + weight_partner;
    let angle = if total.is_finite() && total > 0.0 {
        weight_tier.mul_add(first.angle_deg, weight_partner * second.angle_deg) / total
    } else {
        f64::midpoint(first.angle_deg, second.angle_deg)
    };
    let floor = base.material.critical_angle_deg + SAFE_MARGIN_DEG;
    let too_shallow = base.block_of(params.tier) == Some(Block::Pavilion)
        && angle.abs() < floor
        && angle.abs() < first.angle_deg.abs();
    if !angle_is_safe(first.angle_deg, angle) || too_shallow {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    Ok(angle)
}

/// The kept tier's new angle, index set and (for a pinned tier) the depth through its hinge.
fn make_plan(
    base: &BaseAnalysis,
    params: &MergeParams,
    areas: Option<&[TierArea]>,
) -> Result<Plan, BuildRefusal> {
    let design = &base.design;
    let (Some(first), Some(second)) = (
        design.tiers.get(params.tier),
        design.tiers.get(params.partner),
    ) else {
        return Err(BuildRefusal::NoMergePartner);
    };
    let indices = union_indices(first, second);
    if !orbit_units(&indices, &design.meta)
        .iter()
        .all(OrbitUnit::is_complete)
    {
        return Err(BuildRefusal::NoIndexSet);
    }
    let angle_deg = merged_angle(base, params, areas)?;
    let mast = if matches!(first.constraint, MeetConstraint::ScaleReference(_)) {
        let hinge = base
            .hinges
            .get(&params.tier)
            .ok_or(BuildRefusal::NoCorner)?;
        let through = mast_through(angle_deg, hinge.azimuth_rad, hinge.side, hinge.point);
        if !(through.is_finite() && through > MIN_MAST) {
            return Err(BuildRefusal::AngleNotAllowed);
        }
        Some(through)
    } else {
        None
    };
    Ok(Plan {
        angle_deg,
        indices,
        mast,
    })
}

/// For a pinned kept tier: cuts it to the corner nearest to `target` when one is within the reach
/// of the gate's snap; otherwise it keeps its pinned depth. Returns the corner when one was taken.
fn cut_merged(
    base: &BaseAnalysis,
    design: &mut Design,
    tier: usize,
    target: Option<f64>,
    cancel: Option<&AtomicBool>,
) -> Result<Option<PickCorner>, BuildRefusal> {
    let Some(target) = target else {
        return Ok(None);
    };
    let solved = solve_checked_with(design, cancel)?;
    if design.meet_pick_blocked(tier).is_some() {
        return Ok(None);
    }
    let reach = DEFAULT_SNAP_MAX_MOVE_FRACTION * base.cut_meets.size;
    let Some(corner) = nearest_corner(design, &solved, tier, target)
        .filter(|corner| (corner.mast - target).abs() <= reach)
    else {
        return Ok(None);
    };
    let Some(edit) = design.meet_pick_edit(tier, &corner) else {
        return Ok(None);
    };
    design
        .apply_edit(edit)
        .map_err(|_| BuildRefusal::EditRefused)?;
    Ok(Some(corner))
}

/// The explanation record of a merge.
fn merge_record(
    base: &BaseAnalysis,
    params: &MergeParams,
    plan: &Plan,
    corner_tiers: Vec<usize>,
) -> MoveParams {
    let old = base
        .design
        .tiers
        .get(params.tier)
        .map_or(0.0, |held| held.angle_deg);
    let other = base
        .design
        .tiers
        .get(params.partner)
        .map_or(0.0, |held| held.angle_deg);
    let mut record = MoveParams::new(MoveFamily::Merge);
    record.tiers = vec![
        params.tier.min(params.partner),
        params.tier.max(params.partner),
    ];
    record.tier_codes = vec![code_of(base, params.tier), code_of(base, params.partner)];
    record.index_set.clone_from(&plan.indices);
    record.angle_deg = Some(plan.angle_deg);
    record.angle_offset_deg = Some(plan.angle_deg - old);
    record.corner_tiers = corner_tiers;
    record.count_change = Some(-1);
    record.extra = vec![("angle_gap_deg", (old - other).abs())];
    record
}

/// Builds the seed that merges `params.partner` into `params.tier`.
///
/// Does not run the gate.
///
/// # Errors
///
/// [`BuildRefusal::NoMergePartner`] when the two tiers cannot be merged; [`BuildRefusal::NoIndexSet`]
/// when the union is no complete orbit; [`BuildRefusal::AngleNotAllowed`] when the mean angle is not
/// safe; [`BuildRefusal::NoCorner`] for a pinned kept tier without a hinge or a tier left without a
/// corner; a gate refusal of step 1 when the stone does not solve.
pub fn build(base: &BaseAnalysis, params: &MergeParams) -> Result<Seed, BuildRefusal> {
    build_with(base, params, tier_areas(base).as_deref(), None)
}

/// The same merge attempt, or `None` if stopped before it could finish.
///
/// # Errors
///
/// Returns the same refusal as [`build`] for a completed attempt.
#[must_use]
pub fn build_while(
    base: &BaseAnalysis,
    params: &MergeParams,
    cancel: &AtomicBool,
) -> Option<Result<Seed, BuildRefusal>> {
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let areas = tier_areas(base);
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let result = build_with(base, params, areas.as_deref(), Some(cancel));
    (!cancel.load(Ordering::Acquire)).then_some(result)
}

/// [`build`] with the facet areas of the base already measured.
fn build_with(
    base: &BaseAnalysis,
    params: &MergeParams,
    areas: Option<&[TierArea]>,
    cancel: Option<&AtomicBool>,
) -> Result<Seed, BuildRefusal> {
    let (tier, partner) = (params.tier, params.partner);
    if !mergeable(base, tier, partner) {
        return Err(BuildRefusal::NoMergePartner);
    }
    let plan = make_plan(base, params, areas)?;
    let old_angle = base
        .design
        .tiers
        .get(tier)
        .map_or(0.0, |held| held.angle_deg);
    let mut design = base.design.clone();
    let adopted = adopt_dependants(base, &mut design, &[tier, partner])?;
    if !block_keeps_anchor(base, &design, partner) {
        return Err(BuildRefusal::NoMergePartner);
    }
    let watch = met_picks(&design, &base.solved);
    let keeper_id = design.tier_id_at(tier).ok_or(BuildRefusal::EditRefused)?;
    let mut edits = cascade_edits(&design, partner, Some(tier));
    edits.push(Edit::SetIndices {
        index: tier,
        indices: plan.indices.clone(),
        detached: Vec::new(),
    });
    edits.push(Edit::RetargetAngles {
        changes: vec![(tier, old_angle, plan.angle_deg)],
    });
    if let Some(mast) = plan.mast {
        edits.push(Edit::SetConstraint {
            index: tier,
            constraint: MeetConstraint::ScaleReference(mast),
        });
    }
    edits.push(Edit::RemoveTier { index: partner });
    apply_all(&mut design, edits)?;
    let keeper = design
        .index_of_tier_id(keeper_id)
        .ok_or(BuildRefusal::EditRefused)?;
    let corner = cut_merged(base, &mut design, keeper, plan.mast, cancel)?;
    let mut repicked = repick_unmet_with(base, &mut design, &watch, cancel)?;
    let mut corner_tiers: Vec<usize> = corner
        .iter()
        .flat_map(|taken| taken.tiers.iter())
        .filter_map(|&at| design.tier_id_at(at))
        .filter_map(|id| base.design.index_of_tier_id(id))
        .collect();
    corner_tiers.sort_unstable();
    corner_tiers.dedup();
    repicked.push(keeper_id);
    Ok(Seed {
        refine_tiers: refine_set(&design, &repicked),
        adopts: positions_of(&design, &adopted).into_iter().collect(),
        params: merge_record(base, params, &plan, corner_tiers),
        design,
    })
}

/// The pairs of the base that merge, closest angles first; the larger tier is kept.
fn merge_pairs(
    base: &BaseAnalysis,
    areas: Option<&[TierArea]>,
    options: &ExploreOptions,
) -> Vec<MergeParams> {
    let total = |at: usize| {
        areas
            .and_then(|list| list.get(at))
            .map_or(0.0, |area| area.total)
    };
    let angle = |at: usize| base.design.tiers.get(at).map_or(0.0, |held| held.angle_deg);
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for first in 0..base.tier_count() {
        for second in first + 1..base.tier_count() {
            if mergeable(base, first, second) && block_allowed(base, first, options) {
                pairs.push((first, second));
            }
        }
    }
    pairs.sort_by(|&(first, second), &(third, fourth)| {
        (angle(first) - angle(second))
            .abs()
            .total_cmp(&(angle(third) - angle(fourth)).abs())
            .then(first.cmp(&third))
            .then(second.cmp(&fourth))
    });
    pairs
        .into_iter()
        .map(|(first, second)| {
            if total(second) > total(first) {
                MergeParams {
                    tier: second,
                    partner: first,
                }
            } else {
                MergeParams {
                    tier: first,
                    partner: second,
                }
            }
        })
        .collect()
}

impl Move for TierMerge {
    fn family(&self) -> MoveFamily {
        MoveFamily::Merge
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        (!merge_pairs(base, None, &ExploreOptions::default()).is_empty()).then(|| Applicability {
            addresses: addressed(base, &[WeaknessKind::Cuttability]),
            control: false,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        if !limits.options.allows(MoveFamily::Merge) {
            return Vec::new();
        }
        let areas = tier_areas(base);
        let cap = limits.max_seeds.min(MERGE_MAX_SEEDS);
        let seeds: Vec<Seed> = merge_pairs(base, areas.as_deref(), &limits.options)
            .iter()
            .filter_map(|params| build_with(base, params, areas.as_deref(), None).ok())
            .take(cap)
            .collect();
        number_seeds(seeds)
    }
}

#[cfg(test)]
mod ring_position_tests {
    use super::interleave;

    /// The merge move decides "the same tooth" with the shared
    /// `orbit::ring_distance` and `SAME_POSITION_EPSILON`: two sets that hold a position pair
    /// just inside the epsilon (also across the wrap) share a tooth and do not interleave, a pair
    /// just outside it is two teeth and does.
    #[test]
    fn the_merge_move_uses_the_shared_same_position_verdict() {
        let ring = 100.0;
        assert!(!interleave(&[0.0], &[5e-7], ring));
        assert!(!interleave(&[0.0], &[ring - 5e-7], ring));
        assert!(interleave(&[0.0], &[2e-6], ring));
        assert!(interleave(&[0.0], &[ring - 2e-6], ring));
    }
}
