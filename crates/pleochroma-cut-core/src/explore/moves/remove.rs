//! M10, the removal of a weak tier, and the helpers M8, M9 and M11 share.
//!
//! A tier is weak when each of its facets is below three times the undersize floor, or (when the
//! sensing names cuttability or a dark pocket) when it is among the smallest tiers of the stone.
//! Removing it is `Edit::RemoveTier` with the cascade of the editor's `remove_tier_with`: every tier
//! that meets the removed tier by name loses that name. Pinned tiers that passed through a corner of
//! the removed tier are turned into picked meets first, and every picked corner the removal
//! cut away is picked again, on the corner nearest to the depth the tier had.
//!
//! The `pub(super)` functions are the shared half: the girdle, merge and pair builders call them
//! through `super::remove`. They are candidates for `helpers.rs`.

use super::{Applicability, BuildRefusal, Move, Seed, SeedLimits};
use crate::{
    design::{
        ConstraintTier, Design, MEET_TOLERANCE_FRACTION, MeetPickState, PickCorner, TierId,
        TierRef, is_girdle_angle, is_horizontal_angle,
    },
    edit::Edit,
    explore::{
        base::{BaseAnalysis, read_stone},
        helpers::{adopt_in_place, depth_candidates},
        types::{
            ExploreOptions, GateFailure, GateFailureKind, MoveFamily, MoveParams, WeaknessKind,
        },
    },
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, polygon_area},
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
use std::{collections::BTreeSet, sync::atomic::AtomicBool};

/// A facet below this many times the undersize floor is weak.
///
/// A start value until the calibration.
pub const WEAK_FACET_FLOOR_FACTOR: f64 = 3.0;

/// The most tiers M10 removes, one seed each.
///
/// A start value until the calibration.
pub const REMOVE_MAX_SEEDS: usize = 4;

/// What one tier of the base shows of its facets, in squares of the stone's width.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct TierArea {
    /// The sum of the areas of the tier's facets that reach the surface.
    pub total: f64,
    /// The area of the largest of them.
    pub largest: f64,
}

/// The facet areas of every tier of the base, `None` when the stone cannot be read.
pub(super) fn tier_areas(base: &BaseAnalysis) -> Option<Vec<TierArea>> {
    let reading = read_stone(&base.design, &base.solved)?;
    let width = reading.metrics.width_axis;
    if !(width.is_finite() && width > 0.0) {
        return None;
    }
    let square = width * width;
    let mut areas = vec![TierArea::default(); base.design.tiers.len()];
    for (plane, ring) in &reading.mesh.rings {
        if ring.len() < 3 {
            continue;
        }
        let Some(tier) = base
            .plane_ranges
            .iter()
            .position(|range| range.contains(plane))
        else {
            continue;
        };
        let area = polygon_area(ring) / square;
        if let Some(held) = areas.get_mut(tier) {
            held.total += area;
            held.largest = held.largest.max(area);
        }
    }
    Some(areas)
}

/// Whether an angle is neither horizontal (table, culet) nor a girdle angle.
pub(super) const fn plain_angle(angle_deg: f64) -> bool {
    !is_horizontal_angle(angle_deg) && !is_girdle_angle(angle_deg)
}

/// The fired weaknesses of the base, empty when it was not sensed.
pub(super) fn fired(base: &BaseAnalysis) -> BTreeSet<WeaknessKind> {
    base.sense.as_ref().map_or_default(|sense| {
        sense
            .weaknesses
            .iter()
            .map(|weakness| weakness.kind)
            .collect()
    })
}

/// The weaknesses of `row` that fired, in the order of [`WeaknessKind`]; empty when not sensed.
pub(super) fn addressed(base: &BaseAnalysis, row: &[WeaknessKind]) -> Vec<WeaknessKind> {
    fired(base)
        .into_iter()
        .filter(|kind| row.contains(kind))
        .collect()
}

/// Whether the options let the move work on `tier`: the block restriction is the tier's block.
pub(super) fn block_allowed(base: &BaseAnalysis, tier: usize, options: &ExploreOptions) -> bool {
    options
        .block
        .is_none_or(|block| base.block_of(tier) == Some(block))
}

/// Numbers the seeds by their place in the list, the last tie-break of every ordering.
pub(super) fn number_seeds(mut seeds: Vec<Seed>) -> Vec<Seed> {
    for (ordinal, seed) in seeds.iter_mut().enumerate() {
        seed.params.ordinal = ordinal;
    }
    seeds
}

/// The code of `tier` ("P2"), empty for an unknown tier.
pub(super) fn code_of(base: &BaseAnalysis, tier: usize) -> String {
    base.code_of(tier).map_or_default(str::to_owned)
}

