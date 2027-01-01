//! [`Design::apply_edit`]: turning one [`Edit`] into its own inverse while
//! mutating `self` in place -- the one primitive [`super::History`] is built
//! on.
//!
//! An edit is first checked ([`Design::check_edit`], `check.rs`) and only then applied, so the
//! apply half of each variant cannot fail and a refused edit comes back whole ([`Rejected`]).

use super::{
    check::{Mode, Rejected},
    edit_type::{Edit, EditError, RemapRounding},
};
use crate::{
    design::{ConstraintTier, Design, TierId},
    orbit::{SAME_POSITION_EPSILON, ring_distance},
};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// The factor an index-wheel position is scaled by when moving from `from_gear`
/// teeth to `to_gear` teeth.
///
/// Both tooth counts are taken by magnitude: a negative `g` in an `.asc` header marks a
/// reversed wheel, and a signed ratio would turn every index negative. A `from_gear` of
/// zero gives the ratio `1.0`, rather than dividing by zero.
#[must_use]
pub fn remap_ratio(from_gear: i32, to_gear: i32) -> f64 {
    let from_abs = f64::from(from_gear.unsigned_abs());
    if from_abs == 0.0 {
        1.0
    } else {
        f64::from(to_gear.unsigned_abs()) / from_abs
    }
}

/// Converts one index-wheel position from `from_gear` teeth to `to_gear` teeth,
/// rounding per `rounding` -- see [`Edit::RemapIndices`]'s own doc comment.
pub(super) fn remap_index(
    index: f64,
    from_gear: i32,
    to_gear: i32,
    rounding: RemapRounding,
) -> f64 {
    let scaled = index * remap_ratio(from_gear, to_gear);
    match rounding {
        RemapRounding::Nearest => scaled.round(),
        RemapRounding::Floor => scaled.floor(),
        RemapRounding::Ceil => scaled.ceil(),
    }
}

/// `positions` without the entries that repeat an earlier one on a ring of `teeth` teeth
/// (position `0` and position `teeth` are the same tooth). The first of each group stays, in its
/// place and with its value.
fn merge_ring_positions(positions: Vec<f64>, teeth: f64) -> Vec<f64> {
    let mut kept: Vec<f64> = Vec::with_capacity(positions.len());
    for position in positions {
        if !kept
            .iter()
            .any(|&earlier| ring_distance(earlier, position, teeth) < SAME_POSITION_EPSILON)
        {
            kept.push(position);
        }
    }
    kept
}

/// `true` when two entries of `positions` are the same position on a ring of `teeth` teeth.
pub(super) fn has_repeated_ring_position(positions: &[f64], teeth: f64) -> bool {
    teeth > 0.0
        && positions.iter().enumerate().any(|(i, &a)| {
            positions[..i]
                .iter()
                .any(|&b| ring_distance(a, b, teeth) < SAME_POSITION_EPSILON)
        })
}

/// Whether a remap between two different wheels can land two positions of one tier on the same
/// tooth, so that they become one position.
const fn remap_merges(from_gear: i32, to_gear: i32) -> bool {
    from_gear != 0 && from_gear.unsigned_abs() != to_gear.unsigned_abs()
}

impl Design {
    /// Applies `edit` to `self` and returns the [`Edit`] that undoes exactly
    /// what was just done -- e.g. applying `AddTier` returns `RemoveTier` at
    /// the same index, and vice versa. Used directly by
    /// [`super::History::apply`]; also usable standalone by a caller that
    /// wants edit/undo without a [`super::History`] stack (e.g. a scripted
    /// test).
    ///
    /// Every rule of the edit applies; [`super::History::undo`] and [`super::History::redo`]
    /// replay an inverse through a path of their own, because an inverse puts back a state the
    /// design held and must not be refused for a rule that state never had to pass.
    ///
    /// # Errors
    ///
    /// Returns [`EditError`] (without modifying `self`) when `edit` names a
    /// tier index the current schedule doesn't have, or a number the design cannot hold:
    /// [`Edit::SetPreform`] refuses a preform whose sizes are not usable
    /// ([`crate::PreformSpec::sizes_usable`]) and [`Edit::SetTierTarget`] a target that is not
    /// usable ([`crate::design::TierTarget::is_usable`]). A [`Edit::SetSchedule`] or an
    /// [`Edit::ReplaceSchedule`] that shrinks the index gear below a concave tier's
    /// index is refused the same way (naming that concave tier), as is a [`Edit::Batch`]
    /// that ends on such a state: the remap ([`Edit::RemapIndices`]) that brings the
    /// concave indices onto the smaller wheel must come first or be in the same batch.
    /// Growing the gear never fails on this account.
    pub fn apply_edit(&mut self, edit: Edit) -> Result<Edit, EditError> {
        self.apply_edit_in(edit, Mode::Forward)
            .map_err(|rejected| rejected.error)
    }

