//! The helpers every move builder shares.
//!
//! - [`depth_candidates`]: a new or re-cut tier never gets a free depth; its candidates are the
//!   corners the stone cut so far offers.
//! - [`adopt_in_place`]: a tier pinned to a depth that passes through a corner is turned into a
//!   picked meet at that corner, and nothing moves.
//! - [`corner_keeps_facets`]: whether a picked corner leaves a tier's facets as real as they were
//!   before the move (a re-pick passes over a nearer corner that would vanish or undersize them).
//! - [`index_candidates`]: the index sets a new tier may take, from the gear and the symmetry.
//! - [`angle_is_safe`], [`new_angle_is_safe`], [`settle_relations`] and [`next_free_name`]: the
//!   rules the gate checks, offered to the builders so a seed is built to pass them.
//!
//! None of these changes a design; they return edits and plain data.

use super::base::{BaseAnalysis, compare_indices, read_stone, stone_size, warning_counts};
use crate::{
    design::{
        Design, MEET_TOLERANCE_FRACTION, PickCorner, compute_tier_labels, is_girdle_angle,
        is_horizontal_angle,
    },
    edit::Edit,
    manufacturability::{
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability_flat_with_geometry,
    },
    optimize::MAX_SAFE_CANDIDATE_ANGLE_DEG,
    orbit::{SAME_POSITION_EPSILON, expected_orbit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, SolveStrategy, SolvedTier};

/// The most index sets [`index_candidates`] returns.
pub const MAX_INDEX_SETS: usize = 6;

/// A follower's angle may differ from its relation's result by this much, in degrees.
const RELATION_TOLERANCE_DEG: f64 = 1e-9;

/// The corners tier `tier` can be cut to on the stone cut before it, shallowest first.
///
/// These are [`Design::pick_corners`] without the corners that have an unnamed tier (a name is what
/// a picked meet is stored by), ordered by the mast that puts the tier through the corner and then by
/// position, so the order does not depend on the solid's own corner order. The builder applies
/// [`Design::meet_pick_edit`] with the corner it chooses. Empty when `solved` is not aligned with
/// the tiers, the stone does not close, `tier` is no flat tier, or nothing is cut before it.
#[must_use]
pub fn depth_candidates(design: &Design, solved: &[SolvedTier], tier: usize) -> Vec<PickCorner> {
    let Some(mut corners) = design.pick_corners(solved, tier) else {
        return Vec::new();
    };
    corners.retain(|corner| corner.unnamed_tier.is_none());
    corners.sort_by(|a, b| {
        a.mast
            .total_cmp(&b.mast)
            .then_with(|| a.point.x.total_cmp(&b.point.x))
            .then_with(|| a.point.y.total_cmp(&b.point.y))
            .then_with(|| a.point.z.total_cmp(&b.point.z))
    });
    corners
}

/// The edit that turns `tier` from a depth it holds into a picked meet at the corner it
/// already passes through, or `None` when there is none to adopt.
///
/// The corner is the one whose mast equals the tier's solved mast within
/// [`MEET_TOLERANCE_FRACTION`] of the stone's size (the nearest, the first of equals). The planes do
/// not change: applying the edit and solving again gives the same stone. `None` for a tier that
///
/// - is not in `design`, or whose solve failed, or when `solved` is not aligned;
/// - already has a pick, or has an authored target (a target would be dropped by the pick);
/// - cannot take a pick at all (`Design::meet_pick_blocked`: first cut, sizing tier, sole anchor);
/// - passes through no named corner of the stone cut before it. Such a tier stays pinned; the
///   caller reports it.
#[must_use]
pub fn adopt_in_place(design: &Design, solved: &[SolvedTier], tier: usize) -> Option<Edit> {
    let held = solved.get(tier)?;
    if solved.len() != design.tiers.len()
        || held.strategy == SolveStrategy::Failed
        || design.tier_meet_pick(tier).is_some()
        || design.tier_target(tier).is_some()
        || design.meet_pick_blocked(tier).is_some()
    {
        return None;
    }
    let reading = read_stone(design, solved)?;
    let tolerance = MEET_TOLERANCE_FRACTION * stone_size(&reading.mesh);
    let mast = held.mast.abs();
    let corner = depth_candidates(design, solved, tier)
        .into_iter()
        .filter(|corner| (corner.mast - mast).abs() <= tolerance)
        .min_by(|a, b| (a.mast - mast).abs().total_cmp(&(b.mast - mast).abs()))?;
    design.meet_pick_edit(tier, &corner)
}

/// Whether the pick `trial` holds for `tier` leaves the tier's facets as real as in `base`.
///
/// That is, the candidate solves and closes, and its vanished and undersized facet counts on the
/// tier are no higher than the base tier's (the same comparison as the gate's step 6).
///
/// A re-pick uses this to pass over a nearer corner at which the tier's facet would vanish or
/// shrink into a sliver.
#[must_use]
pub fn corner_keeps_facets(base: &BaseAnalysis, trial: &Design, tier: usize) -> bool {
    let Some(id) = trial.tier_id_at(tier) else {
        return false;
    };
    let Ok(solved) = trial.solve() else {
        return false;
    };
    if solved.len() != trial.tiers.len()
        || solved
            .iter()
            .any(|held| held.strategy == SolveStrategy::Failed)
    {
        return false;
    }
    let Some(reading) = read_stone(trial, &solved) else {
        return false;
    };
    let warnings = check_manufacturability_flat_with_geometry(
        trial,
        &solved,
        Some(&reading.mesh),
        Some(&reading.metrics),
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    let counts = warning_counts(&warnings);
    let now = counts.get(&id).copied().unwrap_or_default();
    let before = base.warning_counts.get(&id).copied().unwrap_or_default();
    now.vanishing <= before.vanishing && now.undersized <= before.undersized
}

/// One tooth per orbit unit of every tier of `block`, in tier order.
fn block_teeth(base: &BaseAnalysis, block: Block) -> Vec<f64> {
    base.tiers_of_block(block)
        .into_iter()
        .filter_map(|tier| base.design.tiers.get(tier))
        .flat_map(|tier| orbit_units(&tier.indices, &base.design.meta))
        .filter_map(|unit| unit.members.first().copied())
        .collect()
}

/// The tooth at the middle of the gap between each two neighbouring facet azimuths of the tiers
/// `cut_into`, rounded to the nearest tooth. Empty when they have fewer than two azimuths.
fn bisector_teeth(base: &BaseAnalysis, cut_into: &[usize], ring: f64) -> Vec<f64> {
    let mut azimuths: Vec<f64> = cut_into
        .iter()
        .filter_map(|&tier| base.design.tiers.get(tier))
        .flat_map(|tier| tier.indices.iter().map(|index| index.rem_euclid(ring)))
        .collect();
    azimuths.sort_by(f64::total_cmp);
    azimuths.dedup_by(|a, b| (*a - *b).abs() < SAME_POSITION_EPSILON);
    let Some(&first) = azimuths.first() else {
        return Vec::new();
    };
    if azimuths.len() < 2 {
        return Vec::new();
    }
    azimuths
        .iter()
        .enumerate()
        .map(|(at, &start)| {
            let end = azimuths.get(at + 1).copied().unwrap_or(first + ring);
            f64::midpoint(start, end).round().rem_euclid(ring)
        })
        .collect()
}

/// Whether two sorted index sets hold the same positions.
fn same_set(left: &[f64], right: &[f64]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| (a - b).abs() < SAME_POSITION_EPSILON)
}

/// The index sets a new tier of `block` may take when it
/// cuts into the tiers `cut_into`.
///
/// Each set is the whole orbit of one seed tooth under the design's symmetry order and mirror
/// ([`expected_orbit`]), so a set is always a complete orbit on the gear. The seed teeth, in this
/// priority: (a) one tooth per orbit unit of each tier of the same block, (b) the bisectors between
/// neighbouring facet azimuths of the tiers cut into, rounded to the nearest tooth, (c) those teeth
/// shifted by one tooth either way. Duplicates are dropped as they are met; the first
/// [`MAX_INDEX_SETS`] are kept and returned ascending. Empty for a design without a gear.
#[must_use]
pub fn index_candidates(base: &BaseAnalysis, block: Block, cut_into: &[usize]) -> Vec<Vec<f64>> {
    let meta = &base.design.meta;
    let gear = meta.gear_teeth_abs();
    if gear == 0 {
        return Vec::new();
    }
    let ring = f64::from(gear);
    let own = block_teeth(base, block);
    let between = bisector_teeth(base, cut_into, ring);
    let shifted: Vec<f64> = own
        .iter()
        .chain(&between)
        .flat_map(|&tooth| [tooth - 1.0, tooth + 1.0])
        .collect();
    let mut sets: Vec<Vec<f64>> = Vec::new();
    for tooth in own.iter().chain(&between).chain(&shifted) {
        if sets.len() >= MAX_INDEX_SETS {
            break;
        }
        let set = expected_orbit(
            tooth.rem_euclid(ring),
            meta.symmetry_order,
            meta.mirror,
            gear,
        );
        if !sets.iter().any(|held| same_set(held, &set)) {
            sets.push(set);
        }
    }
    sets.sort_by(|a, b| compare_indices(a, b));
    sets
}

/// The rule of the optimizer and the gate for a tier that keeps its place: whether `candidate_deg`
/// is a safe angle for a tier authored at `original_deg`.
///
/// Unsafe when it is not finite, when its magnitude reaches `MAX_SAFE_CANDIDATE_ANGLE_DEG`, when it
/// lands on the girdle plane (zero, either sign), or when its sign differs from the original's: the
/// sign picks the crown or pavilion side, and crossing it can remove a block's anchor.
#[must_use]
pub fn angle_is_safe(original_deg: f64, candidate_deg: f64) -> bool {
    if !candidate_deg.is_finite() || candidate_deg.abs() >= MAX_SAFE_CANDIDATE_ANGLE_DEG {
        return false;
    }
    candidate_deg != 0.0 && candidate_deg.is_sign_negative() == original_deg.is_sign_negative()
}

/// Whether `angle_deg` is a safe angle for a tier that is new: a girdle or horizontal tier is its
/// own kind of angle; any other must be finite, not zero and short of the safe maximum.
#[must_use]
pub fn new_angle_is_safe(angle_deg: f64) -> bool {
    if !angle_deg.is_finite() {
        return false;
    }
    is_girdle_angle(angle_deg)
        || is_horizontal_angle(angle_deg)
        || (angle_deg != 0.0 && angle_deg.abs() < MAX_SAFE_CANDIDATE_ANGLE_DEG)
}

/// Moves every tier that follows a relation to the angle its relation gives now.
///
/// A builder calls it after it changed the angle of a tier that another tier reads. `false` when the
/// relations cannot be worked out or give a follower an angle that is not safe; the caller drops
/// the seed. A design without relations is left alone.
pub fn settle_relations(design: &mut Design) -> bool {
    if design.tier_relations.is_empty() {
        return true;
    }
    let Ok(updates) = design.evaluate_relations() else {
        return false;
    };
    for (position, angle_deg) in updates {
        let Some(tier) = design.tiers.get_mut(position) else {
            return false;
        };
        if tier.angle_deg.to_bits() == angle_deg.to_bits() {
            continue;
        }
        if !angle_is_safe(tier.angle_deg, angle_deg) {
            return false;
        }
        tier.angle_deg = angle_deg;
    }
    true
}

/// Whether the relations of `design` give every follower the angle it holds, within a hair.
///
/// `Err` carries the position of the first follower that drifted, or `None` when the relations
/// themselves cannot be worked out.
///
/// # Errors
///
/// `Err(Some(position))` for a follower whose angle differs from its relation's result by more than
/// 1e-9 degrees; `Err(None)` when the relations do not evaluate (a missing tier, a cycle, a result
/// that is not an angle).
pub fn relations_hold(design: &Design) -> Result<(), Option<usize>> {
    let updates = design.evaluate_relations().map_err(|_| None)?;
    for (position, angle_deg) in updates {
        let held = design.tiers.get(position).map(|tier| tier.angle_deg);
        if held.is_none_or(|angle| (angle - angle_deg).abs() > RELATION_TOLERANCE_DEG) {
            return Err(Some(position));
        }
    }
    Ok(())
}

/// The name a new tier of `block` gets: the next free code of its block ("P4", "C4", "G3").
///
/// One past the highest number among the codes of the tiers of that letter ([`compute_tier_labels`]),
/// raised until no tier is already named so. A tier appended last in its block has exactly this code,
/// which is why the moves insert new tiers late.
#[must_use]
pub fn next_free_name(design: &Design, block: Block) -> String {
    let prefix = match block {
        Block::Crown => 'C',
        Block::Pavilion => 'P',
        Block::Girdle => 'G',
    };
    let labels = compute_tier_labels(&design.tiers);
    let highest = labels
        .iter()
        .filter_map(|label| label.code.strip_prefix(prefix)?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    let mut number = highest + 1;
    loop {
        let name = format!("{prefix}{number}");
        let named = design.tiers.iter().any(|tier| {
            tier.names()
                .iter()
                .any(|held| held.eq_ignore_ascii_case(&name))
        });
        let coded = labels
            .iter()
            .any(|label| label.code.eq_ignore_ascii_case(&name));
        if !named && !coded {
            return name;
        }
        number += 1;
    }
}