/// The index set of a tier, ascending.
pub(super) fn sorted_indices(tier: &ConstraintTier) -> Vec<f64> {
    let mut indices = tier.indices.clone();
    indices.sort_by(f64::total_cmp);
    indices
}

/// The positions in `design` of the tiers with these ids, ascending; ids it no longer has are gone.
pub(super) fn positions_of(design: &Design, ids: &[TierId]) -> BTreeSet<usize> {
    ids.iter()
        .filter_map(|&id| design.index_of_tier_id(id))
        .collect()
}

/// The ids of the tiers at `positions` of `design`.
pub(super) fn ids_of(design: &Design, positions: &[usize]) -> Vec<TierId> {
    positions
        .iter()
        .filter_map(|&position| design.tier_id_at(position))
        .collect()
}

/// The tiers that the tiers `ids` meet by name, that meet them by name, and the tiers themselves.
pub(super) fn refine_set(design: &Design, ids: &[TierId]) -> BTreeSet<usize> {
    let mut set = BTreeSet::new();
    for position in positions_of(design, ids) {
        set.insert(position);
        if let Some(tier) = design.tiers.get(position) {
            set.extend(tier.meet_target_indices(&design.tiers));
        }
        set.extend(dependants_of(design, position));
    }
    set
}

/// A solve of `design` that worked on every tier.
///
/// # Errors
///
/// A gate refusal of step 1 when the design does not solve or a tier's solve failed.
pub(super) fn solve_checked_with(
    design: &Design,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SolvedTier>, BuildRefusal> {
    let refusal = || BuildRefusal::Gate(GateFailure::whole(GateFailureKind::Solve));
    let solved = cancel.map_or_else(|| design.solve(), |flag| design.solve_while(flag))
        .map_err(|_| refusal())?;
    if solved.len() != design.tiers.len()
        || solved
            .iter()
            .any(|tier| tier.strategy == SolveStrategy::Failed)
    {
        return Err(refusal());
    }
    Ok(solved)
}

/// Applies `edits` as one batch.
///
/// # Errors
///
/// [`BuildRefusal::EditRefused`] when the design refuses the batch; the design is then unchanged.
pub(super) fn apply_all(design: &mut Design, edits: Vec<Edit>) -> Result<(), BuildRefusal> {
    if edits.is_empty() {
        return Ok(());
    }
    design
        .apply_edit(Edit::Batch(edits))
        .map(drop)
        .map_err(|_| BuildRefusal::EditRefused)
}

/// The flat tiers in the order they are cut.
fn flat_cutting_order(design: &Design) -> Vec<usize> {
    design
        .cutting_order()
        .into_iter()
        .filter_map(|tier_ref| match tier_ref {
            TierRef::Flat(tier) => Some(tier),
            TierRef::Concave(_) => None,
        })
        .collect()
}

/// The tiers that meet `tier` by name.
pub(super) fn dependants_of(design: &Design, tier: usize) -> Vec<usize> {
    design
        .tiers
        .iter()
        .enumerate()
        .filter(|&(index, other)| {
            index != tier && other.meet_target_indices(&design.tiers).contains(&tier)
        })
        .map(|(index, _)| index)
        .collect()
}

/// Whether the tier is driven by a relation or read by one.
pub(super) fn touches_relation(design: &Design, tier: usize) -> bool {
    let Some(id) = design.tier_id_at(tier) else {
        return true;
    };
    design.tier_relations.contains_key(&id)
        || design
            .tier_relations
            .values()
            .any(|relation| relation.references().contains(&id))
}

/// Whether the block of `tier` keeps a tier that sets its size once `tier` is gone.
///
/// A tier that is no anchor (a pinned depth or a target) always leaves the block as it was.
pub(super) fn block_keeps_anchor(base: &BaseAnalysis, design: &Design, tier: usize) -> bool {
    let anchors = |index: usize| {
        design
            .tiers
            .get(index)
            .is_some_and(|held| matches!(held.constraint, MeetConstraint::ScaleReference(_)))
            || design.tier_target(index).is_some()
    };
    if !anchors(tier) {
        return true;
    }
    let block = base.block_of(tier);
    (0..design.tiers.len())
        .any(|other| other != tier && base.block_of(other) == block && anchors(other))
}

/// Whether `tier` of the base can be removed without taking the stone apart.
///
/// Not the table, a girdle tier, the tier that sets the size, a tier with a depth target or a
/// relation; its block keeps another crown or pavilion tier and a tier that sets its size.
pub(super) fn removable(base: &BaseAnalysis, tier: usize) -> bool {
    let design = &base.design;
    let Some(held) = design.tiers.get(tier) else {
        return false;
    };
    let angle = held.angle_deg;
    let culet = is_horizontal_angle(angle) && angle.is_sign_negative();
    if !(plain_angle(angle) || culet) {
        return false;
    }
    if design.sizing_tier() == Some(tier)
        || design.tier_target(tier).is_some()
        || touches_relation(design, tier)
    {
        return false;
    }
    let Some(block) = base.block_of(tier) else {
        return false;
    };
    let mates = (0..design.tiers.len())
        .filter(|&other| {
            other != tier
                && base.block_of(other) == Some(block)
                && design
                    .tiers
                    .get(other)
                    .is_some_and(|mate| plain_angle(mate.angle_deg))
        })
        .count();
    mates > 0 && block_keeps_anchor(base, design, tier)
}

/// The position of the tier a `MeetNamed` token resolves to: the first tier bearing the name
/// exactly, else the first bearing it ignoring case.
fn resolve_token(token: &str, tiers: &[ConstraintTier]) -> Option<usize> {
    tiers
        .iter()
        .position(|tier| tier.names().contains(&token))
        .or_else(|| {
            tiers.iter().position(|tier| {
                tier.names()
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(token))
            })
        })
}