    /// [`Self::apply_edit`] in `mode`, handing the edit back with the error when it is refused.
    ///
    /// # Errors
    ///
    /// [`Rejected`] holding the refusal and `edit` itself, with `self` untouched.
    pub(super) fn apply_edit_in(&mut self, edit: Edit, mode: Mode) -> Result<Edit, Rejected> {
        if mode.checks_values() {
            let new_gear = match &edit {
                Edit::SetSchedule { gear_teeth, .. } => Some(*gear_teeth),
                Edit::ReplaceSchedule(state) => Some(state.meta.gear_teeth),
                _ => None,
            };
            if let Some(gear_teeth) = new_gear
                && let Err(error) = self.check_concave_indices_fit(self.meta.gear_teeth, gear_teeth)
            {
                return Err(Rejected::new(error, edit));
            }
        }
        self.apply_checked(edit, mode)
    }

    /// Checks `edit` ([`Self::check_edit`]) and applies it. The schedule's concave-fit rule is
    /// not part of this: a batch runs it once on its final state instead of on each of its
    /// edits (an inverse batch undoes the remap after the gear, and the order within a batch is
    /// the caller's).
    fn apply_checked(&mut self, edit: Edit, mode: Mode) -> Result<Edit, Rejected> {
        if let Err(error) = self.check_edit(&edit, mode) {
            return Err(Rejected::new(error, edit));
        }
        let inverse = match edit {
            Edit::AddTier { index, tier } => self.apply_add_tier(index, tier, None),
            Edit::InsertTier { index, tier, id } => self.apply_add_tier(index, tier, Some(id)),
            Edit::RemoveTier { index } => self.apply_remove_tier(index),
            Edit::MoveTier { from, to } => self.apply_move_tier(from, to),
            Edit::ModifyTier { index, tier } => self.apply_modify_tier(index, tier),
            Edit::SetConstraint { index, constraint } => {
                self.apply_set_constraint(index, constraint)
            }
            Edit::SetIndices {
                index,
                indices,
                detached,
            } => self.apply_set_indices(index, indices, detached),
            Edit::SetPreform { preform } => self.apply_set_preform(preform),
            Edit::SetPreformYOffset { y_offset } => self.apply_set_preform_y_offset(y_offset),
            Edit::SetGirdleDiameterMm { girdle_diameter_mm } => {
                self.apply_set_girdle_diameter_mm(girdle_diameter_mm)
            }
            Edit::SetMaterial { material } => self.apply_set_material(material),
            Edit::SetRenderEffects { effects } => self.apply_set_render_effects(effects, mode),
            Edit::SetCrystalAxisPlan { plan } => self.apply_set_crystal_axis_plan(plan, mode),
            Edit::SetRiRangeChoice { choice } => self.apply_set_ri_range_choice(choice),
            Edit::SetDesignText { headers, footnotes } => {
                self.apply_set_design_text(headers, footnotes)
            }
            Edit::SetGearIndexOffset { teeth } => self.apply_set_gear_index_offset(teeth),
            Edit::SetSchedule {
                gear_teeth,
                symmetry_order,
                mirror,
            } => self.apply_set_schedule(gear_teeth, symmetry_order, mirror),
            Edit::RemapIndices {
                from_gear,
                to_gear,
                rounding,
            } => self.apply_remap_indices(from_gear, to_gear, rounding),
            Edit::RestoreIndices { tiers } => self.apply_restore_indices(tiers),
            Edit::RetargetAngles { changes } => self.apply_retarget_angles(changes),
            Edit::SetCheaterOffset { index, offset_deg } => {
                self.apply_set_cheater_offset(index, offset_deg)
            }
            Edit::SetTierNote { index, note } => self.apply_set_tier_note(index, note),
            Edit::SetTierTarget { index, target } => self.apply_set_tier_target(index, target),
            Edit::SetTierRelation { index, relation } => {
                self.apply_set_tier_relation(index, relation)
            }
            Edit::SetTierFrosting { index, frosting } => {
                self.apply_set_tier_frosting(index, frosting, mode)
            }
            Edit::SetTierSurface { index, surface } => {
                self.apply_set_tier_surface(index, surface, mode)
            }
            Edit::SetTierMeetPick { index, pick } => self.apply_set_tier_meet_pick(index, pick),
            Edit::RestoreTierId { index, id } => self.apply_restore_tier_id(index, id),
            Edit::AddConcaveTier { index, tier } => self.apply_add_concave_tier(index, tier, None),
            Edit::InsertConcaveTier { index, tier, id } => {
                self.apply_add_concave_tier(index, tier, Some(id))
            }
            Edit::RemoveConcaveTier { index } => self.apply_remove_concave_tier(index),
            Edit::ModifyConcaveTier { index, tier } => self.apply_modify_concave_tier(index, tier),
            Edit::MoveConcaveTier { from, to } => self.apply_move_concave_tier(from, to),
            Edit::RestoreConcaveTierId { index, id } => {
                self.apply_restore_concave_tier_id(index, id)
            }
            Edit::RestoreConcaveIndices { tiers } => self.apply_restore_concave_indices(tiers),
            Edit::Batch(edits) => return self.apply_batch(edits, mode),
            Edit::ReplaceSchedule(state) => self.apply_replace_schedule(*state),
        };
        Ok(inverse)
    }

