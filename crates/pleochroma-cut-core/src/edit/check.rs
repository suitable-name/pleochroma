//! The rules an [`Edit`] is held to before it is applied, in one place.
//!
//! [`Design::check_edit`] reads the design and the edit and writes nothing, so a refused edit
//! can be handed back whole ([`Rejected`]) and the apply half of every edit has nothing left
//! that can fail.

use super::edit_type::{Edit, EditError, EditRefusal, RemapRounding};
use crate::design::{ConstraintTier, Design};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_formats::asc::AscParseError;

/// Which rules an edit is held to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// An edit a caller wrote: every rule of the edit applies.
    Forward,
    /// The inverse of an edit that was applied (an undo, a redo). It puts back a state the
    /// design held, so it is not held to the rules a new edit has to pass: only a position that
    /// does not exist refuses it, and a value goes in exactly as it is stored.
    Restore,
}

impl Mode {
    /// Whether the semantic rules of an edit (numbers, names, gear, relations) apply.
    pub(super) const fn checks_values(self) -> bool {
        matches!(self, Self::Forward)
    }
}

/// An edit that was refused, handed back with the reason so the caller keeps it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Rejected {
    /// Why the edit was refused.
    pub(super) error: EditError,
    /// The edit itself, untouched. Boxed: it is the large half of the pair, and a refusal is
    /// the rare path.
    pub(super) edit: Box<Edit>,
}

impl Rejected {
    /// `edit` refused for `error`.
    pub(super) fn new(error: EditError, edit: Edit) -> Self {
        Self {
            error,
            edit: Box::new(edit),
        }
    }
}

/// Whether every number of `tier` is finite: its angle, its index-wheel positions and a
/// scale-reference mast.
fn tier_is_finite(tier: &ConstraintTier) -> bool {
    tier.angle_deg.is_finite()
        && tier
            .indices
            .iter()
            .chain(&tier.detached)
            .all(|v| v.is_finite())
        && !matches!(tier.constraint, MeetConstraint::ScaleReference(mast) if !mast.is_finite())
}

impl Design {
    /// The validation of a schedule's gear and symmetry order, shared by [`Edit::SetSchedule`]
    /// and [`Edit::ReplaceSchedule`]: the tooth count and the order must each be between 1 and
    /// [`AscParseError::MAX_GEAR_TEETH`] (by magnitude for the gear). A zero makes every tier's
    /// index-wheel position meaningless downstream (division by zero in `crate::orbit` and
    /// `crate::design::export`), and a value above the bound is one the file writers refuse
    /// and the orbit code would spend quadratic time on, so the written file could never be
    /// reopened. The refusal is [`EditRefusal::InvalidGear`] (no tier index is meaningful for a
    /// schedule-wide failure), reported at index 0.
    pub(super) const fn validate_schedule(
        gear_teeth: i32,
        symmetry_order: u32,
        tier_count: usize,
    ) -> Result<(), EditError> {
        if gear_teeth == 0
            || gear_teeth.unsigned_abs() > AscParseError::MAX_GEAR_TEETH
            || symmetry_order == 0
            || symmetry_order > AscParseError::MAX_GEAR_TEETH
        {
            Err(EditError::whole_design(tier_count).because(EditRefusal::InvalidGear))
        } else {
            Ok(())
        }
    }

