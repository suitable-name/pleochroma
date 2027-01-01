//! Restores per-tier state from a design file's tier tables onto a fresh [`Design`].
//!
//! The helpers cover notes, cheater offsets, ids, targets, relations and concave tiers. The
//! design file loader ([`crate::native::design_from_file`]) uses them.

use super::MaterialResolution;
use crate::{
    design::{
        ConstraintTier, Design, PickedFacet, RelationError, TierFrosting, TierId, TierMeetPick,
        TierRelation,
    },
    native::{
        convert::{concave_tier_from_table, meet_constraint_from_native, tier_target_from_native},
        design_load::ConcaveTierLoadError,
    },
};
use pleochroma_formats::native::{
    ConcaveTierTable, MeetPickFacetTable, NativeTierTarget, TierTable,
};
use std::collections::{BTreeMap, BTreeSet};

/// The [`MaterialResolution`] of `name`, by exact built-in name (see that type for the
/// heuristic).
///
/// This does not use [`pleochroma::optics::materials::GemMaterial::by_name`], whose substring
/// fallback would report "My Blue Sapphire" as `Known`. The `.asc`'s `I` line would then take
/// Sapphire's refractive index.
pub(in crate::native) fn material_resolution_of(name: Option<&str>) -> MaterialResolution {
    match name {
        None => MaterialResolution::NoneSelected,
        Some(name) if crate::material::built_in_material_by_exact_name(name).is_some() => {
            MaterialResolution::Known
        }
        Some(_) => MaterialResolution::Unresolved,
    }
}

/// Collects [`Design::tier_notes`] from a file's `tiers` array, keyed by array
/// position. Takes a reference (not ownership) since the caller still needs to move
/// the tier tables themselves into the tier list afterward.
pub(in crate::native) fn tier_notes_from_native(
    native_tiers: &[TierTable],
) -> BTreeMap<usize, String> {
    native_tiers
        .iter()
        .enumerate()
        .filter_map(|(index, saved)| saved.note.clone().map(|note| (index, note)))
        .collect()
}

/// Collects [`Design::cheater_offsets_deg`] from a file's `tiers` array, keyed by
/// array position. Exactly [`tier_notes_from_native`]'s own shape, one field over.
pub(in crate::native) fn cheater_offsets_from_native(
    native_tiers: &[TierTable],
) -> BTreeMap<usize, f64> {
    native_tiers
        .iter()
        .enumerate()
        .filter_map(|(index, saved)| saved.cheater_offset_deg.map(|offset| (index, offset)))
        .collect()
}

/// Every tier's saved [`TierTable::tier_id`], in order. `None` for a tier with no id, such as
/// one from a file that predates the field. Non-consuming, so a caller extracts this before
/// `native_tiers` is consumed to build the tier list. [`apply_tier_ids_and_targets`] uses it.
pub(in crate::native) fn raw_tier_ids_from_native(native_tiers: &[TierTable]) -> Vec<Option<u64>> {
    native_tiers.iter().map(|t| t.tier_id).collect()
}

/// [`raw_tier_ids_from_native`]'s counterpart for [`TierTable::target`].
pub(in crate::native) fn raw_tier_targets_from_native(
    native_tiers: &[TierTable],
) -> Vec<Option<NativeTierTarget>> {
    native_tiers.iter().map(|t| t.target).collect()
}

/// The highest id a file may name for a tier. A larger one is treated as missing and the tier
/// gets a fresh id: ids are written as TOML integers, which stop at `i64::MAX`, and a counter
/// that starts above that would hand out ids no file can hold.
const MAX_RESTORED_TIER_ID: u64 = 4_294_967_295;

/// Moves [`Design::next_tier_id`] past the highest id in `ids` that [`MAX_RESTORED_TIER_ID`]
/// allows, so no fresh id equals a restored one.
fn reserve_ids_past(design: &mut Design, ids: impl Iterator<Item = u64>) {
    if let Some(max_restored) = ids.filter(|id| *id <= MAX_RESTORED_TIER_ID).max() {
        design.next_tier_id = design.next_tier_id.max(max_restored.saturating_add(1));
    }
}

/// Moves [`Design::next_tier_id`] past the ids the concave tiers of the file name. It runs
/// before [`apply_tier_ids_and_targets`], so a flat tier without an id cannot be given the
/// number a concave tier recorded (the concave tier would then lose its id, and the cutting
/// marks that hang on it).
pub(in crate::native) fn reserve_concave_ids(design: &mut Design, tables: &[ConcaveTierTable]) {
    reserve_ids_past(
        design,
        tables.iter().filter_map(|table| table.concave_tier_id),
    );
}

