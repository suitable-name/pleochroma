//! The concave-tier halves of [`Design::apply_edit`], split from `apply.rs` so that file stays
//! focused on the flat-tier edits.
//!
//! [`Design::check_edit`] has already checked each edit (a position that exists, a tier that
//! validates), so every method here applies without failing and returns the exact inverse
//! [`Edit`].

use super::{
    apply::has_repeated_ring_position,
    edit_type::{Edit, EditError, EditRefusal},
};
use crate::design::{ConcaveTier, Design, TierId};

impl Design {
    /// Whether `tier` may sit in [`Design::concave_tiers`]: it passes
    /// [`ConcaveTier::validate`] against this design's gear and does not reuse a
    /// flat tier's name.
    ///
    /// Two concave tiers may share a name: the form refuses it (`concave_name_clash_message`
    /// in `pleochroma-editor`), but the edit does not. Refusing it here would also refuse the
    /// replays that rebuild a design, such as a saved variant, for files already holding a
    /// repeated name. Those tiers stay distinguishable by id.
    ///
    /// A rejected tier is reported with the concave list's length and the cause
    /// [`EditRefusal::ConcaveTier`] (or [`EditRefusal::NameClash`]); a tier that fails
    /// [`ConcaveTier::validate`] carries the rule it broke as the error's detail. The editor's
    /// tier form reports the precise [`crate::design::ConcaveTierError`] first; this is the
    /// backstop that keeps an invalid tier out of the design.
    pub(super) fn check_concave_candidate(
        &self,
        index: usize,
        tier: &ConcaveTier,
    ) -> Result<(), EditError> {
        let reject = |reason| EditError::at(index, self.concave_tiers.len()).because(reason);
        tier.validate(self.meta.gear_teeth)
            .map_err(|rule| reject(EditRefusal::ConcaveTier).with_detail(rule.to_string()))?;
        // Two tools at one tooth (`0` and the tooth count included) would be two coincident
        // tool surfaces.
        let teeth = f64::from(self.meta.gear_teeth.unsigned_abs());
        if has_repeated_ring_position(&tier.indices, teeth) {
            return Err(reject(EditRefusal::ConcaveTier)
                .with_detail("two of its positions are the same tooth"));
        }
        let clashes = !tier.name.is_empty()
            && self
                .tiers
                .iter()
                .any(|flat| flat.names().contains(&tier.name.as_str()));
        if clashes {
            Err(reject(EditRefusal::NameClash))
        } else {
            Ok(())
        }
    }

    /// Whether any name of the flat `tier` equals a concave tier's name, the clash
    /// [`Design::validate_concave_tiers`] rejects on every load and resolve. The flat
    /// edits ([`Edit::AddTier`], [`Edit::ModifyTier`]) refuse such a tier so the
    /// clash is refused symmetrically, instead of producing a file that will not
    /// reopen.
    pub(super) fn flat_tier_clashes_with_concave(
        &self,
        tier: &crate::design::ConstraintTier,
    ) -> bool {
        self.concave_tiers.iter().any(|concave| {
            !concave.name.is_empty() && tier.names().contains(&concave.name.as_str())
        })
    }

    /// [`Edit::AddConcaveTier`]'s and [`Edit::InsertConcaveTier`]'s apply/inverse half;
    /// `index == len` appends. The tier gets `id`, or a fresh one when there is none.
    pub(super) fn apply_add_concave_tier(
        &mut self,
        index: usize,
        tier: ConcaveTier,
        id: Option<TierId>,
    ) -> Edit {
        // Heals ids a caller left short by pushing onto `concave_tiers` directly.
        self.ensure_concave_tier_ids();
        self.concave_tiers.insert(index, tier);
        let id = match id {
            Some(id) => {
                self.keep_counter_above(id);
                id
            }
            None => self.allocate_tier_id(),
        };
        self.concave_tier_ids.insert(index, id);
        Edit::RemoveConcaveTier { index }
    }

    /// [`Edit::RemoveConcaveTier`]'s apply/inverse half. A plain [`Edit::AddConcaveTier`]
    /// inverse would allocate a fresh id, so the inverse is an [`Edit::InsertConcaveTier`] that
    /// puts the removed id back -- the same "ids are never reused" rule as `RemoveTier`.
    pub(super) fn apply_remove_concave_tier(&mut self, index: usize) -> Edit {
        self.ensure_concave_tier_ids();
        let tier = self.concave_tiers.remove(index);
        let id = self.concave_tier_ids.remove(index);
        Edit::InsertConcaveTier { index, tier, id }
    }

    /// [`Edit::ModifyConcaveTier`]'s apply/inverse half.
    pub(super) fn apply_modify_concave_tier(&mut self, index: usize, tier: ConcaveTier) -> Edit {
        let previous = std::mem::replace(&mut self.concave_tiers[index], tier);
        Edit::ModifyConcaveTier {
            index,
            tier: previous,
        }
    }

    /// [`Edit::MoveConcaveTier`]'s apply/inverse half, with the same
    /// remove-then-insert meaning of `to` as [`Edit::MoveTier`].
    pub(super) fn apply_move_concave_tier(&mut self, from: usize, to: usize) -> Edit {
        self.ensure_concave_tier_ids();
        let tier = self.concave_tiers.remove(from);
        self.concave_tiers.insert(to, tier);
        let id = self.concave_tier_ids.remove(from);
        self.concave_tier_ids.insert(to, id);
        Edit::MoveConcaveTier { from: to, to: from }
    }

    /// [`Edit::RestoreConcaveTierId`]'s apply/inverse half -- the concave twin of
    /// `RestoreTierId`, which writes `tier_ids` and so cannot be reused.
    pub(super) fn apply_restore_concave_tier_id(&mut self, index: usize, id: TierId) -> Edit {
        let previous = std::mem::replace(&mut self.concave_tier_ids[index], id);
        Edit::RestoreConcaveTierId {
            index,
            id: previous,
        }
    }

    /// [`Edit::RestoreConcaveIndices`]'s apply/inverse half: a verbatim snapshot restore.
    pub(super) fn apply_restore_concave_indices(&mut self, tiers: Vec<(usize, Vec<f64>)>) -> Edit {
        let mut previous = Vec::with_capacity(tiers.len());
        for (index, indices) in tiers {
            let old = std::mem::replace(&mut self.concave_tiers[index].indices, indices);
            previous.push((index, old));
        }
        // Reverse for a repeated index, exactly like `RestoreIndices`.
        previous.reverse();
        Edit::RestoreConcaveIndices { tiers: previous }
    }
}