    /// Refuses `edit` when it cannot be applied to `self` in `mode`, and changes nothing.
    ///
    /// A position that names no tier (or no concave tier) refuses in every mode. The rules of
    /// the values (finite numbers, usable sizes, names, the gear, the replacement schedule) are
    /// those of a [`Mode::Forward`] edit; an inverse that restores a stored state skips them.
    /// An [`Edit::Batch`] passes here: its sub-edits are checked one by one as they apply, each
    /// against the state the ones before it left.
    ///
    /// # Errors
    ///
    /// [`EditError`] naming the first rule the edit breaks.
    pub(super) fn check_edit(&self, edit: &Edit, mode: Mode) -> Result<(), EditError> {
        let forward = mode.checks_values();
        let count = self.tiers.len();
        let in_range = |index: usize| {
            if index < count {
                Ok(())
            } else {
                Err(EditError::at(index, count))
            }
        };
        let invalid_at =
            |index: usize| EditError::at(index, count).because(EditRefusal::InvalidValue);
        match edit {
            // An added tier may go one past the last position.
            Edit::AddTier { index, tier } | Edit::InsertTier { index, tier, .. } => {
                self.check_flat_tier(*index, tier, count + 1, mode)
            }
            Edit::ModifyTier { index, tier } => self.check_flat_tier(*index, tier, count, mode),
            Edit::RemoveTier { index }
            | Edit::SetTierNote { index, .. }
            | Edit::SetTierRelation { index, .. }
            | Edit::SetTierFrosting { index, .. }
            | Edit::SetTierSurface { index, .. }
            | Edit::SetTierMeetPick { index, .. } => in_range(*index),
            Edit::MoveTier { from, to } => {
                in_range(*from)?;
                in_range(*to)
            }
            Edit::SetConstraint { index, constraint } => {
                in_range(*index)?;
                if forward
                    && matches!(constraint, MeetConstraint::ScaleReference(mast) if !mast.is_finite())
                {
                    return Err(invalid_at(*index));
                }
                Ok(())
            }
            Edit::SetIndices {
                index,
                indices,
                detached,
            } => {
                in_range(*index)?;
                if forward && !indices.iter().chain(detached).all(|v| v.is_finite()) {
                    return Err(invalid_at(*index));
                }
                Ok(())
            }
            Edit::SetCheaterOffset { index, offset_deg } => {
                in_range(*index)?;
                if forward && offset_deg.is_some_and(|deg| !deg.is_finite()) {
                    return Err(invalid_at(*index));
                }
                Ok(())
            }
            Edit::SetTierTarget { index, target } => {
                if forward && target.as_ref().is_some_and(|t| !t.is_usable()) {
                    return Err(invalid_at(*index));
                }
                in_range(*index)
            }
            Edit::RetargetAngles { changes } => {
                for &(index, _, new_deg) in changes {
                    in_range(index)?;
                    if forward && !new_deg.is_finite() {
                        return Err(invalid_at(index));
                    }
                }
                Ok(())
            }
            Edit::RestoreIndices { tiers } => {
                tiers.iter().try_for_each(|&(index, _, _)| in_range(index))
            }
            Edit::RestoreTierId { index, .. } => {
                if *index < self.tier_ids.len() {
                    Ok(())
                } else {
                    Err(EditError::at(*index, count))
                }
            }
            other => self.check_design_wide_edit(other, mode),
        }
    }

    /// [`Self::check_edit`] for the edits that name no flat tier by position: the design's
    /// settings, the gear, the concave tiers and the replacement schedule.
    fn check_design_wide_edit(&self, edit: &Edit, mode: Mode) -> Result<(), EditError> {
        let forward = mode.checks_values();
        let count = self.tiers.len();
        let concave_count = self.concave_tiers.len();
        let concave_in_range = |index: usize| {
            if index < concave_count {
                Ok(())
            } else {
                Err(EditError::concave_at(index, concave_count))
            }
        };
        let whole_design = || EditError::whole_design(count);
        match edit {
            Edit::SetPreform { preform } if forward && !preform.sizes_usable() => {
                Err(whole_design())
            }
            Edit::SetPreformYOffset { y_offset } if forward && !y_offset.is_finite() => {
                Err(whole_design())
            }
            Edit::SetGirdleDiameterMm { girdle_diameter_mm }
                if forward && girdle_diameter_mm.is_some_and(|mm| !mm.is_finite()) =>
            {
                Err(whole_design())
            }
            Edit::SetMeta {
                gear_reference_angle,
                ..
            } if forward && !gear_reference_angle.is_finite() => Err(whole_design()),
            Edit::SetSchedule {
                gear_teeth,
                symmetry_order,
                ..
            } if forward => Self::validate_schedule(*gear_teeth, *symmetry_order, count),
            Edit::RemapIndices {
                from_gear,
                to_gear,
                rounding,
            } if forward => self.check_remap(*from_gear, *to_gear, *rounding),
            Edit::AddConcaveTier { index, tier } | Edit::InsertConcaveTier { index, tier, .. } => {
                if *index > concave_count {
                    return Err(EditError::concave_at(*index, concave_count));
                }
                if forward {
                    self.check_concave_candidate(*index, tier)?;
                }
                Ok(())
            }
            Edit::ModifyConcaveTier { index, tier } => {
                concave_in_range(*index)?;
                if forward {
                    self.check_concave_candidate(*index, tier)?;
                }
                Ok(())
            }
            Edit::RemoveConcaveTier { index } => concave_in_range(*index),
            Edit::MoveConcaveTier { from, to } => {
                concave_in_range(*from)?;
                concave_in_range(*to)
            }
            Edit::RestoreConcaveTierId { index, .. } => {
                if *index < self.concave_tier_ids.len() {
                    Ok(())
                } else {
                    Err(EditError::concave_at(*index, concave_count))
                }
            }
            Edit::RestoreConcaveIndices { tiers } => tiers
                .iter()
                .try_for_each(|&(index, _)| concave_in_range(index)),
            Edit::ReplaceSchedule(state) if forward => self.check_replacement(state),
            // The settings that have no rule (material, effects, plan, RI choice), a batch (its
            // sub-edits are checked as they apply) and every rule not met by a guard above.
            _ => Ok(()),
        }
    }

