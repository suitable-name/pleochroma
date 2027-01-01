//! The concave tiers' structural edits, as [`EditorSession`] methods: Duplicate, Remove and
//! Move.

use super::{DuplicateOutcome, MovedTier, RemovedTier};
use crate::{
    loading::naming::{duplicate_counters, split_duplicate_suffix},
    session::EditorSession,
    tier_save::names_in_use,
};
use pleochroma_cut_core::{Edit, EditError};

/// A concave label is one name, even when it contains a literal slash.
fn duplicate_label(source: &str, reserved: &[String]) -> String {
    let source = source.trim();
    if source.is_empty() {
        return String::new();
    }
    let (base, number) = split_duplicate_suffix(source);
    duplicate_counters(number.unwrap_or(1))
        .map(|n| format!("{base} ({n})"))
        .find(|candidate| {
            !reserved
                .iter()
                .any(|name| name.eq_ignore_ascii_case(candidate))
        })
        .unwrap_or_default()
}

impl EditorSession {
    /// Duplicate for a concave tier: inserts a copy right after tier `index` of
    /// `design.concave_tiers` as one `Edit::AddConcaveTier`. Count up a single
    /// suffix until the label is free among flat tokens, displayed codes and
    /// concave labels. An unnamed concave copy stays blank.
    ///
    /// `Ok(None)` when the tier does not exist.
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error.
    pub fn duplicate_concave_tier(
        &mut self,
        index: usize,
    ) -> Result<Option<DuplicateOutcome>, EditError> {
        let Some(source) = self.design.concave_tiers.get(index) else {
            return Ok(None);
        };
        let mut duplicate = source.clone();
        let source_label = crate::tier_label::shown_concave_name(&self.design, index);
        duplicate.name = duplicate_label(&source.name, &names_in_use(&self.design));
        let duplicate_label = duplicate.name.clone();
        let new_index = index + 1;
        let change = self.apply(Edit::AddConcaveTier {
            index: new_index,
            tier: duplicate,
        })?;
        Ok(Some(DuplicateOutcome {
            change,
            new_index,
            source_label,
            duplicate_label,
        }))
    }

    /// Remove for a concave tier, as one `Edit::RemoveConcaveTier`. Nothing can meet a
    /// concave tier by name, so unlike [`Self::remove_tier`] there is no dependant check.
    ///
    /// `Ok(None)` when the tier does not exist.
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error.
    pub fn remove_concave_tier(&mut self, index: usize) -> Result<Option<RemovedTier>, EditError> {
        let Some(tier) = self.design.concave_tiers.get(index) else {
            return Ok(None);
        };
        let (name, facet_count) = (
            crate::tier_label::shown_concave_name(&self.design, index),
            tier.indices.len(),
        );
        let change = self.apply(Edit::RemoveConcaveTier { index })?;
        Ok(Some(RemovedTier {
            change,
            name,
            facet_count,
        }))
    }

    /// Row reorder for a concave tier: one place up (`direction < 0`) or down as one
    /// `Edit::MoveConcaveTier`. The order matters, since it is the cutting order inside
    /// a section's concave group.
    ///
    /// `Ok(None)` at either end of the list.
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error.
    pub fn move_concave_tier(
        &mut self,
        index: usize,
        direction: i32,
    ) -> Result<Option<MovedTier>, EditError> {
        let tier_count = self.design.concave_tiers.len();
        let target = if direction < 0 {
            index.checked_sub(1)
        } else {
            index.checked_add(1).filter(|&t| t < tier_count)
        };
        let Some(target) = target else {
            return Ok(None);
        };
        let change = self.apply(Edit::MoveConcaveTier {
            from: index,
            to: target,
        })?;
        Ok(Some(MovedTier { change, target }))
    }
}
