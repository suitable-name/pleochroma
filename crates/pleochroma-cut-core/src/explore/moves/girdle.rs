//! M8, more or fewer girdle facets, the only move that changes the outline.
//!
//! Two builds. **Add** doubles the girdle: a new girdle tier (`ConstraintTier::girdle`) takes an
//! index set that sits between the facets the girdle has, at the half-width of the girdle tier it
//! doubles, so the polygon gets more sides and no new depth is made up. **Remove** takes a clipping
//! tier (a girdle tier besides the one that holds the polygon) away. Pinned tiers that met a girdle
//! corner are adopted first and every picked corner the change cut away is picked again.
//! The search offers the move only while the option "Keep the outline" is off; the gate then marks
//! the candidate "Outline changed".

use super::{
    Applicability, BuildRefusal, Move, Seed, SeedLimits,
    remove::{
        adopt_dependants, apply_all, block_keeps_anchor, cascade_edits, code_of, dependants_of,
        ids_of, met_picks, number_seeds, positions_of, refine_set, repick_unmet, sorted_indices,
        touches_relation,
    },
};
use crate::{
    design::{ConstraintTier, TierId, is_girdle_angle},
    edit::Edit,
    explore::{
        base::{BaseAnalysis, compare_indices, tier_codes},
        helpers::{index_candidates, next_free_name},
        types::{MoveFamily, MoveParams},
    },
    orbit::{OrbitUnit, SAME_POSITION_EPSILON, orbit_units, ring_distance},
};
use pleochroma::geometry::meet_solver::Block;

/// The most index sets M8 offers for a girdle that doubles.
///
/// A start value until the calibration.
pub const GIRDLE_MAX_SETS: usize = 3;

/// Two index sets of girdle facets closer than this many teeth overlap.
const OVERLAP_TEETH: f64 = 0.5;

/// What M8 does to the girdle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GirdleChange {
    /// Adds a girdle tier between the facets the girdle has.
    Add,
    /// Removes a girdle tier.
    Remove,
}

/// What M8 changes: a girdle tier of the base and, for an addition, the index set of the new tier.
#[derive(Debug, Clone, PartialEq)]
pub struct GirdleParams {
    /// Whether a girdle tier is added or removed.
    pub change: GirdleChange,
    /// The girdle tier of the base: the one whose half-width the new tier takes (for an addition) or
    /// the one that goes (for a removal).
    pub tier: usize,
    /// The index set of the new tier, a complete orbit that shares no tooth with the girdle. Not
    /// read for a removal.
    pub index_set: Vec<f64>,
}

/// M8: more or fewer girdle facets.
#[derive(Debug, Clone, Copy, Default)]
pub struct GirdleFacets;

/// The girdle tiers of the base, ascending.
fn girdle_tiers(base: &BaseAnalysis) -> Vec<usize> {
    base.design
        .tiers
        .iter()
        .enumerate()
        .filter(|(_, tier)| is_girdle_angle(tier.angle_deg))
        .map(|(position, _)| position)
        .collect()
}

/// The half-width of a tier of the base.
fn half_width_of(base: &BaseAnalysis, tier: usize) -> f64 {
    base.solved.get(tier).map_or(0.0, |held| held.mast.abs())
}

/// The girdle tier that holds the polygon: the one with the largest half-width, the first of equals.
fn source_tier(base: &BaseAnalysis) -> Option<usize> {
    girdle_tiers(base)
        .into_iter()
        .fold(None, |best, tier| match best {
            Some(held) if half_width_of(base, held) >= half_width_of(base, tier) => Some(held),
            _ => Some(tier),
        })
}

/// The index positions of every girdle tier of the base.
fn girdle_positions(base: &BaseAnalysis) -> Vec<f64> {
    girdle_tiers(base)
        .iter()
        .filter_map(|&tier| base.design.tiers.get(tier))
        .flat_map(|tier| tier.indices.iter().copied())
        .collect()
}

/// Whether no member of `set` is within [`OVERLAP_TEETH`] of a position of `existing`.
fn disjoint(set: &[f64], existing: &[f64], ring: f64) -> bool {
    set.iter().all(|&value| {
        existing
            .iter()
            .all(|&other| ring_distance(value, other, ring) >= OVERLAP_TEETH)
    })
}