/// Restores `design.tier_ids` and `design.tier_targets` from `raw_ids` and `raw_targets`,
/// captured before the file's `tiers` array was consumed. Constructors such as
/// `Design::new` assign fresh ids, so without this the ids and targets would be lost.
///
/// Each `Some(id)` is restored verbatim, except a duplicate and an id above
/// [`MAX_RESTORED_TIER_ID`]. Only the first holder of an id keeps it. Later holders get fresh
/// ids, since two tiers sharing a [`TierId`] would make the id-keyed maps pick the wrong tier.
/// [`Design::next_tier_id`] is first bumped past the highest restored id, so
/// [`Design::allocate_tier_id`] cannot hand out a claimed id.
///
/// `design.tier_ids` is replaced wholesale, because the tiers were rebuilt from this same
/// list. `design.tier_targets` is keyed by the id each tier ended up with.
///
/// `raw_ids`, `raw_targets` and `design.tiers` must have the same length and order.
pub(in crate::native) fn apply_tier_ids_and_targets(
    design: &mut Design,
    raw_ids: Vec<Option<u64>>,
    raw_targets: Vec<Option<NativeTierTarget>>,
) {
    debug_assert_eq!(design.tiers.len(), raw_ids.len());
    debug_assert_eq!(raw_ids.len(), raw_targets.len());

    reserve_ids_past(design, raw_ids.iter().filter_map(|id| *id));

    let mut seen = BTreeSet::new();
    let ids: Vec<TierId> = raw_ids
        .into_iter()
        .map(|maybe_id| {
            maybe_id
                .filter(|id| *id <= MAX_RESTORED_TIER_ID && seen.insert(*id))
                .map_or_else(|| design.allocate_tier_id(), TierId)
        })
        .collect();
    design.tier_targets = raw_targets
        .into_iter()
        .zip(&ids)
        // A target kind this build does not know was refused by
        // `tier_from_table_with_full_geometry` before the ids are applied.
        .filter_map(|(maybe_target, &id)| {
            maybe_target
                .and_then(tier_target_from_native)
                .map(|target| (id, target))
        })
        .collect();
    design.tier_ids = ids;
}

/// [`raw_tier_ids_from_native`]'s counterpart for [`TierTable::frosted`] and
/// [`TierTable::frosted_facets`]: per tier, whether it is frosted as a whole and which facets
/// are frosted one by one.
pub(in crate::native) fn raw_tier_frosting_from_native(
    native_tiers: &[TierTable],
) -> Vec<(bool, Vec<f64>)> {
    native_tiers
        .iter()
        .map(|t| (t.frosted, t.frosted_facets.clone()))
        .collect()
}

/// Restores `design.tier_frosting` from `raw` (captured via [`raw_tier_frosting_from_native`]
/// before the `tiers` array was consumed), keyed by each tier's id. A tier the file does not
/// mark is polished, and a non-finite facet position is dropped. Must run after
/// [`apply_tier_ids_and_targets`].
pub(in crate::native) fn apply_tier_frosting(design: &mut Design, raw: &[(bool, Vec<f64>)]) {
    design.tier_frosting.clear();
    for ((frosted, facets), &id) in raw.iter().zip(&design.tier_ids) {
        let frosting = if *frosted {
            Some(TierFrosting::Tier)
        } else {
            TierFrosting::of_facets(facets.iter().copied())
        };
        if let Some(frosting) = frosting {
            design.tier_frosting.insert(id, frosting);
        }
    }
}

/// [`raw_tier_ids_from_native`]'s counterpart for [`TierTable::meet_pick`]: per tier, the
/// saved facets of its picked corner (empty when it has none).
pub(in crate::native) fn raw_tier_meet_picks_from_native(
    native_tiers: &[TierTable],
) -> Vec<Vec<MeetPickFacetTable>> {
    native_tiers.iter().map(|t| t.meet_pick.clone()).collect()
}