/// `constraint` with every name that resolves to `target` replaced by `replacement`, or dropped
/// when there is none. `None` when the constraint does not name `target`.
fn rewritten_constraint(
    constraint: &MeetConstraint,
    tiers: &[ConstraintTier],
    target: usize,
    replacement: Option<&str>,
) -> Option<MeetConstraint> {
    let MeetConstraint::MeetNamed(names) = constraint else {
        return None;
    };
    let mut changed = false;
    let mut rewritten: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        let next = if resolve_token(name, tiers) == Some(target) {
            changed = true;
            replacement.map(str::to_owned)
        } else {
            Some(name.clone())
        };
        if let Some(next) = next
            && !rewritten.contains(&next)
        {
            rewritten.push(next);
        }
    }
    if !changed {
        return None;
    }
    Some(if rewritten.is_empty() {
        MeetConstraint::MeetExisting
    } else {
        MeetConstraint::MeetNamed(rewritten)
    })
}

/// The edits that take every name of `removed` out of the tiers meeting it by name.
///
/// With a `successor` the name is replaced by the successor's own (the successor itself just loses
/// it); a tier left with no name meets whatever vertex the solver finds. Apply them before the
/// `Edit::RemoveTier`, in the same batch, so their positions still hold. This is the cascade of the
/// editor's `remove_tier_with`.
pub(super) fn cascade_edits(
    design: &Design,
    removed: usize,
    successor: Option<usize>,
) -> Vec<Edit> {
    let successor_name: Option<String> = successor
        .and_then(|at| design.tiers.get(at))
        .and_then(|tier| tier.names().first().map(|name| (*name).to_owned()));
    dependants_of(design, removed)
        .into_iter()
        .filter_map(|index| {
            let tier = design.tiers.get(index)?;
            let replacement = if Some(index) == successor {
                None
            } else {
                successor_name.as_deref()
            };
            let constraint =
                rewritten_constraint(&tier.constraint, &design.tiers, removed, replacement);
            let imported = tier
                .imported_meet
                .as_ref()
                .and_then(|meet| rewritten_constraint(meet, &design.tiers, removed, replacement));
            if constraint.is_none() && imported.is_none() {
                return None;
            }
            let mut updated = tier.clone();
            if let Some(constraint) = constraint {
                updated.constraint = constraint;
            }
            if let Some(imported) = imported {
                updated.imported_meet = Some(imported);
            }
            Some(Edit::ModifyTier {
                index,
                tier: updated,
            })
        })
        .collect()
}