    /// Gives every tier that has no [`crate::design::TierId`] yet a fresh one, so
    /// [`Design::tier_ids`] is exactly as long as [`Design::tiers`].
    ///
    /// A caller that seeds `tiers` directly leaves `tier_ids` short, and then
    /// [`Edit::SetTierTarget`] (which finds its tier by id) fails. Existing ids are
    /// never changed or reordered, and `tier_ids` is never shortened, so this changes
    /// nothing on a consistent design.
    pub fn ensure_tier_ids(&mut self) {
        while self.tier_ids.len() < self.tiers.len() {
            let id = self.allocate_tier_id();
            self.tier_ids.push(id);
        }
    }

    /// Brings [`Design::tier_ids`] to the length of [`Design::tiers`].
    ///
    /// Ids are added (see [`Self::ensure_tier_ids`]), or the list is truncated if `tiers` is
    /// shorter (defensive only). Callers that push onto `tiers` directly leave `tier_ids`
    /// behind. The edits that index `tier_ids` by position call this after their check, never
    /// before: healing is a mutation, and a rejected edit must leave `self` unchanged.
    pub(super) fn sync_tier_ids(&mut self) {
        match self.tier_ids.len().cmp(&self.tiers.len()) {
            std::cmp::Ordering::Less => self.ensure_tier_ids(),
            std::cmp::Ordering::Greater => self.tier_ids.truncate(self.tiers.len()),
            std::cmp::Ordering::Equal => {}
        }
    }

    /// Makes sure no id the design hands out later equals `id`, which an edit has just put back
    /// into the design.
    pub(super) fn keep_counter_above(&mut self, id: TierId) {
        self.next_tier_id = self.next_tier_id.max(id.0.saturating_add(1));
    }

    /// The [`crate::design::TierId`] of the tier at `index`, for an edit that keys its change by
    /// id ([`Edit::SetTierTarget`], [`Edit::SetTierRelation`], [`Edit::SetTierFrosting`],
    /// [`Edit::SetTierSurface`] and [`Edit::SetTierMeetPick`]).
    ///
    /// `index` has passed [`Self::check_edit`]. This brings [`Design::tier_ids`] to the length
    /// of [`Design::tiers`] first (see [`Self::sync_tier_ids`]), so the id exists.
    pub(super) fn tier_id_for_edit(&mut self, index: usize) -> TierId {
        self.sync_tier_ids();
        self.tier_ids[index]
    }