/// Restores `design.tier_meet_picks` from `raw` (captured via
/// [`raw_tier_meet_picks_from_native`] before the `tiers` array was consumed), keyed by each
/// tier's id. A pick that does not hold exactly three facets, names a tier id the file does not
/// hold, or has a non-finite position loads as no pick; each such pick adds one sentence to the
/// returned notes. Must run after [`apply_tier_ids_and_targets`].
pub(in crate::native) fn apply_tier_meet_picks(
    design: &mut Design,
    raw: &[Vec<MeetPickFacetTable>],
) -> Vec<String> {
    design.tier_meet_picks.clear();
    let known: BTreeSet<u64> = design.tier_ids.iter().map(|id| id.0).collect();
    let mut notes = Vec::new();
    for (index, (saved, &id)) in raw.iter().zip(&design.tier_ids).enumerate() {
        if saved.is_empty() {
            continue;
        }
        let reason = if saved.len() != 3 {
            Some("it does not name exactly three facets")
        } else if saved.iter().any(|facet| !known.contains(&facet.tier)) {
            Some("it names a tier the file does not hold")
        } else if saved.iter().any(|facet| !facet.at.is_finite()) {
            Some("a facet position is not a number")
        } else {
            None
        };
        if let Some(reason) = reason {
            let name = design.tiers.get(index).map_or("", |t| t.name.as_str());
            notes.push(format!(
                "Tier {name}: the saved meet pick was dropped because {reason}."
            ));
            continue;
        }
        let facet = |i: usize| PickedFacet {
            tier: TierId(saved[i].tier),
            index: saved[i].at,
        };
        design.tier_meet_picks.insert(
            id,
            TierMeetPick {
                facets: [facet(0), facet(1), facet(2)],
            },
        );
    }
    notes
}

/// [`raw_tier_ids_from_native`]'s counterpart for [`TierTable::angle_relation`].
pub(in crate::native) fn raw_tier_relations_from_native(
    native_tiers: &[TierTable],
) -> Vec<Option<String>> {
    native_tiers
        .iter()
        .map(|t| t.angle_relation.clone())
        .collect()
}

/// Restores `design.tier_relations` from `raw` (captured via [`raw_tier_relations_from_native`]
/// before the `tiers` array was consumed). Then every driven tier's angle follows its relation,
/// so a stored angle that drifted from its relation, through a hand edit, opens consistent.
///
/// Must run after [`apply_tier_ids_and_targets`]: a relation names tiers by id.
///
/// # Errors
///
/// The position of the tier whose relation is unusable and why: text that is not
/// canonical, a tier that is gone, a loop, or a result that is not an angle. The position
/// is that of the tier the error is about, not of the first tier that has a relation. The
/// design is left without relations in that case.
pub(in crate::native) fn apply_tier_relations(
    design: &mut Design,
    raw: &[Option<String>],
) -> Result<(), (usize, RelationError)> {
    design.tier_relations.clear();
    let mut first_driven = None;
    for (index, text) in raw.iter().enumerate() {
        let (Some(text), Some(&id)) = (text, design.tier_ids.get(index)) else {
            continue;
        };
        match TierRelation::parse_canonical(text) {
            Ok(relation) => {
                design.tier_relations.insert(id, relation);
                first_driven.get_or_insert(index);
            }
            Err(error) => {
                design.tier_relations.clear();
                return Err((index, error));
            }
        }
    }
    let Some(first) = first_driven else {
        return Ok(());
    };
    match design.evaluate_relations() {
        Ok(updates) => {
            for (position, angle) in updates {
                design.tiers[position].angle_deg = angle;
            }
            Ok(())
        }
        Err(error) => {
            // Find the tier before the relations are cleared: it is found by its label
            // among the driven tiers.
            let position = failing_tier_position(design, &error, first);
            design.tier_relations.clear();
            Err((position, error))
        }
    }
}

/// The position of the driven tier an evaluation `error` is about, or `fallback` when the
/// error names no tier that can be found.
///
/// The error names tiers by label (it is written for the cutter), so the first driven tier
/// with that label is taken; for a loop, the first tier named in it.
fn failing_tier_position(design: &Design, error: &RelationError, fallback: usize) -> usize {
    let label = match error {
        RelationError::MissingTier { tier }
        | RelationError::OutOfRange { tier, .. }
        | RelationError::HorizontalTier { tier }
        | RelationError::GirdleTier { tier }
        | RelationError::DivisionByZero { tier }
        | RelationError::NotFinite { tier } => tier.as_str(),
        RelationError::Cycle(names) => match names.first() {
            Some(name) => name.as_str(),
            None => return fallback,
        },
        RelationError::NoSuchTier { index } => return *index,
        RelationError::Parse(_) => return fallback,
    };
    (0..design.tiers.len())
        .find(|&position| {
            design
                .tier_ids
                .get(position)
                .is_some_and(|id| design.tier_relations.contains_key(id))
                && design.relation_label(position) == label
        })
        .unwrap_or(fallback)
}