/// How unevenly the girdle would be spaced with `set` added: the largest gap minus the smallest.
fn unevenness(existing: &[f64], set: &[f64], ring: f64) -> f64 {
    let mut positions: Vec<f64> = existing
        .iter()
        .chain(set)
        .map(|value| value.rem_euclid(ring))
        .collect();
    positions.sort_by(f64::total_cmp);
    let count = positions.len();
    if count < 2 {
        return 0.0;
    }
    let (low, high) = positions.iter().enumerate().fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(low, high), (at, &start)| {
            let end = positions.get((at + 1) % count).copied().unwrap_or(start);
            let gap = (end - start).rem_euclid(ring);
            (low.min(gap), high.max(gap))
        },
    );
    high - low
}

/// The index sets a doubled girdle may take, the most evenly spaced first.
///
/// They come from the gear and the symmetry (`index_candidates`) and share no tooth with the girdle
/// the base has.
fn add_sets(base: &BaseAnalysis) -> Vec<Vec<f64>> {
    let girdles = girdle_tiers(base);
    let ring = f64::from(base.design.meta.gear_teeth_abs());
    if girdles.is_empty() || ring <= 0.0 {
        return Vec::new();
    }
    let existing = girdle_positions(base);
    let mut scored: Vec<(f64, Vec<f64>)> = index_candidates(base, Block::Girdle, &girdles)
        .into_iter()
        .filter(|set| !set.is_empty() && disjoint(set, &existing, ring))
        .map(|set| (unevenness(&existing, &set, ring), set))
        .collect();
    scored.sort_by(|(left, first), (right, second)| {
        left.total_cmp(right)
            .then_with(|| compare_indices(first, second))
    });
    scored
        .into_iter()
        .take(GIRDLE_MAX_SETS)
        .map(|(_, set)| set)
        .collect()
}

/// The index set of an addition, sorted, checked to be a complete orbit that does not overlap the
/// girdle the base has.
fn checked_set(base: &BaseAnalysis, index_set: &[f64]) -> Result<Vec<f64>, BuildRefusal> {
    let ring = f64::from(base.design.meta.gear_teeth_abs());
    let mut set = index_set.to_vec();
    set.sort_by(f64::total_cmp);
    set.dedup_by(|a, b| (*a - *b).abs() < SAME_POSITION_EPSILON);
    if set.is_empty() || ring <= 0.0 || set.iter().any(|value| !value.is_finite()) {
        return Err(BuildRefusal::NoIndexSet);
    }
    let complete = orbit_units(&set, &base.design.meta)
        .iter()
        .all(OrbitUnit::is_complete);
    if !complete || !disjoint(&set, &girdle_positions(base), ring) {
        return Err(BuildRefusal::NoIndexSet);
    }
    Ok(set)
}

/// Builds the seed that adds a girdle tier at the half-width of `params.tier`.
fn build_add(base: &BaseAnalysis, params: &GirdleParams) -> Result<Seed, BuildRefusal> {
    let source = params.tier;
    let half_width = half_width_of(base, source);
    let is_girdle = base
        .design
        .tiers
        .get(source)
        .is_some_and(|held| is_girdle_angle(held.angle_deg));
    if !(is_girdle && half_width.is_finite() && half_width > 0.0) {
        return Err(BuildRefusal::NotApplicable);
    }
    let set = checked_set(base, &params.index_set)?;
    let girdles = girdle_tiers(base);
    let mut design = base.design.clone();
    let adopted = adopt_dependants(base, &mut design, &girdles)?;
    let watch = met_picks(&design, &base.solved);
    let position = girdles
        .iter()
        .copied()
        .max()
        .map_or(design.tiers.len(), |last| last + 1);
    let name = next_free_name(&design, Block::Girdle);
    let added = ConstraintTier::girdle(&name, half_width, &set);
    apply_all(
        &mut design,
        vec![Edit::AddTier {
            index: position,
            tier: added,
        }],
    )?;
    let new_id = design
        .tier_id_at(position)
        .ok_or(BuildRefusal::EditRefused)?;
    let mut refine_ids = repick_unmet(base, &mut design, &watch)?;
    refine_ids.push(new_id);
    let code = tier_codes(&design).get(position).cloned().unwrap_or(name);
    let mut record = MoveParams::new(MoveFamily::Girdle);
    record.tiers = vec![source];
    record.tier_codes = vec![code_of(base, source), code];
    record.angle_deg = Some(90.0);
    record.count_change = Some(1);
    record.extra = vec![("facets", set.len() as f64), ("half_width", half_width)];
    record.index_set = set;
    Ok(Seed {
        refine_tiers: refine_set(&design, &refine_ids),
        adopts: positions_of(&design, &adopted).into_iter().collect(),
        design,
        params: record,
    })
}

