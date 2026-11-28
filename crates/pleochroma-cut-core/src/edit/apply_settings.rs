//! The apply/inverse halves of the edits that set one thing: a design-wide setting, or one
//! annotation of a tier. Split from `apply` to keep that file readable.
//!
//! [`Design::check_edit`] has already checked each edit, so none of these can fail. Every one
//! returns the inverse [`Edit`], holding what it replaced.

use super::{check::Mode, edit_type::Edit};
use crate::{
    crystal_axis::CrystalAxisPlan,
    design::{
        Design, StoneRenderEffects, TierFrosting, TierMeetPick, TierRelation, TierSurface,
        TierTarget,
    },
    material::MaterialSelection,
    native::RiRangeChoice,
    preform::PreformSpec,
};
use std::collections::BTreeMap;

/// Sets the entry of `map` under `key` to `value`, or removes it when `value` is `None`, and
/// returns the entry that was there. The one body of every keyed annotation setter.
fn replace_entry<K: Ord, V>(map: &mut BTreeMap<K, V>, key: K, value: Option<V>) -> Option<V> {
    match value {
        Some(value) => map.insert(key, value),
        None => map.remove(&key),
    }
}

impl Design {
    /// [`Edit::SetPreform`]'s apply/inverse half.
    pub(super) const fn apply_set_preform(&mut self, preform: PreformSpec) -> Edit {
        Edit::SetPreform {
            preform: std::mem::replace(&mut self.preform, preform),
        }
    }

    /// [`Edit::SetPreformYOffset`]'s apply/inverse half.
    pub(super) const fn apply_set_preform_y_offset(&mut self, y_offset: f64) -> Edit {
        Edit::SetPreformYOffset {
            y_offset: std::mem::replace(&mut self.preform_y_offset, y_offset),
        }
    }