/// Installs concave tiers read from a file onto `design`. Each record is converted and the
/// set is validated against the design's gear and flat tier names. Each tier keeps its
/// stable id, since the cutting-mode marks of a concave step hang on it.
///
/// Ids follow the rule of [`apply_tier_ids_and_targets`]: a recorded id is kept unless an
/// earlier holder has it, and a missing id gets a fresh one. Both lists draw from one
/// counter, so [`Design::next_tier_id`] is bumped past the highest restored id first.
///
/// The tiers are installed only when all of them pass, so a design is never half-loaded.
/// An empty `tables` is a no-op.
///
/// # Errors
///
/// The position of the first unusable tier and why.
pub(in crate::native) fn restore_concave_tiers(
    design: &mut Design,
    tables: Vec<ConcaveTierTable>,
) -> Result<(), (usize, ConcaveTierLoadError)> {
    if tables.is_empty() {
        return Ok(());
    }
    let raw_ids: Vec<Option<u64>> = tables.iter().map(|table| table.concave_tier_id).collect();
    design.concave_tiers = tables
        .into_iter()
        .enumerate()
        .map(|(index, table)| concave_tier_from_table(table).map_err(|error| (index, error)))
        .collect::<Result<_, _>>()?;
    if let Err((index, error)) = design.validate_concave_tiers() {
        design.concave_tiers.clear();
        return Err((index, ConcaveTierLoadError::Invalid(error)));
    }
    reserve_ids_past(design, raw_ids.iter().filter_map(|id| *id));
    let mut taken: BTreeSet<u64> = design.tier_ids.iter().map(|id| id.value()).collect();
    let ids: Vec<TierId> = raw_ids
        .into_iter()
        .map(|maybe_id| {
            maybe_id
                .filter(|id| *id <= MAX_RESTORED_TIER_ID && taken.insert(*id))
                .map_or_else(|| design.allocate_tier_id(), TierId)
        })
        .collect();
    design.concave_tier_ids = ids;
    Ok(())
}

/// Why [`tier_from_table_with_full_geometry`] refused a tier table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::native) enum TierTableFault {
    /// `angle_deg` or `indices` is missing, the two fields a design file's tier list is the
    /// SOLE source for.
    MissingGeometry,
    /// The named field holds a kind a newer build wrote that this build does not know.
    UnknownKind(&'static str),
}

/// `converted` (what a `*_from_native` converter returned), or the fault that names `field` when
/// the converter knew no such kind (`None`). Pulled out of
/// [`tier_from_table_with_full_geometry`] so the refusal can be tested without a kind this
/// build does not know, which cannot be built outside the format crate.
fn known_kind<T>(converted: Option<T>, field: &'static str) -> Result<T, TierTableFault> {
    converted.ok_or(TierTableFault::UnknownKind(field))
}

/// The one-tier body of [`crate::native::design_from_file`]: the tier, or why `saved` cannot
/// be turned into one (see [`TierTableFault`]). A constraint or target of a kind this build
/// does not know is refused, not replaced: the file is the only copy of what the cutter
/// authored.
pub(in crate::native) fn tier_from_table_with_full_geometry(
    saved: TierTable,
) -> Result<ConstraintTier, TierTableFault> {
    let (Some(angle_deg), Some(indices)) = (saved.angle_deg, saved.indices) else {
        return Err(TierTableFault::MissingGeometry);
    };
    if let Some(target) = saved.target {
        known_kind(tier_target_from_native(target), "tiers.target")?;
    }
    let constraint = known_kind(
        meet_constraint_from_native(saved.constraint),
        "tiers.constraint",
    )?;
    let imported_meet = match saved.imported_meet {
        None => None,
        Some(imported) => Some(known_kind(
            meet_constraint_from_native(imported),
            "tiers.imported_meet",
        )?),
    };
    Ok(ConstraintTier {
        angle_deg,
        name: saved.name,
        indices,
        constraint,
        imported_meet,
        original_notes: saved.original_notes,
        detached: saved.detached,
    })
}

#[cfg(test)]
mod tests {
    use super::{TierTableFault, known_kind};

    /// A converter that knew no such kind (`None`) becomes the fault naming the field, for
    /// each of the three fields a tier table can hold an unknown kind in.
    #[test]
    fn a_kind_the_converter_does_not_know_names_its_field() {
        for field in ["tiers.constraint", "tiers.target", "tiers.imported_meet"] {
            assert_eq!(
                known_kind::<u8>(None, field),
                Err(TierTableFault::UnknownKind(field))
            );
        }
        assert_eq!(known_kind(Some(7u8), "tiers.target"), Ok(7));
    }
}
