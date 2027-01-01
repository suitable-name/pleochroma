//! Edits to the index wheel and its symmetry orbits.

use super::{EditChange, EditorSession, SessionEditError};
use crate::manipulate::{HandleKind, drag_coalesce_key};
use pleochroma_cut_core::{Design, Edit, EditError};
use std::time::Duration;

impl EditorSession {
    /// The sentence to show before an orbit is completed or a member is added when the
    /// symmetry order does not divide the gear: the added positions then fall between the
    /// teeth of the index wheel ([`Design::orbit_step_is_whole`]). `None` when every position
    /// lands on a whole tooth.
    #[must_use]
    pub fn orbit_step_warning(&self) -> Option<&'static str> {
        (!self.design.orbit_step_is_whole()).then_some(
            "The symmetry order does not divide the index gear, so the added facets fall \
             between the teeth of the index wheel.",
        )
    }

    /// Turns tier `tier`'s index-wheel positions (`indices` and `detached`) by
    /// `k_teeth` whole teeth as a coalescing `Design::rotate_indices` edit keyed by
    /// `drag_coalesce_key(tier, HandleKind::Index)`: one index-handle drag is one
    /// undo step.
    ///
    /// `k_teeth` is RELATIVE TO THE TIER AS IT IS NOW: each call rotates the current
    /// positions, so a drag that reports its total turn (`DragValue::IndexTeeth`) must
    /// pass only the teeth added since the previous call.
    ///
    /// `Ok(None)` when `k_teeth` is 0.
    ///
    /// # Errors
    ///
    /// `Design::rotate_indices`'s error (no such tier), or [`Self::apply_coalescing`]'s.
    pub fn rotate_tier_indices(
        &mut self,
        tier: usize,
        k_teeth: i64,
        now: Duration,
    ) -> Result<Option<EditChange>, EditError> {
        if k_teeth == 0 {
            return Ok(None);
        }
        let edit = self.design.rotate_indices(tier, k_teeth as f64)?;
        let key = drag_coalesce_key(tier, HandleKind::Index);
        self.apply_coalescing(edit, key, now).map(Some)
    }

    /// Completes every incomplete symmetry unit of tier `index` in one undo
    /// step. Existing positions keep their detached marks. Returns `Ok(None)`
    /// if the tier has no incomplete units.
    ///
    /// # Errors
    ///
    /// A missing tier, a failed addition or a relation refusal leaves the
    /// entire session unchanged.
    pub fn complete_orbit(&mut self, index: usize) -> Result<Option<EditChange>, SessionEditError> {
        self.complete_orbit_with(index, Design::add_orbit_member)
    }

    pub(super) fn complete_orbit_with(
        &mut self,
        index: usize,
        mut add_member: impl FnMut(&Design, usize, f64) -> Result<Edit, EditError>,
    ) -> Result<Option<EditChange>, SessionEditError> {
        let units = self.design.orbit_units(index)?;
        let mut anchors = units
            .iter()
            .filter(|unit| !unit.is_complete())
            .filter_map(|unit| unit.members.first().copied())
            .peekable();
        if anchors.peek().is_none() {
            return Ok(None);
        }

        // Each addition describes the whole list. Plan against the previous
        // result so a later unit cannot overwrite an earlier one's additions.
        let mut trial = self.design.clone();
        for position in anchors {
            let edit = add_member(&trial, index, position)?;
            trial.apply_edit(edit)?;
        }
        let count = trial.tiers.len();
        let tier = trial
            .tiers
            .get_mut(index)
            .ok_or_else(|| EditError::at(index, count))?;
        self.try_apply(Edit::SetIndices {
            index,
            indices: std::mem::take(&mut tier.indices),
            detached: std::mem::take(&mut tier.detached),
        })
        .map(Some)
    }

    /// Mirrors every index-wheel position of tier `index` (both `indices` and
    /// `detached`) to the other side of the symmetry axis, via
    /// `Design::mirror_indices`, as one undoable edit.
    ///
    /// # Errors
    ///
    /// `Design::mirror_indices`'s error (no such tier), or [`Self::apply`]'s.
    pub fn mirror_indices(&mut self, index: usize) -> Result<EditChange, EditError> {
        self.design
            .mirror_indices(index)
            .and_then(|edit| self.apply(edit))
    }
}