    /// [`Edit::AddTier`]'s and [`Edit::InsertTier`]'s apply/inverse half: inserts the tier with
    /// `id`, or with a fresh [`crate::design::TierId`] when there is none, and shifts the
    /// position-keyed maps; the inverse is [`Edit::RemoveTier`].
    fn apply_add_tier(&mut self, index: usize, tier: ConstraintTier, id: Option<TierId>) -> Edit {
        // Self-heals `tier_ids` -- see `Self::sync_tier_ids`'s own doc comment.
        self.sync_tier_ids();
        self.tiers.insert(index, tier);
        let id = match id {
            Some(id) => {
                self.keep_counter_above(id);
                id
            }
            None => self.allocate_tier_id(),
        };
        self.tier_ids.insert(index, id);
        self.shift_cheater_offsets_for_insert(index);
        self.shift_tier_notes_for_insert(index);
        Edit::RemoveTier { index }
    }

    /// [`Edit::ModifyTier`]'s apply/inverse half: replaces the tier and returns the previous
    /// one. A frosted or finished facet the new indices no longer name goes with them; the steps
    /// that bring it back follow the restored tier in the inverse.
    fn apply_modify_tier(&mut self, index: usize, tier: ConstraintTier) -> Edit {
        let pruned = self.prune_stale_facet_positions(index, &tier.indices);
        let previous = std::mem::replace(&mut self.tiers[index], tier);
        let undo = Edit::ModifyTier {
            index,
            tier: previous,
        };
        if pruned.is_empty() {
            undo
        } else {
            let mut steps = vec![undo];
            steps.extend(pruned);
            Edit::Batch(steps)
        }
    }

    /// [`Edit::SetConstraint`]'s apply/inverse half: replaces the tier's constraint alone and
    /// returns the previous one.
    fn apply_set_constraint(&mut self, index: usize, constraint: MeetConstraint) -> Edit {
        let previous = std::mem::replace(&mut self.tiers[index].constraint, constraint);
        Edit::SetConstraint {
            index,
            constraint: previous,
        }
    }

    /// [`Edit::SetIndices`]'s apply/inverse half: replaces the tier's index positions and its
    /// detached set together and returns the previous ones.
    fn apply_set_indices(&mut self, index: usize, indices: Vec<f64>, detached: Vec<f64>) -> Edit {
        let slot = &mut self.tiers[index];
        let previous_indices = std::mem::replace(&mut slot.indices, indices);
        let previous_detached = std::mem::replace(&mut slot.detached, detached);
        Edit::SetIndices {
            index,
            indices: previous_indices,
            detached: previous_detached,
        }
    }

    /// [`Edit::RestoreTierId`]'s apply/inverse half: writes the id of the tier at `index` and
    /// returns the one it replaced. See that variant's own doc comment -- never constructed by
    /// a caller directly.
    fn apply_restore_tier_id(&mut self, index: usize, id: TierId) -> Edit {
        self.keep_counter_above(id);
        let previous = std::mem::replace(&mut self.tier_ids[index], id);
        Edit::RestoreTierId {
            index,
            id: previous,
        }
    }

