//! Prepare one command against original positions and validate the resulting schedule.

use super::bindings::{Bindings, Expected, Inputs};
use crate::loading::naming::name_tokens;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, EditError};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// A name edit must preserve the identity of every surviving reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeetPlanError {
    /// An invalid position or another refusal while trying the edit.
    Edit(EditError),
    /// A surviving reference would lose or change its target, or acquire a new one.
    Binding {
        /// Position of the referring tier before the edit.
        index: usize,
        /// The meet entry that could change meaning.
        token: String,
    },
    /// A tier with a live or stored reference must keep at least one usable name.
    Unnamed {
        /// Position being saved.
        index: usize,
        /// Position still naming that tier.
        dependant: usize,
    },
    /// Missing, duplicate or exhausted identities prevent a safe comparison.
    InvalidIdentities,
    /// A removal needs at least one tier.
    EmptySelection,
}

impl fmt::Display for MeetPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Edit(error) => f.write_str(
                &crate::edit_error_text::edit_error_text_without_design(error),
            ),
            Self::Binding { index, token } => write!(
                f,
                "The meet '{token}' on tier {} could change meaning. Change that meet first.",
                index + 1
            ),
            Self::Unnamed { index, dependant } => write!(
                f,
                "Tier {} still names tier {} in a meet. Keep a name or change that meet first.",
                dependant + 1,
                index + 1
            ),
            Self::InvalidIdentities => {
                f.write_str("Cannot verify the tier identities for this edit.")
            }
            Self::EmptySelection => f.write_str("Select at least one tier to remove."),
        }
    }
}

impl std::error::Error for MeetPlanError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Edit(error) = self {
            Some(error)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
pub enum TierSave {
    Add(usize),
    Modify(usize),
}

pub(super) struct Plan<'a> {
    design: &'a Design,
    saved: Option<(TierSave, ConstraintTier)>,
    auto_names: BTreeMap<usize, String>,
    pub(super) removed: BTreeSet<usize>,
}

impl Plan<'_> {
    pub(super) fn rename(&self) -> Option<(usize, &str, &str)> {
        let (TierSave::Modify(index), new) = self.saved.as_ref()? else {
            return None;
        };
        let old = self.design.tiers.get(*index)?;
        // A girdle can be reached as G1 even without a name. Switching between
        // empty spellings leaves that synonym to the final binding check.
        if old.name == new.name
            || (name_tokens(&old.name).next().is_none() && name_tokens(&new.name).next().is_none())
        {
            return None;
        }
        Some((*index, &old.name, &new.name))
    }

    /// Directly seeded tiers may still need identities. Check the allocation
    /// range before extending them and reject collisions across both schedules.
    fn scratch(&self) -> Result<Design, MeetPlanError> {
        let design = self.design;
        let add = matches!(self.saved, Some((TierSave::Add(_), _)));
        if !crate::session::can_seed_flat_ids(design, add) {
            return Err(MeetPlanError::InvalidIdentities);
        }
        let mut trial = design.clone();
        trial.ensure_tier_ids();
        Ok(trial)
    }

    /// Build each updated row once in original coordinates. Only a meet explicitly
    /// changed on the saved tier is free to acquire new references.
    fn steps(&self) -> Result<Vec<Edit>, MeetPlanError> {
        let mut trial = self.scratch()?;
        let inputs = Inputs::new(&trial);
        let original = Bindings::new(&inputs, &trial.tier_ids);
        let mut expected = Vec::new();
        let mut steps = Vec::new();
        for (index, current) in self.design.tiers.iter().enumerate() {
            if self.removed.contains(&index) {
                continue;
            }
            let saved = match &self.saved {
                Some((TierSave::Modify(at), tier)) if *at == index => Some(tier),
                _ => None,
            };
            let mut tier = saved.unwrap_or(current).clone();
            if let Some(name) = self.auto_names.get(&index) {
                tier.name.clone_from(name);
            }
            if tier.constraint == current.constraint {
                self.rewrite(&original, index, &mut tier.constraint, &mut expected)?;
            }
            if tier.imported_meet == current.imported_meet
                && let Some(meet) = &mut tier.imported_meet
            {
                self.rewrite(&original, index, meet, &mut expected)?;
            }
            if saved.is_some() {
                steps.insert(0, Edit::ModifyTier { index, tier });
            } else if tier != *current {
                steps.push(Edit::ModifyTier { index, tier });
            }
        }
        if let Some((TierSave::Add(index), tier)) = &self.saved {
            steps.push(Edit::AddTier {
                index: *index,
                tier: tier.clone(),
            });
        }
        steps.extend(
            self.removed
                .iter()
                .rev()
                .map(|&index| Edit::RemoveTier { index }),
        );
        trial
            .apply_edit(Edit::Batch(steps.clone()))
            .map_err(MeetPlanError::Edit)?;
        Expected::validate(&expected, &trial)?;
        Ok(steps)
    }
}