/// Builds the seed that removes the girdle tier `params.tier`.
fn build_remove(base: &BaseAnalysis, params: &GirdleParams) -> Result<Seed, BuildRefusal> {
    let tier = params.tier;
    let girdles = girdle_tiers(base);
    let usable = girdles.len() >= 2
        && girdles.contains(&tier)
        && base.design.sizing_tier() != Some(tier)
        && base.design.tier_target(tier).is_none()
        && !touches_relation(&base.design, tier);
    let removed = base
        .design
        .tiers
        .get(tier)
        .filter(|_| usable)
        .ok_or(BuildRefusal::NotApplicable)?;
    let mut design = base.design.clone();
    let adopted = adopt_dependants(base, &mut design, &[tier])?;
    if !block_keeps_anchor(base, &design, tier) {
        return Err(BuildRefusal::NotApplicable);
    }
    let watch = met_picks(&design, &base.solved);
    let mut partners = removed.meet_target_indices(&design.tiers);
    partners.extend(dependants_of(&design, tier));
    partners.extend(girdles.iter().copied().filter(|&other| other != tier));
    let mut refine_ids: Vec<TierId> = ids_of(&design, &partners);
    let mut edits = cascade_edits(&design, tier, None);
    edits.push(Edit::RemoveTier { index: tier });
    apply_all(&mut design, edits)?;
    refine_ids.extend(repick_unmet(base, &mut design, &watch)?);
    let mut record = MoveParams::new(MoveFamily::Girdle);
    record.tiers = vec![tier];
    record.tier_codes = vec![code_of(base, tier)];
    record.index_set = sorted_indices(removed);
    record.angle_deg = Some(90.0);
    record.count_change = Some(-1);
    record.extra = vec![("facets", -(removed.indices.len().max(1) as f64))];
    Ok(Seed {
        refine_tiers: refine_set(&design, &refine_ids),
        adopts: positions_of(&design, &adopted).into_iter().collect(),
        design,
        params: record,
    })
}

/// Builds the seed that changes the girdle as `params` says.
///
/// Does not run the gate, and does not look at the option "Keep the outline": that belongs to
/// `seeds` (the manual command asks for the change by hand). The outline changes, so the gate
/// must be given the girdle family.
///
/// # Errors
///
/// [`BuildRefusal::NotApplicable`] when `params.tier` is no girdle tier (or, for a removal, the
/// design has one girdle tier only, or the tier sets the size or has a target or a relation);
/// [`BuildRefusal::NoIndexSet`] when the index set of an addition is not a complete orbit or overlaps
/// the girdle; [`BuildRefusal::NoCorner`] when a tier that met a girdle corner has none left; a gate
/// refusal of step 1 when the stone does not solve.
pub fn build(base: &BaseAnalysis, params: &GirdleParams) -> Result<Seed, BuildRefusal> {
    match params.change {
        GirdleChange::Add => build_add(base, params),
        GirdleChange::Remove => build_remove(base, params),
    }
}

impl Move for GirdleFacets {
    fn family(&self) -> MoveFamily {
        MoveFamily::Girdle
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        source_tier(base).map(|_| Applicability {
            addresses: Vec::new(),
            control: false,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        let options = &limits.options;
        if !options.allows(MoveFamily::Girdle) || options.block.is_some() || limits.max_seeds == 0 {
            return Vec::new();
        }
        let Some(source) = source_tier(base) else {
            return Vec::new();
        };
        let mut grid: Vec<GirdleParams> = add_sets(base)
            .into_iter()
            .map(|index_set| GirdleParams {
                change: GirdleChange::Add,
                tier: source,
                index_set,
            })
            .collect();
        grid.extend(
            girdle_tiers(base)
                .into_iter()
                .filter(|&tier| tier != source)
                .map(|tier| GirdleParams {
                    change: GirdleChange::Remove,
                    tier,
                    index_set: Vec::new(),
                }),
        );
        let seeds: Vec<Seed> = grid
            .iter()
            .filter_map(|params| build(base, params).ok())
            .take(limits.max_seeds)
            .collect();
        number_seeds(seeds)
    }
}