    /// [`Edit::RemoveTier`]'s apply/inverse half.
    ///
    /// Takes the tier and its per-tier state out of the design. The inverse is always an
    /// [`Edit::Batch`] that starts with [`Edit::InsertTier`], which puts the tier back under its
    /// own [`crate::design::TierId`] (a plain `AddTier` would allocate a fresh one), followed by
    /// the steps that restore the tier's per-tier state.
    fn apply_remove_tier(&mut self, index: usize) -> Edit {
        // See `Self::apply_add_tier`'s matching comment: self-heals against a caller that
        // mutated `self.tiers` directly.
        self.sync_tier_ids();
        let removed = self.tiers.remove(index);
        let removed_id = self.tier_ids.remove(index);
        let removed_target = self.tier_targets.remove(&removed_id);
        // A tier that is driven by a relation takes the relation with it; undo puts
        // it back. Relations of OTHER tiers that read the removed one are left
        // alone here (they would dangle): an editor session clears them in the same
        // undo step, see `pleochroma_editor::session`.
        let removed_relation = self.tier_relations.remove(&removed_id);
        let removed_frosting = self.tier_frosting.remove(&removed_id);
        let removed_surface = self.take_tier_surface_step(removed_id, index);
        // Its own picked corner goes with it. Picks of other tiers that name this one are left
        // alone: they read as lost until undo brings the tier (and its id) back.
        let removed_meet_pick = self.take_tier_meet_pick_step(removed_id, index);
        let removed_offset = self.shift_cheater_offsets_for_remove(index);
        let removed_note = self.shift_tier_notes_for_remove(index);
        let mut steps = vec![Edit::InsertTier {
            index,
            tier: removed,
            id: removed_id,
        }];
        // Restore the removed tier's own cheater offset/note/target (if any) as further steps:
        // `InsertTier` only reindexes every OTHER positional entry (see
        // `Self::shift_cheater_offsets_for_insert`/`Self::shift_tier_notes_for_insert`), so the
        // specific values have to be set back explicitly, resolved against the id now at
        // `index`, to reproduce exact pre-removal state on undo.
        if let Some(offset_deg) = removed_offset {
            steps.push(Edit::SetCheaterOffset {
                index,
                offset_deg: Some(offset_deg),
            });
        }
        if let Some(note) = removed_note {
            steps.push(Edit::SetTierNote {
                index,
                note: Some(note),
            });
        }
        if let Some(target) = removed_target {
            steps.push(Edit::SetTierTarget {
                index,
                target: Some(target),
            });
        }
        if let Some(relation) = removed_relation {
            steps.push(Edit::SetTierRelation {
                index,
                relation: Some(relation),
            });
        }
        if let Some(frosting) = removed_frosting {
            steps.push(Edit::SetTierFrosting {
                index,
                frosting: Some(frosting),
            });
        }
        steps.extend(removed_surface);
        steps.extend(removed_meet_pick);
        Edit::Batch(steps)
    }

    /// [`Edit::Batch`]'s own apply/inverse half. Applies the WHOLE batch to a scratch clone of
    /// `self` -- never `self` itself -- before writing anything back, so a sub-edit that fails
    /// partway through (an out-of-range tier index) leaves `self` completely untouched,
    /// matching every other variant's "without modifying `self`" error contract. The inverse is
    /// each sub-edit's own real inverse (as [`Design::apply_edit`] computed it against the trial
    /// clone, so it undoes exactly what was actually done, not what the caller asked for),
    /// collected in REVERSE order -- undoing a batch unwinds it back to front, the standard
    /// rule. A nested batch is opened up and its edits apply in place, so its inverse is spliced
    /// into the same list instead of nesting one level deeper on every replay.
    fn apply_batch(&mut self, edits: Vec<Edit>, mode: Mode) -> Result<Edit, Rejected> {
        // The batch is handed back whole when a sub-edit is refused. The design is cloned
        // below anyway, which costs far more than this copy of the edits.
        let backup = edits.clone();
        let mut trial = self.clone();
        // One group per applied edit: its inverse, spliced in when that is itself a batch.
        let mut groups: Vec<Vec<Edit>> = Vec::with_capacity(backup.len());
        if let Err(error) = trial.apply_batch_steps(edits, mode, &mut groups) {
            return Err(Rejected::new(error, Edit::Batch(backup)));
        }
        // The schedule's concave check runs once, on where the batch ends: a batch that
        // shrinks the gear must also have brought the concave indices onto the smaller
        // wheel, in whatever order its edits are written.
        if mode.checks_values()
            && let Err(error) =
                trial.check_concave_indices_fit(self.meta.gear_teeth, trial.meta.gear_teeth)
        {
            return Err(Rejected::new(error, Edit::Batch(backup)));
        }
        *self = trial;
        groups.reverse();
        Ok(Edit::Batch(groups.into_iter().flatten().collect()))
    }

    /// Applies `edits` in order to `self`, pushing each one's inverse onto `groups`. Nested
    /// batches are opened up.
    fn apply_batch_steps(
        &mut self,
        edits: Vec<Edit>,
        mode: Mode,
        groups: &mut Vec<Vec<Edit>>,
    ) -> Result<(), EditError> {
        for edit in edits {
            if let Edit::Batch(inner) = edit {
                self.apply_batch_steps(inner, mode, groups)?;
                continue;
            }
            match self.apply_checked(edit, mode) {
                Ok(Edit::Batch(inverse)) => groups.push(inverse),
                Ok(single) => groups.push(vec![single]),
                Err(rejected) => return Err(rejected.error),
            }
        }
        Ok(())
    }