/// Pass the actual form data after translating table codes and the names it
/// assigns other rows. A modification is first, an insertion last. The caller
/// can append pick and target edits before folding the steps into one command.
pub fn save_tier_steps(
    design: &Design,
    operation: TierSave,
    tier: ConstraintTier,
    auto_names: Vec<(usize, String)>,
) -> Result<Vec<Edit>, MeetPlanError> {
    let len = design.tiers.len();
    let invalid = |index| MeetPlanError::Edit(EditError::at(index, len));
    match operation {
        TierSave::Modify(i) if i >= len => return Err(invalid(i)),
        TierSave::Add(i) if i > len => return Err(invalid(i)),
        _ => {}
    }
    if let Some(&(i, _)) = auto_names.iter().find(|(i, _)| *i >= len) {
        return Err(invalid(i));
    }
    Plan {
        design,
        saved: Some((operation, tier)),
        auto_names: auto_names.into_iter().collect(),
        removed: BTreeSet::new(),
    }
    .steps()
}

/// Changes to apply alongside a pure rename. Applying the Tier form uses its complete
/// prospective row, since the angle and other names affect resolution.
///
/// # Errors
/// Returns [`MeetPlanError`] if the rename cannot preserve every surviving binding.
pub fn rename_dependant_edits(
    design: &Design,
    index: usize,
    new_name: &str,
) -> Result<Vec<Edit>, MeetPlanError> {
    let Some(mut tier) = design.tiers.get(index).cloned() else {
        return Err(MeetPlanError::Edit(EditError::at(
            index,
            design.tiers.len(),
        )));
    };
    new_name.clone_into(&mut tier.name);
    let steps = save_tier_steps(design, TierSave::Modify(index), tier, Vec::new())?;
    // The caller supplies the name itself. Include the saved row only if it
    // also contains a self-reference that had to follow the rename.
    let old = &design.tiers[index];
    let only_name = matches!(steps.first(), Some(Edit::ModifyTier { tier, .. })
        if tier.constraint == old.constraint && tier.imported_meet == old.imported_meet);
    Ok(steps.into_iter().skip(usize::from(only_name)).collect())
}

/// Changes to surviving tiers before removing `index`. For a complete edit,
/// including the removal itself, use [`remove_tiers_edit`].
///
/// # Errors
/// Returns [`MeetPlanError`] on an invalid removal or an ambiguous remaining name.
pub fn clear_dependant_edits(design: &Design, index: usize) -> Result<Vec<Edit>, MeetPlanError> {
    let mut steps = removal_steps(design, &[index])?;
    steps.pop();
    Ok(steps)
}

fn removal_steps(design: &Design, targets: &[usize]) -> Result<Vec<Edit>, MeetPlanError> {
    if targets.is_empty() {
        return Err(MeetPlanError::EmptySelection);
    }
    let len = design.tiers.len();
    if let Some(&index) = targets.iter().find(|&&i| i >= len) {
        return Err(MeetPlanError::Edit(EditError::at(index, len)));
    }
    Plan {
        design,
        saved: None,
        auto_names: BTreeMap::new(),
        removed: targets.iter().copied().collect(),
    }
    .steps()
}

/// Plan a confirmed cascade from the entire original selection. All rewrites
/// precede descending removals. A single removal with no rewrites stays bare.
///
/// # Errors
/// Returns [`MeetPlanError`] if the selection is invalid or a surviving meet
/// would change its meaning beyond losing the selected tiers.
pub fn remove_tiers_edit(design: &Design, targets: &[usize]) -> Result<Edit, MeetPlanError> {
    let mut steps = removal_steps(design, targets)?;
    if steps.len() == 1 {
        return steps.pop().ok_or(MeetPlanError::EmptySelection);
    }
    Ok(Edit::Batch(steps))
}