    /// The checks of a flat tier that is added or modified at `index`, one of `slots` positions:
    /// the position exists, and (for a new edit) its numbers are finite and its name is not a
    /// concave tier's.
    fn check_flat_tier(
        &self,
        index: usize,
        tier: &ConstraintTier,
        slots: usize,
        mode: Mode,
    ) -> Result<(), EditError> {
        let count = self.tiers.len();
        if index >= slots {
            return Err(EditError::at(index, count));
        }
        if !mode.checks_values() {
            return Ok(());
        }
        if !tier_is_finite(tier) {
            return Err(EditError::at(index, count).because(EditRefusal::InvalidValue));
        }
        if self.flat_tier_clashes_with_concave(tier) {
            return Err(EditError::at(index, count).because(EditRefusal::NameClash));
        }
        Ok(())
    }

    /// The checks of a gear remap: it moves to a gear the design can have, it starts from the
    /// design's own gear (compared by magnitude, like the ratio itself), and every concave tier
    /// is still valid on the new gear once its indices are remapped.
    fn check_remap(
        &self,
        from_gear: i32,
        to_gear: i32,
        rounding: RemapRounding,
    ) -> Result<(), EditError> {
        let count = self.tiers.len();
        if to_gear == 0 {
            return Err(EditError::whole_design(count).because(EditRefusal::InvalidGear));
        }
        if from_gear.unsigned_abs() != self.meta.gear_teeth.unsigned_abs() {
            return Err(EditError::whole_design(count).because(EditRefusal::RemapMismatch));
        }
        let remapped = self.remapped_concave_indices(from_gear, to_gear, rounding);
        for (index, (tier, indices)) in self.concave_tiers.iter().zip(remapped).enumerate() {
            let mut candidate = tier.clone();
            candidate.indices = indices;
            if let Err(rule) = candidate.validate(to_gear) {
                return Err(EditError::at(index, self.concave_tiers.len())
                    .because(EditRefusal::ConcaveTier)
                    .with_detail(rule.to_string()));
            }
        }
        Ok(())
    }

    /// For a change of the index gear from `from_gear` to `to_gear` teeth, refuses a
    /// smaller wheel when a concave tier of `self` holds an index off it
    /// (`index > |to_gear|`; the ring's last position equals 0, so `|to_gear|` itself is
    /// accepted, exactly like [`crate::design::ConcaveTier::validate`]). Keeping or
    /// growing the gear passes without a look: every index that fitted the old wheel
    /// fits the new one, and a design that is already invalid is not made to fail
    /// unrelated edits.
    ///
    /// # Errors
    ///
    /// [`EditError`] naming the first offending concave tier.
    pub(super) fn check_concave_indices_fit(
        &self,
        from_gear: i32,
        to_gear: i32,
    ) -> Result<(), EditError> {
        let gear = f64::from(to_gear.unsigned_abs());
        if gear >= f64::from(from_gear.unsigned_abs()) {
            return Ok(());
        }
        self.concave_tiers
            .iter()
            .position(|tier| tier.indices.iter().any(|&index| index > gear))
            .map_or(Ok(()), |index| {
                Err(EditError::at(index, self.concave_tiers.len())
                    .because(EditRefusal::ConcaveTier))
            })
    }
}