    /// [`Edit::MoveTier`]'s own apply/inverse half. `to == tier_count` is rejected
    /// exactly like `RemoveTier`'s own out-of-range check: `to` names a position in
    /// the CURRENT (pre-move) list, and `tier_count - 1` is already the last valid
    /// one -- see the variant's own doc comment. Moving a tier to its own current
    /// position (`from == to`) is accepted as a no-op rather than special-cased: a
    /// plain remove-then-insert already reproduces the original list unchanged in
    /// that case.
    fn apply_move_tier(&mut self, from: usize, to: usize) -> Edit {
        // See `Self::apply_add_tier`'s matching comment.
        self.sync_tier_ids();
        let tier = self.tiers.remove(from);
        self.tiers.insert(to, tier);
        let id = self.tier_ids.remove(from);
        self.tier_ids.insert(to, id);
        self.shift_cheater_offsets_for_move(from, to);
        self.shift_tier_notes_for_move(from, to);
        Edit::MoveTier { from: to, to: from }
    }

    /// The concave tiers' indices after a remap from `from_gear` to `to_gear` teeth: each one
    /// remapped, wrapped onto the new wheel (a rounded index can land on `to_gear` itself, which
    /// is position 0), and merged when two land on one tooth.
    pub(super) fn remapped_concave_indices(
        &self,
        from_gear: i32,
        to_gear: i32,
        rounding: RemapRounding,
    ) -> Vec<Vec<f64>> {
        let to_teeth = f64::from(to_gear.unsigned_abs());
        let merges = remap_merges(from_gear, to_gear);
        self.concave_tiers
            .iter()
            .map(|tier| {
                let wrapped: Vec<f64> = tier
                    .indices
                    .iter()
                    .map(|&idx| remap_index(idx, from_gear, to_gear, rounding).rem_euclid(to_teeth))
                    .collect();
                if merges {
                    merge_ring_positions(wrapped, to_teeth)
                } else {
                    wrapped
                }
            })
            .collect()
    }

    /// [`Edit::RemapIndices`]'s own apply half -- see that variant's own doc
    /// comment for why the inverse is [`Edit::RestoreIndices`] (a verbatim
    /// snapshot) rather than a reverse remap. Concave tiers' indices are remapped
    /// too ([`Self::remapped_concave_indices`]); [`Self::check_edit`] has validated them on the
    /// new gear before anything is written.
    fn apply_remap_indices(
        &mut self,
        from_gear: i32,
        to_gear: i32,
        rounding: RemapRounding,
    ) -> Edit {
        let to_teeth = f64::from(to_gear.unsigned_abs());
        // A remap that changes the wheel can land two positions of one tier on the same
        // tooth; they become one position. The inverse restores the originals verbatim.
        let merges = remap_merges(from_gear, to_gear);
        let remap_list = |list: &[f64]| -> Vec<f64> {
            let moved: Vec<f64> = list
                .iter()
                .map(|&idx| remap_index(idx, from_gear, to_gear, rounding))
                .collect();
            if merges {
                merge_ring_positions(moved, to_teeth)
            } else {
                moved
            }
        };
        let concave_remapped = self.remapped_concave_indices(from_gear, to_gear, rounding);
        let tiers = self
            .tiers
            .iter()
            .enumerate()
            .map(|(index, tier)| (index, tier.indices.clone(), tier.detached.clone()))
            .collect();
        for tier in &mut self.tiers {
            tier.indices = remap_list(&tier.indices);
            tier.detached = remap_list(&tier.detached);
        }
        let flat_inverse = Edit::RestoreIndices { tiers };
        // Facet-by-facet frosting names its facets by index-wheel position, so it
        // moves with the tiers' own indices. Empty for every design without it.
        let mut facet_inverse = self.remap_frosted_facets(from_gear, to_gear, rounding);
        // Picked corners name their facets by index-wheel position too, so they move the same
        // way; empty for every design without a pick.
        facet_inverse.extend(self.remap_meet_picks(from_gear, to_gear, rounding));
        // The gear index offset is counted in teeth of the old wheel, so it scales with the
        // wheel and every facet keeps its azimuth. A zero offset needs no step.
        let ratio = remap_ratio(from_gear, to_gear);
        let previous_offset = self.meta.gear_index_offset;
        if previous_offset != 0.0 && previous_offset.is_finite() && merges {
            self.meta.gear_index_offset = previous_offset * ratio;
            facet_inverse.push(Edit::SetGearIndexOffset {
                teeth: previous_offset,
            });
        }
        // A gear change must carry concave placements along too, or they keep their old
        // tooth numbers. A design with neither concave tiers nor facets named by position gets the
        // plain `RestoreIndices` inverse.
        if self.concave_tiers.is_empty() {
            if facet_inverse.is_empty() {
                return flat_inverse;
            }
            let mut steps = vec![flat_inverse];
            steps.extend(facet_inverse);
            return Edit::Batch(steps);
        }
        let snapshot = self
            .concave_tiers
            .iter()
            .enumerate()
            .map(|(index, tier)| (index, tier.indices.clone()))
            .collect();
        for (tier, indices) in self.concave_tiers.iter_mut().zip(concave_remapped) {
            tier.indices = indices;
        }
        // The two halves touch disjoint lists, so their order is immaterial.
        let mut steps = vec![
            flat_inverse,
            Edit::RestoreConcaveIndices { tiers: snapshot },
        ];
        steps.extend(facet_inverse);
        Edit::Batch(steps)
    }

