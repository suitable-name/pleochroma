//! M12, the index turn (blueprint 3.5): a tier's mirrored pair of facet orbits is turned by a few teeth.
//!
//! A tier of a mirrored design whose facets stand in off-axis pairs (like Pentalume's P2, a few
//! teeth either side of a mirror axis) keeps its angle and its place. Every pair moves by `teeth`
//! teeth toward or away from the nearest axis, and the mirror image moves with it, so the new set
//! is still a whole orbit on the gear. A pair may not reach or cross an axis: that would be another
//! kind of tier, not a turned one.
//!
//! The tiers cut after the turned tier that were pinned at a corner made with its facets are adopted
//! in place before the turn (H2). After it the turned tier, when it is still pinned, and every tier
//! whose pick names its facets take the corner of the new stone nearest their old depth (H1), best
//! effort. See [`super::split`] for the shared steps.

use super::{
    Applicability, BuildRefusal, Move, Seed, SeedLimits,
    split::{
        adopt_dependants, apply, corner_tiers, cut_after, editable_tier, fired_addresses,
        full_orbit_len, mast_of, normalize, partners_of, repick, repick_dependants, sets_match,
        solve_checked,
    },
};
use crate::{
    design::Design,
    edit::Edit,
    explore::{
        base::{BaseAnalysis, tier_codes},
        helpers::adopt_in_place,
        types::{MoveFamily, MoveParams, WeaknessKind},
    },
    orbit::{INDEX_TOLERANCE, expected_orbit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};
use std::collections::BTreeSet;

/// The turns of the seed grid in teeth, in grid order (blueprint 3.5: plus and minus 1 and 2).
///
/// A start value until the calibration. A positive turn moves the facet nearest the lower mirror
/// axis away from it, a negative one toward it.
pub const TURN_TEETH: [i32; 4] = [1, -1, 2, -2];

/// The weaknesses whose moves include the turn (blueprint 3.6).
const TURN_ADDRESSES: [WeaknessKind; 4] = [
    WeaknessKind::OneNoteCenter,
    WeaknessKind::CoarseCenter,
    WeaknessKind::DarkCenter,
    WeaknessKind::Cuttability,
];

/// The blocks whose tiers may be turned: the girdle tiers belong to the outline.
const TURN_BLOCKS: [Block; 2] = [Block::Pavilion, Block::Crown];

/// M12: a tier's index set is turned by one or two teeth, its mirrored pair kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndexTurn;

/// What [`build`] needs to make one index turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnParams {
    /// The tier to turn, as a position in the base design.
    pub tier: usize,
    /// The turn in teeth, signed; see [`TURN_TEETH`].
    pub teeth: i32,
}