/// `adopt_in_place` for every pinned tier that passes through a corner of the `touched` tiers.
///
/// Each is turned into a picked meet at the corner it passes through (`adopt_in_place`), before the
/// move changes what that corner is. Nothing moves. Girdle tiers stay as they are. Returns the ids
/// of the adopted tiers. `touched` and the tiers of `design` are positions of the base, so call it
/// before the move adds or removes a tier.
///
/// # Errors
///
/// [`BuildRefusal::EditRefused`] when an adoption edit is refused.
pub(super) fn adopt_dependants(
    base: &BaseAnalysis,
    design: &mut Design,
    touched: &[usize],
) -> Result<Vec<TierId>, BuildRefusal> {
    let tolerance = MEET_TOLERANCE_FRACTION * base.cut_meets.size;
    let mut adopted = Vec::new();
    for tier in 0..design.tiers.len() {
        let pinned = design.tiers.get(tier).is_some_and(|held| {
            matches!(held.constraint, MeetConstraint::ScaleReference(_))
                && !is_girdle_angle(held.angle_deg)
        });
        if !pinned || touched.contains(&tier) {
            continue;
        }
        let Some(solved) = base.solved.get(tier) else {
            continue;
        };
        let mast = solved.mast.abs();
        let on_touched = base.corners_of(tier).iter().any(|corner| {
            (corner.mast - mast).abs() <= tolerance
                && corner.tiers.iter().any(|at| touched.contains(at))
        });
        if !on_touched {
            continue;
        }
        let Some(edit) = adopt_in_place(design, &base.solved, tier) else {
            continue;
        };
        let id = design.tier_id_at(tier);
        design
            .apply_edit(edit)
            .map_err(|_| BuildRefusal::EditRefused)?;
        adopted.extend(id);
    }
    Ok(adopted)
}

/// The tiers whose picked corner is met on the stone `solved` of `design`.
pub(super) fn met_picks(design: &Design, solved: &[SolvedTier]) -> BTreeSet<TierId> {
    design
        .meet_pick_states(solved)
        .into_iter()
        .filter(|&(_, state)| state == MeetPickState::Met)
        .filter_map(|(tier, _)| design.tier_id_at(tier))
        .collect()
}

/// The corner `tier` can be cut to whose depth is nearest to `target`, the shallowest of equals.
pub(super) fn nearest_corner(
    design: &Design,
    solved: &[SolvedTier],
    tier: usize,
    target: f64,
) -> Option<PickCorner> {
    depth_candidates(design, solved, tier)
        .into_iter()
        .min_by(|a, b| (a.mast - target).abs().total_cmp(&(b.mast - target).abs()))
}

/// Picks again for the tiers of `watch` whose picked corner the move cut away.
///
/// Walks the tiers in cutting order: a watched tier whose pick is no longer met is cut to the
/// corner nearest to the depth it had in the base. Returns the ids of the tiers picked again.
///
/// # Errors
///
/// A gate refusal of step 1 when the design stops solving, [`BuildRefusal::NoCorner`] when a tier
/// has no corner left, and [`BuildRefusal::EditRefused`] when a pick is refused or the walk does
/// not settle.
pub(super) fn repick_unmet(
    base: &BaseAnalysis,
    design: &mut Design,
    watch: &BTreeSet<TierId>,
) -> Result<Vec<TierId>, BuildRefusal> {
    repick_unmet_with(base, design, watch, None)
}

pub(super) fn repick_unmet_with(
    base: &BaseAnalysis,
    design: &mut Design,
    watch: &BTreeSet<TierId>,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<TierId>, BuildRefusal> {
    let mut repicked: Vec<TierId> = Vec::new();
    for _ in 0..=design.tiers.len() {
        let solved = solve_checked_with(design, cancel)?;
        let states = design.meet_pick_states(&solved);
        let unmet = flat_cutting_order(design).into_iter().find(|&tier| {
            design
                .tier_id_at(tier)
                .is_some_and(|id| watch.contains(&id))
                && states
                    .iter()
                    .any(|&(at, state)| at == tier && state != MeetPickState::Met)
        });
        let Some(tier) = unmet else {
            return Ok(repicked);
        };
        let id = design.tier_id_at(tier).ok_or(BuildRefusal::EditRefused)?;
        let target = base
            .design
            .index_of_tier_id(id)
            .and_then(|at| base.solved.get(at))
            .map_or(0.0, |held| held.mast.abs());
        let corner = nearest_corner(design, &solved, tier, target).ok_or(BuildRefusal::NoCorner)?;
        let edit = design
            .meet_pick_edit(tier, &corner)
            .ok_or(BuildRefusal::NoCorner)?;
        design
            .apply_edit(edit)
            .map_err(|_| BuildRefusal::EditRefused)?;
        if !repicked.contains(&id) {
            repicked.push(id);
        }
    }
    Err(BuildRefusal::EditRefused)
}

/// What M10 removes: one tier of the base, by its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemovalParams {
    /// The tier to remove.
    pub tier: usize,
}

/// M10: removes a weak tier, with the cascade of the editor's removal.
#[derive(Debug, Clone, Copy, Default)]
pub struct WeakTierRemoval;