    /// [`Edit::RestoreIndices`]'s own apply/inverse half. Every named index has been checked
    /// BEFORE anything is mutated, matching [`Self::apply_edit`]'s own contract ("without
    /// modifying `self`" on error) for every other index-bearing variant.
    fn apply_restore_indices(&mut self, tiers: Vec<(usize, Vec<f64>, Vec<f64>)>) -> Edit {
        let mut previous = Vec::with_capacity(tiers.len());
        for (index, indices, detached) in tiers {
            let slot = &mut self.tiers[index];
            let previous_indices = std::mem::replace(&mut slot.indices, indices);
            let previous_detached = std::mem::replace(&mut slot.detached, detached);
            previous.push((index, previous_indices, previous_detached));
        }
        // A tier named twice must undo in reverse order, as with `Edit::Batch`; replaying
        // `previous` forward would otherwise re-derive a wrong intermediate value.
        previous.reverse();
        Edit::RestoreIndices { tiers: previous }
    }

    /// [`Edit::RetargetAngles`]'s own apply/inverse half. See that variant's own
    /// doc comment for why the inverse is built from each tier's ACTUAL previous
    /// `angle_deg`, not the caller-supplied `old_deg`.
    fn apply_retarget_angles(&mut self, changes: Vec<(usize, f64, f64)>) -> Edit {
        let mut inverse = Vec::with_capacity(changes.len());
        for (index, _old_deg, new_deg) in changes {
            let slot = &mut self.tiers[index];
            let actual_previous = std::mem::replace(&mut slot.angle_deg, new_deg);
            inverse.push((index, new_deg, actual_previous));
        }
        // Undo in reverse for a tier named twice, as in `apply_restore_indices`.
        inverse.reverse();
        Edit::RetargetAngles { changes: inverse }
    }
}

#[cfg(test)]
mod ring_position_tests {
    use super::{has_repeated_ring_position, merge_ring_positions};

    /// The edit apply step decides "the same position" with the shared
    /// `orbit::ring_distance` and `SAME_POSITION_EPSILON`: a pair just inside the epsilon (also
    /// across the wrap) is one position, a pair just outside it is two.
    #[test]
    fn the_apply_step_uses_the_shared_same_position_verdict() {
        let gear = 100.0;
        assert!(has_repeated_ring_position(&[0.0, 5e-7], gear));
        assert!(has_repeated_ring_position(&[0.0, gear - 5e-7], gear));
        assert!(!has_repeated_ring_position(&[0.0, 2e-6], gear));
        assert!(!has_repeated_ring_position(&[0.0, gear - 2e-6], gear));
        assert_eq!(merge_ring_positions(vec![0.0, gear - 5e-7], gear), [0.0]);
        assert_eq!(
            merge_ring_positions(vec![0.0, gear - 2e-6], gear),
            [0.0, gear - 2e-6]
        );
    }
}