impl Move for IndexTurn {
    fn family(&self) -> MoveFamily {
        MoveFamily::Turn
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        if turnable_tiers(base, None).is_empty() {
            return None;
        }
        Some(Applicability {
            addresses: fired_addresses(base, &TURN_ADDRESSES),
            control: false,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        if limits.max_seeds == 0 || !limits.options.allows(MoveFamily::Turn) {
            return Vec::new();
        }
        let tiers = turnable_tiers(base, limits.options.block);
        let mut seeds = Vec::new();
        for teeth in TURN_TEETH {
            for &tier in &tiers {
                if seeds.len() >= limits.max_seeds {
                    return seeds;
                }
                if let Ok(mut seed) = build(base, &TurnParams { tier, teeth }) {
                    seed.params.ordinal = seeds.len();
                    seeds.push(seed);
                }
            }
        }
        seeds
    }
}

/// Builds the seed of one index turn, not gated.
///
/// The seed is solved here once, so every seed that comes back solves.
///
/// # Errors
///
/// `NotApplicable` when the tier is not a pavilion or crown tier whose facets all stand in complete
/// off-axis mirror pairs, or has a target, frosting or cheater offset, or detached facets;
/// `NoIndexSet` when the turn is zero or would bring a pair onto or across an axis, or onto another
/// pair of the tier; `EditRefused` when an edit does not apply; `Gate` with the solve failure when
/// the finished design does not solve.
pub fn build(base: &BaseAnalysis, params: &TurnParams) -> Result<Seed, BuildRefusal> {
    let tier = params.tier;
    let turned = plan_turn(base, params)?;
    let mut design = base.design.clone();
    let later = cut_after(base, tier);
    let mut adopts = Vec::new();
    if let Some(edit) = adopt_in_place(&design, &base.solved, tier) {
        apply(&mut design, edit)?;
        adopts.push(tier);
    }
    adopts.extend(adopt_dependants(&mut design, base, tier, &later)?);
    apply(
        &mut design,
        Edit::SetIndices {
            index: tier,
            indices: turned.clone(),
            detached: Vec::new(),
        },
    )?;
    let mut repicked = Vec::new();
    let pinned = design
        .tiers
        .get(tier)
        .is_some_and(|flat| matches!(flat.constraint, MeetConstraint::ScaleReference(_)));
    if pinned && repick(&mut design, tier, mast_of(base, tier))? {
        repicked.push(tier);
    }
    repicked.extend(repick_dependants(&mut design, base, tier, &later, 0)?);
    solve_checked(&design)?;
    let mut refine_tiers: BTreeSet<usize> = BTreeSet::new();
    refine_tiers.insert(tier);
    refine_tiers.extend(partners_of(&design, tier));
    refine_tiers.extend(repicked);
    refine_tiers.extend(adopts.iter().copied());
    refine_tiers.retain(|&at| at < design.tiers.len());
    let described = describe(base, &design, params, turned);
    let mut seed = Seed::new(design, described);
    seed.refine_tiers = refine_tiers;
    seed.adopts = adopts;
    Ok(seed)
}

/// The index set `tier` holds after a turn of `teeth` teeth.
///
/// Every pair of the tier moves by `teeth` teeth along the ring and its mirror image with it. `None`
/// when the tier does not stand in complete off-axis mirror pairs, `teeth` is zero, a pair would
/// reach or cross a mirror axis, or two turned pairs would fall on each other, or the turn gives
/// the set it already holds.
#[must_use]
pub fn turned_indices(design: &Design, tier: usize, teeth: i32) -> Option<Vec<f64>> {
    let indices = &design.tiers.get(tier)?.indices;
    let seeds = pair_seeds(design, indices)?;
    turn_seeds(design, indices, &seeds, teeth)
}

/// The record of the turn for the explanation and the cache key.
fn describe(
    base: &BaseAnalysis,
    design: &Design,
    params: &TurnParams,
    turned: Vec<f64>,
) -> MoveParams {
    let tier = params.tier;
    let codes = tier_codes(design);
    let mut described = MoveParams::new(MoveFamily::Turn);
    described.tiers = vec![tier];
    described.tier_codes = codes.get(tier).cloned().into_iter().collect();
    described.index_set = turned;
    described.angle_deg = design.tiers.get(tier).map(|flat| flat.angle_deg);
    described.teeth = Some(params.teeth);
    described.corner_tiers = corner_tiers(base, design, tier);
    described.count_change = Some(0);
    described
}

/// Checks the precondition of the turn and works out the new index set.
fn plan_turn(base: &BaseAnalysis, params: &TurnParams) -> Result<Vec<f64>, BuildRefusal> {
    let design = &base.design;
    let indices = &design
        .tiers
        .get(params.tier)
        .ok_or(BuildRefusal::NotApplicable)?
        .indices;
    if !editable_tier(base, params.tier, &TURN_BLOCKS) {
        return Err(BuildRefusal::NotApplicable);
    }
    let seeds = pair_seeds(design, indices).ok_or(BuildRefusal::NotApplicable)?;
    turn_seeds(design, indices, &seeds, params.teeth).ok_or(BuildRefusal::NoIndexSet)
}

/// The tiers of the allowed blocks (all of them without `block`) that can be turned, ascending.
fn turnable_tiers(base: &BaseAnalysis, block: Option<Block>) -> Vec<usize> {
    let blocks: &[Block] = match block {
        Some(Block::Pavilion) => &[Block::Pavilion],
        Some(Block::Crown) => &[Block::Crown],
        Some(Block::Girdle) => &[],
        None => &TURN_BLOCKS,
    };
    (0..base.tier_count())
        .filter(|&tier| {
            editable_tier(base, tier, blocks)
                && TURN_TEETH
                    .iter()
                    .any(|&teeth| turned_indices(&base.design, tier, teeth).is_some())
        })
        .collect()
}

/// One seed facet per orbit unit of `indices`: the member whose position lies strictly between the
/// lower mirror axis and the one half a step further on.
///
/// `None` unless the design is mirrored and every unit is a complete off-axis pair of orbits.
fn pair_seeds(design: &Design, indices: &[f64]) -> Option<Vec<f64>> {
    let meta = &design.meta;
    let (gear, order) = (meta.gear_teeth_abs(), meta.symmetry_order);
    if !meta.mirror || gear == 0 || order == 0 {
        return None;
    }
    let step = f64::from(gear) / f64::from(order);
    let half = step / 2.0;
    let full = full_orbit_len(order, true);
    let units = orbit_units(indices, meta);
    if units.is_empty() {
        return None;
    }
    let mut seeds = Vec::with_capacity(units.len());
    for unit in &units {
        if !unit.is_complete() || unit.expected_len != full {
            return None;
        }
        let seed = unit.members.iter().copied().find(|member| {
            let residue = member.rem_euclid(step);
            residue > INDEX_TOLERANCE && residue < half - INDEX_TOLERANCE
        })?;
        seeds.push(seed);
    }
    Some(seeds)
}

/// The turned set of the pairs `seeds` (one member each) of `indices`, `None` when a turn is not
/// possible. See [`turned_indices`].
fn turn_seeds(design: &Design, indices: &[f64], seeds: &[f64], teeth: i32) -> Option<Vec<f64>> {
    let meta = &design.meta;
    let (gear, order) = (meta.gear_teeth_abs(), meta.symmetry_order);
    if teeth == 0 || gear == 0 || order == 0 {
        return None;
    }
    let ring = f64::from(gear);
    let step = ring / f64::from(order);
    let half = step / 2.0;
    let full = full_orbit_len(order, true);
    let turn = f64::from(teeth);
    let mut turned = Vec::new();
    for &seed in seeds {
        let moved = seed.rem_euclid(step) + turn;
        if moved <= INDEX_TOLERANCE || moved >= half - INDEX_TOLERANCE {
            return None;
        }
        let orbit = expected_orbit((seed + turn).rem_euclid(ring), order, true, gear);
        if orbit.len() != full {
            return None;
        }
        turned.extend(orbit);
    }
    let turned = normalize(turned, ring);
    let old = normalize(indices.to_vec(), ring);
    (turned.len() == old.len() && !sets_match(&turned, &old, ring)).then_some(turned)
}