/// The ids of the tiers a refinement may vary after `tier` is removed: the tiers it met by name,
/// the tiers that met it, and when it had none the other plain tiers of its block.
fn removal_partners(base: &BaseAnalysis, design: &Design, tier: usize) -> Vec<TierId> {
    let mut partners: Vec<usize> = design
        .tiers
        .get(tier)
        .map_or_default(|held| held.meet_target_indices(&design.tiers));
    partners.extend(dependants_of(design, tier));
    if partners.is_empty() {
        let block = base.block_of(tier);
        partners.extend((0..design.tiers.len()).filter(|&other| {
            other != tier
                && base.block_of(other) == block
                && design
                    .tiers
                    .get(other)
                    .is_some_and(|mate| plain_angle(mate.angle_deg))
        }));
    }
    ids_of(design, &partners)
}

/// Builds the seed that removes `params.tier` from the base design.
///
/// Pinned tiers that met the removed tier are adopted first, the names of the removed tier are
/// taken out of the tiers that met it, and every picked corner that was cut away is picked again
/// (`depth_candidates`). Does not run the gate.
///
/// # Errors
///
/// [`BuildRefusal::NotApplicable`] for a tier that cannot be removed (the table, a girdle tier, the
/// tier that sets the size, one with a target or a relation, the last tier of its block, the only
/// tier that sets its block's size); [`BuildRefusal::NoCorner`] when a tier that met the removed
/// one has no corner left; a gate refusal of step 1 when the stone does not solve without it.
pub fn build(base: &BaseAnalysis, params: &RemovalParams) -> Result<Seed, BuildRefusal> {
    let tier = params.tier;
    if !removable(base, tier) {
        return Err(BuildRefusal::NotApplicable);
    }
    let removed = base
        .design
        .tiers
        .get(tier)
        .ok_or(BuildRefusal::NotApplicable)?;
    let mut design = base.design.clone();
    let adopted = adopt_dependants(base, &mut design, &[tier])?;
    if !block_keeps_anchor(base, &design, tier) {
        return Err(BuildRefusal::NotApplicable);
    }
    let watch = met_picks(&design, &base.solved);
    let mut refine_ids = removal_partners(base, &design, tier);
    let mut edits = cascade_edits(&design, tier, None);
    edits.push(Edit::RemoveTier { index: tier });
    apply_all(&mut design, edits)?;
    let repicked = repick_unmet(base, &mut design, &watch)?;
    refine_ids.extend(repicked);
    let facets = removed.indices.len().max(1);
    let mut record = MoveParams::new(MoveFamily::Remove);
    record.tiers = vec![tier];
    record.tier_codes = vec![code_of(base, tier)];
    record.index_set = sorted_indices(removed);
    record.angle_deg = Some(removed.angle_deg);
    record.count_change = Some(-1);
    record.extra = vec![("facets", -(facets as f64))];
    Ok(Seed {
        refine_tiers: positions_of(&design, &refine_ids),
        adopts: positions_of(&design, &adopted).into_iter().collect(),
        design,
        params: record,
    })
}

/// The tiers M10 tries, weakest first: each facet below three times the undersize floor, or any
/// removable tier when the sensing names cuttability or a dark pocket.
fn weak_tiers(base: &BaseAnalysis, limits: &SeedLimits) -> Vec<usize> {
    let Some(areas) = tier_areas(base) else {
        return Vec::new();
    };
    let kinds = fired(base);
    let relaxed =
        kinds.contains(&WeaknessKind::Cuttability) || kinds.contains(&WeaknessKind::DarkPocket);
    let floor = WEAK_FACET_FLOOR_FACTOR * DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2;
    let total = |tier: usize| areas.get(tier).map_or(0.0, |area| area.total);
    let mut tiers: Vec<usize> = (0..base.tier_count())
        .filter(|&tier| {
            removable(base, tier)
                && block_allowed(base, tier, &limits.options)
                && (relaxed || areas.get(tier).is_some_and(|area| area.largest < floor))
        })
        .collect();
    tiers.sort_by(|&a, &b| total(a).total_cmp(&total(b)).then(a.cmp(&b)));
    tiers
}

impl Move for WeakTierRemoval {
    fn family(&self) -> MoveFamily {
        MoveFamily::Remove
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        (0..base.tier_count())
            .any(|tier| removable(base, tier))
            .then(|| Applicability {
                addresses: addressed(base, &[WeaknessKind::DarkPocket, WeaknessKind::Cuttability]),
                control: false,
            })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        if !limits.options.allows(MoveFamily::Remove) {
            return Vec::new();
        }
        let cap = limits.max_seeds.min(REMOVE_MAX_SEEDS);
        let seeds: Vec<Seed> = weak_tiers(base, limits)
            .into_iter()
            .filter_map(|tier| build(base, &RemovalParams { tier }).ok())
            .take(cap)
            .collect();
        number_seeds(seeds)
    }
}