    /// [`Edit::SetGirdleDiameterMm`]'s apply/inverse half.
    pub(super) const fn apply_set_girdle_diameter_mm(
        &mut self,
        girdle_diameter_mm: Option<f64>,
    ) -> Edit {
        Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: std::mem::replace(&mut self.girdle_diameter_mm, girdle_diameter_mm),
        }
    }

    /// [`Edit::SetMaterial`]'s apply/inverse half: swaps the selection with the held one.
    pub(super) fn apply_set_material(&mut self, mut material: Box<MaterialSelection>) -> Edit {
        std::mem::swap(&mut self.material, material.as_mut());
        Edit::SetMaterial { material }
    }

    /// [`Edit::SetRenderEffects`]'s apply/inverse half. A new edit stores the effects sanitised;
    /// an inverse stores them as they were, so the undo restores the value, not its canonical
    /// form.
    pub(super) fn apply_set_render_effects(
        &mut self,
        effects: StoneRenderEffects,
        mode: Mode,
    ) -> Edit {
        let stored = if mode.checks_values() {
            effects.sanitised()
        } else {
            effects
        };
        Edit::SetRenderEffects {
            effects: std::mem::replace(&mut self.render_effects, stored),
        }
    }

    /// [`Edit::SetCrystalAxisPlan`]'s apply/inverse half. A new edit drops a blank plan; an
    /// inverse stores the plan as it was.
    pub(super) fn apply_set_crystal_axis_plan(
        &mut self,
        plan: Option<CrystalAxisPlan>,
        mode: Mode,
    ) -> Edit {
        let stored = if mode.checks_values() {
            plan.filter(|plan| !plan.is_blank())
        } else {
            plan
        };
        Edit::SetCrystalAxisPlan {
            plan: std::mem::replace(&mut self.crystal_axis_plan, stored),
        }
    }

    /// [`Edit::SetRiRangeChoice`]'s apply/inverse half.
    pub(super) const fn apply_set_ri_range_choice(&mut self, choice: RiRangeChoice) -> Edit {
        Edit::SetRiRangeChoice {
            choice: std::mem::replace(&mut self.ri_range_choice, choice),
        }
    }

    /// [`Edit::SetMeta`]'s apply/inverse half: swaps the header lines, the footnotes and the
    /// gear reference angle.
    pub(super) const fn apply_set_meta(
        &mut self,
        headers: Vec<String>,
        footnotes: Vec<String>,
        gear_reference_angle: f64,
    ) -> Edit {
        let previous_headers = std::mem::replace(&mut self.meta.headers, headers);
        let previous_footnotes = std::mem::replace(&mut self.meta.footnotes, footnotes);
        let previous_gear_reference_angle =
            std::mem::replace(&mut self.meta.gear_reference_angle, gear_reference_angle);
        Edit::SetMeta {
            headers: previous_headers,
            footnotes: previous_footnotes,
            gear_reference_angle: previous_gear_reference_angle,
        }
    }

    /// [`Edit::SetSchedule`]'s apply/inverse half: sets the gear, the symmetry order and the
    /// mirror flag.
    pub(super) const fn apply_set_schedule(
        &mut self,
        gear_teeth: i32,
        symmetry_order: u32,
        mirror: bool,
    ) -> Edit {
        let previous = (
            self.meta.gear_teeth,
            self.meta.symmetry_order,
            self.meta.mirror,
        );
        self.meta.gear_teeth = gear_teeth;
        self.meta.symmetry_order = symmetry_order;
        self.meta.mirror = mirror;
        Edit::SetSchedule {
            gear_teeth: previous.0,
            symmetry_order: previous.1,
            mirror: previous.2,
        }
    }

    /// [`Edit::SetCheaterOffset`]'s apply/inverse half: sets or clears the tier's cheater
    /// offset (keyed by position) and returns the previous value.
    pub(super) fn apply_set_cheater_offset(
        &mut self,
        index: usize,
        offset_deg: Option<f64>,
    ) -> Edit {
        Edit::SetCheaterOffset {
            index,
            offset_deg: replace_entry(&mut self.cheater_offsets_deg, index, offset_deg),
        }
    }

    /// [`Edit::SetTierNote`]'s apply/inverse half: sets or clears the tier's note (keyed by
    /// position) and returns the previous one.
    pub(super) fn apply_set_tier_note(&mut self, index: usize, note: Option<String>) -> Edit {
        Edit::SetTierNote {
            index,
            note: replace_entry(&mut self.tier_notes, index, note),
        }
    }

    /// [`Edit::SetTierTarget`]'s apply/inverse half. Keyed by the current occupant's
    /// [`crate::design::TierId`] (via [`Self::tier_id_for_edit`]), so -- unlike
    /// [`Self::apply_set_cheater_offset`]/[`Self::apply_set_tier_note`] -- this never needs
    /// renumbering on `AddTier`/`RemoveTier`/`MoveTier`.
    pub(super) fn apply_set_tier_target(
        &mut self,
        index: usize,
        target: Option<TierTarget>,
    ) -> Edit {
        let id = self.tier_id_for_edit(index);
        Edit::SetTierTarget {
            index,
            target: replace_entry(&mut self.tier_targets, id, target),
        }
    }

    /// [`Edit::SetTierRelation`]'s apply/inverse half. Keyed by the current occupant's
    /// [`crate::design::TierId`], so -- like [`Self::apply_set_tier_target`] -- it never needs
    /// renumbering on `AddTier`/`RemoveTier`/`MoveTier`. Changes only the relation map: the
    /// angle follows when relations are evaluated (see the variant's doc comment).
    pub(super) fn apply_set_tier_relation(
        &mut self,
        index: usize,
        relation: Option<TierRelation>,
    ) -> Edit {
        let id = self.tier_id_for_edit(index);
        Edit::SetTierRelation {
            index,
            relation: replace_entry(&mut self.tier_relations, id, relation),
        }
    }

    /// [`Edit::SetTierFrosting`]'s apply/inverse half. Keyed by the current occupant's
    /// [`crate::design::TierId`], so it never needs renumbering on `AddTier`/`RemoveTier`/
    /// `MoveTier`. Changes only the frosting map. A new edit normalises the frosting first, so
    /// a frosting of no facet is a clear; an inverse stores it as it was.
    pub(super) fn apply_set_tier_frosting(
        &mut self,
        index: usize,
        frosting: Option<TierFrosting>,
        mode: Mode,
    ) -> Edit {
        let id = self.tier_id_for_edit(index);
        let stored = if mode.checks_values() {
            frosting.and_then(TierFrosting::normalised)
        } else {
            frosting
        };
        Edit::SetTierFrosting {
            index,
            frosting: replace_entry(&mut self.tier_frosting, id, stored),
        }
    }

    /// [`Edit::SetTierSurface`]'s apply/inverse half. Keyed by the current occupant's
    /// [`crate::design::TierId`], like [`Self::apply_set_tier_frosting`]; a new edit normalises
    /// the surface first (one that states nothing is a clear), an inverse stores it as it was.
    pub(super) fn apply_set_tier_surface(
        &mut self,
        index: usize,
        surface: Option<TierSurface>,
        mode: Mode,
    ) -> Edit {
        let id = self.tier_id_for_edit(index);
        let stored = if mode.checks_values() {
            surface.and_then(TierSurface::normalised)
        } else {
            surface
        };
        Edit::SetTierSurface {
            index,
            surface: replace_entry(&mut self.tier_surfaces, id, stored),
        }
    }

    /// [`Edit::SetTierMeetPick`]'s apply/inverse half. Keyed by the current occupant's
    /// [`crate::design::TierId`], like [`Self::apply_set_tier_target`]. Changes only the pick
    /// map.
    pub(super) fn apply_set_tier_meet_pick(
        &mut self,
        index: usize,
        pick: Option<TierMeetPick>,
    ) -> Edit {
        let id = self.tier_id_for_edit(index);
        Edit::SetTierMeetPick {
            index,
            pick: replace_entry(&mut self.tier_meet_picks, id, pick),
        }
    }
}
